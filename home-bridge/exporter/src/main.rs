//! Writes the bridge record (contract v1) for a Homebridge storage directory.

mod output;
mod record;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod testutil;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use record::Env;

const USAGE: &str = "usage: exporter --storage DIR --output FILE [--watch SECONDS]";

#[derive(Debug, PartialEq)]
struct Args {
    storage: PathBuf,
    output: PathBuf,
    watch: Option<Duration>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let (mut storage, mut output, mut watch) = (None, None, None);
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--storage" => storage = Some(PathBuf::from(value()?)),
            "--output" => output = Some(PathBuf::from(value()?)),
            "--watch" => {
                let v = value()?;
                let secs = v
                    .parse::<f64>()
                    .ok()
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .ok_or(format!(
                        "--watch must be a positive number of seconds, not {v:?}"
                    ))?;
                watch = Some(Duration::from_secs_f64(secs));
            }
            _ => return Err(format!("unknown argument {flag:?}")),
        }
    }
    Ok(Args {
        storage: storage.ok_or("--storage is required")?,
        output: output.ok_or("--output is required")?,
        watch,
    })
}

fn export_once(storage: &Path, output: &Path, env: &Env) -> Result<bool, String> {
    let record = record::build(storage, env)?;
    let errs = record.validate();
    if !errs.is_empty() {
        return Err(format!("invalid record: {}", errs.join("; ")));
    }
    output::write_if_changed(output, &record.to_json())
        .map_err(|e| format!("{}: {e}", output.display()))
}

/// UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
fn timestamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

fn log(message: &str) {
    eprintln!("{} exporter: {message}", timestamp(SystemTime::now()));
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("exporter: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let env = Env::from_process();

    let Some(interval) = args.watch else {
        return match export_once(&args.storage, &args.output, &env) {
            Ok(wrote) => {
                if wrote {
                    log(&format!("wrote {}", args.output.display()));
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                log(&format!("error: {e}"));
                ExitCode::FAILURE
            }
        };
    };

    // Keep the last good file on errors, and log each distinct error once.
    let mut last_error = None;
    loop {
        match export_once(&args.storage, &args.output, &env) {
            Ok(wrote) => {
                if wrote {
                    log(&format!("wrote {}", args.output.display()));
                }
                last_error = None;
            }
            Err(e) => {
                if last_error.as_ref() != Some(&e) {
                    log(&format!("error: {e}"));
                }
                last_error = Some(e);
            }
        }
        std::thread::sleep(interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Result<Args, String> {
        parse_args(s.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_arguments() {
        assert_eq!(
            args("--storage s --output o --watch 0.5").unwrap(),
            Args {
                storage: "s".into(),
                output: "o".into(),
                watch: Some(Duration::from_millis(500)),
            }
        );
        assert_eq!(args("--output o --storage s").unwrap().watch, None);
    }

    #[test]
    fn rejects_bad_arguments() {
        for (a, msg) in [
            ("--output o", "--storage is required"),
            ("--storage s", "--output is required"),
            ("--storage", "--storage needs a value"),
            ("--storage s --output o --watch 0", "--watch must be"),
            ("--storage s --output o --watch -1", "--watch must be"),
            ("--storage s --output o --watch inf", "--watch must be"),
            ("--storage s --output o extra", "unknown argument"),
        ] {
            assert!(args(a).unwrap_err().contains(msg), "{a}");
        }
    }

    #[test]
    fn formats_utc_timestamps() {
        let at = |s| timestamp(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_798_243_199), "2026-12-25T23:59:59Z");
    }
}
