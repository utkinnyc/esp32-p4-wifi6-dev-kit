use std::fs;
use std::path::Path;

use bridge_record::Record;

fn examples(prefix: &str) -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut out: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(prefix))
        .map(|p| (p.display().to_string(), fs::read_to_string(&p).unwrap()))
        .collect();
    out.sort();
    assert!(!out.is_empty(), "no {prefix}*.json examples");
    out
}

#[test]
fn valid_examples_pass() {
    for (path, json) in examples("valid-") {
        assert!(
            Record::from_json(&json).is_ok(),
            "{path}: {:?}",
            Record::from_json(&json)
        );
    }
}

#[test]
fn invalid_examples_fail() {
    for (path, json) in examples("invalid-") {
        assert!(
            Record::from_json(&json).is_err(),
            "{path} should be rejected"
        );
    }
}
