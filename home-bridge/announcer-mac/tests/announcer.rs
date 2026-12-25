//! Layer 1 tests: the real binary, mock records, a local HTTP server and a fake dns-sd
//! (`tests/fake-bin/dns-sd`) first on PATH, so nothing is advertised on the LAN.

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_announcer-mac");

fn path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn example(name: &str) -> PathBuf {
    path(&format!("../contracts/examples/{name}.json"))
}

fn examples(prefix: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(path("../contracts/examples"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no {prefix}* examples");
    v
}

fn expected(name: &str) -> String {
    fs::read_to_string(path(&format!("tests/expected/{name}.args"))).unwrap()
}

fn wait_for(secs: u64, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    cond()
}

/// Alive and not a zombie.
fn alive(pid: u32) -> bool {
    Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .is_ok_and(|o| {
            o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().starts_with('Z')
        })
}

fn kill(args: &[&str]) {
    let _ = Command::new("kill")
        .args(args)
        .stderr(Stdio::null())
        .status();
}

/// Signals a whole process group, as launchd stopping the job or Ctrl-C in a terminal does.
fn signal_group(sig: &str, pgid: u32) {
    kill(&["-s", sig, "--", &format!("-{pgid}")]);
}

/// Per-test temp dir and fake dns-sd log. Kills leftover stubs when dropped.
struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        // The real dns-sd would advertise on the LAN, so the stub must win the PATH lookup.
        let mode = fs::metadata(path("tests/fake-bin/dns-sd"))
            .expect("fake dns-sd exists")
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "fake dns-sd must be executable");
        let dir = env::temp_dir().join(format!("announcer-mac-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("log")).unwrap();
        Self { dir }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let search = format!(
            "{}:{}",
            path("tests/fake-bin").display(),
            env::var("PATH").unwrap_or_default()
        );
        let mut c = Command::new(BIN);
        c.args(args)
            .env("PATH", search)
            .env("FAKE_DNS_SD_LOG", self.file("log"))
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Starts the announcer as leader of its own process group, like launchd or a shell.
    fn spawn(&self, args: &[&str]) -> Running {
        let log = fs::File::create(self.file("announcer.log")).unwrap();
        let child = self
            .command(args)
            .stdout(Stdio::null())
            .stderr(log)
            .process_group(0)
            .spawn()
            .unwrap();
        Running(child)
    }

    fn log(&self) -> String {
        fs::read_to_string(self.file("announcer.log")).unwrap_or_default()
    }

    fn starts(&self) -> Vec<u32> {
        fs::read_to_string(self.file("log/starts"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.parse().ok())
            .collect()
    }

    fn wait_starts(&self, n: usize) -> Vec<u32> {
        assert!(
            wait_for(5, || self.starts().len() >= n),
            "expected {n} dns-sd start(s), got {:?}; log:\n{}",
            self.starts(),
            self.log()
        );
        self.starts()
    }

    /// The argv the stub received, in the same one-per-line format as `--dry-run`.
    fn argv(&self, pid: u32) -> String {
        let raw = fs::read(self.file(&format!("log/{pid}.argv"))).unwrap();
        let mut s = String::from("dns-sd\n");
        for a in raw.split(|b| *b == 0).filter(|a| !a.is_empty()) {
            s.push_str(&String::from_utf8_lossy(a));
            s.push('\n');
        }
        s
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for pid in self.starts() {
            kill(&["-s", "KILL", &pid.to_string()]);
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// An announcer in its own process group; the group is killed if a test fails midway.
struct Running(Child);

impl Running {
    fn pgid(&self) -> u32 {
        self.0.id()
    }

    fn wait_signal(&mut self) -> Option<i32> {
        self.0.wait().unwrap().signal()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        signal_group("KILL", self.pgid());
        let _ = self.0.wait();
    }
}

fn write_atomic(dest: &Path, from: &Path) {
    let tmp = dest.with_extension("new");
    fs::copy(from, &tmp).unwrap();
    fs::rename(&tmp, dest).unwrap();
}

/// Serves files from `dir` over HTTP on 127.0.0.1; unknown paths get 404.
fn serve(dir: PathBuf) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            let _ = reader.read_line(&mut request);
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                    break;
                }
            }
            let name = request.split_whitespace().nth(1).unwrap_or("/");
            let name = name.trim_start_matches('/');
            let found = (!name.is_empty() && !name.contains('/'))
                .then(|| fs::read(dir.join(name)).ok())
                .flatten();
            let (status, body) = match found {
                Some(b) => ("200 OK", b),
                None => ("404 Not Found", b"not found\n".to_vec()),
            };
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = out.write_all(&body);
        }
    });
    port
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn dry_run_matches_expected_for_valid_examples() {
    let sb = Sandbox::new("dry-run");
    for f in examples("valid-") {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        let out = sb.run(&[s(&f), "--dry-run"]);
        assert_eq!(out.status.code(), Some(0), "{name}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            expected(&name),
            "{name}"
        );
    }
    let out = sb.run(&[s(&example("valid-paired")), "--dry-run"]);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("warning: dns-sd -P takes one IP"),
        "several addresses should warn"
    );
    assert!(sb.starts().is_empty());
}

#[test]
fn dry_run_keeps_special_characters_in_one_argument() {
    let sb = Sandbox::new("dry-run-special");
    let out = sb.run(&[s(&path("tests/fixtures/special-chars.json")), "--dry-run"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        expected("special-chars")
    );
}

#[test]
fn invalid_or_missing_records_never_start_dns_sd() {
    let sb = Sandbox::new("invalid");
    for f in examples("invalid-") {
        let out = sb.run(&[s(&f), "--dry-run"]);
        assert_eq!(out.status.code(), Some(1), "{f:?} --dry-run");
        assert!(out.stdout.is_empty(), "{f:?} printed argv");
        let out = sb.run(&[s(&f), "--once"]);
        assert_eq!(out.status.code(), Some(1), "{f:?} --once");
    }
    let out = sb.run(&[s(&sb.file("missing.json")), "--once"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(sb.starts().is_empty());
}

#[test]
fn usage_errors_exit_2() {
    let sb = Sandbox::new("usage");
    for args in [
        &[][..],
        &["x", "--interval", "0"],
        &["x", "--bogus"],
        &["a", "b"],
    ] {
        assert_eq!(sb.run(args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn missing_dns_sd_exits_1() {
    let sb = Sandbox::new("no-dns-sd");
    fs::create_dir(sb.file("empty")).unwrap();
    let out = sb
        .command(&[s(&example("valid-unpaired")), "--once"])
        .env("PATH", sb.file("empty"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("dns-sd not found"));
}

#[test]
fn fetches_over_http() {
    let sb = Sandbox::new("http");
    let url = format!("http://127.0.0.1:{}", serve(path("../contracts/examples")));
    let out = sb.run(&[&format!("{url}/valid-unpaired.json"), "--dry-run"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        expected("valid-unpaired")
    );

    let out = sb.run(&[&format!("{url}/missing.json"), "--once"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(sb.starts().is_empty());
}

#[test]
fn once_passes_special_characters_and_group_term_stops_dns_sd() {
    let sb = Sandbox::new("once-term");
    let mut announcer = sb.spawn(&[s(&path("tests/fixtures/special-chars.json")), "--once"]);
    let pid = sb.wait_starts(1)[0];
    assert_eq!(sb.argv(pid), expected("special-chars"));
    signal_group("TERM", announcer.pgid());
    assert_eq!(announcer.wait_signal(), Some(15));
    assert!(wait_for(3, || !alive(pid)), "dns-sd left running");
}

#[test]
fn group_int_stops_dns_sd() {
    let sb = Sandbox::new("once-int");
    let mut announcer = sb.spawn(&[s(&example("valid-unpaired")), "--once"]);
    let pid = sb.wait_starts(1)[0];
    signal_group("INT", announcer.pgid());
    assert_eq!(announcer.wait_signal(), Some(2));
    assert!(wait_for(3, || !alive(pid)), "dns-sd left running");
}

#[test]
fn polling_restarts_on_change_only_and_keeps_last_good() {
    let sb = Sandbox::new("poll");
    let rec = sb.file("record.json");
    fs::copy(example("valid-unpaired"), &rec).unwrap();
    let mut announcer = sb.spawn(&[s(&rec), "--interval", "1"]);

    let p1 = sb.wait_starts(1)[0];
    assert_eq!(sb.argv(p1), expected("valid-unpaired"));

    write_atomic(&rec, &example("valid-paired"));
    let p2 = sb.wait_starts(2)[1];
    assert_eq!(sb.argv(p2), expected("valid-paired"));
    assert!(
        wait_for(3, || !alive(p1)),
        "old dns-sd not stopped on restart"
    );

    write_atomic(&rec, &example("invalid-bad-txt"));
    thread::sleep(Duration::from_millis(2500));
    assert!(
        alive(p2),
        "invalid record must keep the last good one running"
    );

    fs::remove_file(&rec).unwrap();
    thread::sleep(Duration::from_millis(2500));
    assert!(
        alive(p2),
        "failed fetch must keep the last good one running"
    );

    write_atomic(&rec, &example("valid-paired"));
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(
        sb.starts().len(),
        2,
        "restarted although the record is unchanged"
    );
    assert!(sb.log().contains("keeping last good record"));

    kill(&["-s", "KILL", &p2.to_string()]);
    let p3 = sb.wait_starts(3)[2];
    assert_eq!(
        sb.argv(p3),
        expected("valid-paired"),
        "dead dns-sd restarted with the same record"
    );

    signal_group("TERM", announcer.pgid());
    assert_eq!(announcer.wait_signal(), Some(15));
    for pid in sb.starts() {
        assert!(wait_for(3, || !alive(pid)), "dns-sd {pid} left running");
    }
}
