//! End to end: run the built binary against the fixture storage directories.

mod common;

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use bridge_record::Record;
use common::{TempDir, edit_json, fixture};

const BIN: &str = env!("CARGO_BIN_EXE_exporter");
const INFO: &str = "persist/AccessoryInfo.E1911A7085AA.json";

fn command(storage: &Path, output: &Path) -> Command {
    let mut c = Command::new(BIN);
    c.args([
        "--storage".as_ref(),
        storage.as_os_str(),
        "--output".as_ref(),
        output.as_os_str(),
    ])
    .env("RECORD_HOSTNAME", "homebridge-vps")
    .env("RECORD_ADDRESSES", "203.0.113.10, 198.51.100.7");
    c
}

fn expected(name: &str) -> String {
    fs::read_to_string(fixture("expected").join(format!("{name}.json"))).unwrap()
}

fn read_record(path: &Path) -> Option<Record> {
    Record::from_json(&fs::read_to_string(path).ok()?).ok()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn one_shot_writes_a_valid_record() {
    for name in ["unpaired", "paired"] {
        let t = TempDir::new();
        let out = t.path().join("bridge-record.json");
        let o = command(&fixture(name), &out).output().unwrap();
        assert!(o.status.success(), "{name}: {}", stderr(&o));
        let text = fs::read_to_string(&out).unwrap();
        assert_eq!(
            Record::from_json(&text).unwrap(),
            Record::from_json(&expected(name)).unwrap()
        );
        assert_eq!(text, expected(name));
        assert!(stderr(&o).contains("wrote"));

        let again = command(&fixture(name), &out).output().unwrap();
        assert!(again.status.success());
        assert!(
            !stderr(&again).contains("wrote"),
            "unchanged record must not be rewritten"
        );
    }
}

#[test]
fn one_shot_errors_exit_non_zero_and_write_nothing() {
    let t = TempDir::new();
    let out = t.path().join("bridge-record.json");

    let o = command(&fixture("missing-accessory-info"), &out)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("not found"), "{}", stderr(&o));

    for (key, value) in [
        ("RECORD_HOSTNAME", ""),
        ("RECORD_HOSTNAME", "bad.host"),
        ("RECORD_ADDRESSES", "x"),
    ] {
        let o = command(&fixture("unpaired"), &out)
            .env(key, value)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(1), "{key}={value}");
    }
    let o = command(&fixture("unpaired"), &out)
        .env_remove("RECORD_ADDRESSES")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(!out.exists());
}

#[test]
fn failure_keeps_the_last_good_file() {
    let t = TempDir::new();
    let out = t.path().join("bridge-record.json");
    assert!(
        command(&fixture("unpaired"), &out)
            .output()
            .unwrap()
            .status
            .success()
    );
    let o = command(&fixture("missing-accessory-info"), &out)
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert_eq!(fs::read_to_string(&out).unwrap(), expected("unpaired"));
}

#[test]
fn usage_errors_exit_2() {
    let o = Command::new(BIN).arg("--storage").output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("usage: exporter"));
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn watch_follows_changes_and_survives_errors() {
    let storage = TempDir::with_fixture("unpaired");
    let t = TempDir::new();
    let out = t.path().join("bridge-record.json");
    let mut child = Running(
        command(storage.path(), &out)
            .args(["--watch", "0.05"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );

    let unpaired = Record::from_json(&expected("unpaired")).unwrap();
    assert!(wait_for(|| read_record(&out).as_ref() == Some(&unpaired)));

    edit_json(&storage.path().join(INFO), |i| {
        i["pairedClients"] =
            serde_json::json!({"00000000-0000-0000-0000-000000000001": "22".repeat(32)});
    });
    assert!(wait_for(
        || read_record(&out).is_some_and(|r| r.txt["sf"] == "0")
    ));
    let good = fs::read_to_string(&out).unwrap();

    fs::write(storage.path().join(INFO), "{broken").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "watch mode must keep running after an error"
    );
    assert_eq!(fs::read_to_string(&out).unwrap(), good);

    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let mut log = String::new();
    child
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut log)
        .unwrap();
    assert_eq!(log.matches("error:").count(), 1, "{log}");
    assert_eq!(log.matches("wrote").count(), 2, "{log}");
}
