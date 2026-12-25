//! Announces the bridge record on the LAN by running macOS `dns-sd -P` as a child.
//!
//! There is no signal handling (std has none and `unsafe` is forbidden). dns-sd stays in
//! the announcer's process group, so launchd stopping the job or Ctrl-C stops both. Every
//! other exit path drops `Announcement`, which kills the child.

use std::env;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bridge_record::Record;

const USAGE: &str = "usage: announcer-mac SOURCE [--once] [--dry-run] [--interval SECONDS]";
const CURL_MAX_TIME_SECS: &str = "15";

struct Options {
    source: String,
    once: bool,
    dry_run: bool,
    interval: Duration,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Option<Options> {
    let (mut source, mut once, mut dry_run, mut interval) = (None, false, false, 60u64);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(v) = arg.strip_prefix("--interval=") {
            interval = v.parse().ok()?;
            continue;
        }
        match arg.as_str() {
            "--once" => once = true,
            "--dry-run" => dry_run = true,
            "--interval" => interval = args.next()?.parse().ok()?,
            _ if arg.starts_with('-') || source.is_some() => return None,
            _ => source = Some(arg),
        }
    }
    if interval == 0 {
        return None;
    }
    Some(Options {
        source: source?,
        once,
        dry_run,
        interval: Duration::from_secs(interval),
    })
}

fn log(msg: &str) {
    eprintln!("{} announcer-mac: {msg}", utc_now());
}

fn utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let s = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

/// Days since 1970-01-01 to (year, month, day); Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn fetch(source: &str) -> Result<String, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let out = Command::new("curl")
            // Ignore user curl settings that could disable certificate checks or follow redirects.
            .args(["-q", "-fsS", "--max-time", CURL_MAX_TIME_SECS, source])
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("fetch failed: cannot run curl: {e}"))?;
        if !out.status.success() {
            return Err(format!("fetch failed: {source} (curl {})", out.status));
        }
        String::from_utf8(out.stdout).map_err(|_| format!("fetch failed: {source}: not UTF-8"))
    } else {
        std::fs::read_to_string(source).map_err(|e| format!("fetch failed: {source}: {e}"))
    }
}

fn load(source: &str) -> Result<Record, String> {
    let record = Record::from_json(&fetch(source)?).map_err(|errs| {
        let mut msg = format!("invalid record from {source}:");
        for e in errs {
            msg.push_str("\n  ");
            msg.push_str(&e);
        }
        msg
    })?;
    if dns_sd_args(&record).iter().any(|a| a.contains('\0')) {
        return Err(format!(
            "invalid record from {source}: contains a NUL character"
        ));
    }
    Ok(record)
}

/// Arguments after `dns-sd`. `-P` takes one IP, so only the first address is used.
fn dns_sd_args(r: &Record) -> Vec<String> {
    let mut args = vec![
        "-P".to_string(),
        r.instance_name.clone(),
        "_hap._tcp".to_string(),
        "local".to_string(),
        r.port.to_string(),
        format!("{}.local", r.hostname),
        r.addresses[0].to_string(),
    ];
    args.extend(r.txt.iter().map(|(k, v)| format!("{k}={v}")));
    args
}

fn address_warning(r: &Record) -> Option<String> {
    let (first, rest) = r.addresses.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let rest: Vec<String> = rest.iter().map(ToString::to_string).collect();
    Some(format!(
        "warning: dns-sd -P takes one IP; using {first}, ignoring {}",
        rest.join(", ")
    ))
}

/// A running dns-sd. Dropping it stops dns-sd.
struct Announcement(Child);

impl Announcement {
    fn start(r: &Record) -> io::Result<Self> {
        if let Some(w) = address_warning(r) {
            log(&w);
        }
        let args = dns_sd_args(r);
        log(&format!("starting: dns-sd {}", args.join(" ")));
        // No process_group() here: dns-sd must share our group so group-wide signals reach it.
        Command::new("dns-sd")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(io::stderr())
            .spawn()
            .map(Self)
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn on_path(name: &str) -> bool {
    env::var_os("PATH").is_some_and(|p| {
        env::split_paths(&p).any(|dir| {
            dir.join(name)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

fn exit_code(status: ExitStatus) -> ExitCode {
    status
        .code()
        .and_then(|c| u8::try_from(c).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

fn dry_run(source: &str) -> ExitCode {
    let record = match load(source) {
        Ok(r) => r,
        Err(e) => {
            log(&e);
            return ExitCode::FAILURE;
        }
    };
    if let Some(w) = address_warning(&record) {
        eprintln!("{w}");
    }
    let mut text = String::from("dns-sd\n");
    for a in dns_sd_args(&record) {
        text.push_str(&a);
        text.push('\n');
    }
    match io::stdout().write_all(text.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn announce(opts: &Options) -> ExitCode {
    if !on_path("dns-sd") {
        log("dns-sd not found on PATH");
        return ExitCode::FAILURE;
    }
    let mut current: Option<(Record, Announcement)> = None;
    loop {
        match load(&opts.source) {
            Ok(record) if current.as_ref().is_some_and(|(r, _)| *r == record) => {}
            Ok(record) => {
                if let Some(old) = current.take() {
                    log("record changed");
                    drop(old);
                }
                match Announcement::start(&record) {
                    Ok(a) => current = Some((record, a)),
                    Err(e) => {
                        log(&format!("cannot start dns-sd: {e}"));
                        return ExitCode::FAILURE;
                    }
                }
            }
            Err(e) => {
                log(&e);
                if current.is_some() {
                    log("keeping last good record");
                } else if opts.once {
                    return ExitCode::FAILURE;
                }
            }
        }

        if let Some((record, announcement)) = current.as_mut()
            && let Ok(Some(status)) = announcement.0.try_wait()
        {
            log(&format!("dns-sd exited ({status}); restarting"));
            match Announcement::start(record) {
                Ok(a) => *announcement = a,
                Err(e) => {
                    log(&format!("cannot start dns-sd: {e}"));
                    return ExitCode::FAILURE;
                }
            }
        }

        if opts.once
            && let Some((_, announcement)) = current.as_mut()
        {
            return match announcement.0.wait() {
                Ok(status) => exit_code(status),
                Err(_) => ExitCode::FAILURE,
            };
        }
        sleep(opts.interval);
    }
}

fn main() -> ExitCode {
    let Some(opts) = parse_args(env::args().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if opts.dry_run {
        dry_run(&opts.source)
    } else {
        announce(&opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(args: &[&str]) -> Option<Options> {
        parse_args(args.iter().map(ToString::to_string))
    }

    #[test]
    fn parses_flags_in_any_order() {
        let o = opts(&["--interval", "5", "src", "--once", "--dry-run"]).unwrap();
        assert_eq!(
            (o.source.as_str(), o.once, o.dry_run, o.interval),
            ("src", true, true, Duration::from_secs(5))
        );
        assert_eq!(
            opts(&["src", "--interval=7"]).unwrap().interval,
            Duration::from_secs(7)
        );
        assert_eq!(opts(&["src"]).unwrap().interval, Duration::from_secs(60));
    }

    #[test]
    fn rejects_bad_usage() {
        for bad in [
            &[][..],
            &["--once"],
            &["a", "b"],
            &["src", "--interval"],
            &["src", "--interval", "0"],
            &["src", "--interval", "x"],
            &["src", "--bogus"],
        ] {
            assert!(opts(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_812), (2026, 12, 25));
    }
}
