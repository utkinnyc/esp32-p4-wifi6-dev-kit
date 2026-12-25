//! `validate-record FILE...`: exit 0 if every file is a valid bridge record,
//! 1 if any is not (problems on stderr), 2 on bad usage.

use std::process::ExitCode;

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: validate-record FILE...");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in &paths {
        let errs = match std::fs::read_to_string(path) {
            Ok(json) => bridge_record::Record::from_json(&json)
                .err()
                .unwrap_or_default(),
            Err(e) => vec![e.to_string()],
        };
        for e in &errs {
            eprintln!("{path}: {e}");
        }
        failed |= !errs.is_empty();
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
