//! Atomic write of the record file.

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// Writes `data` to `path` through a temp file in the same directory and a
/// rename, unless the file already holds exactly `data`. Returns whether it wrote.
pub fn write_if_changed(path: &Path, data: &str) -> io::Result<bool> {
    match fs::read_to_string(path) {
        Ok(current) if current == data => return Ok(false),
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound || e.kind() == ErrorKind::InvalidData => {}
        Err(e) => return Err(e),
    }

    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let name = path
        .file_name()
        .ok_or(ErrorKind::InvalidInput)?
        .to_string_lossy();
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    let result = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(data.as_bytes())?;
        // Set after creation so the umask can't narrow it; the record server reads it as another user.
        f.set_permissions(Permissions::from_mode(0o644))?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn writes_only_when_changed() {
        let t = TempDir::new();
        let out = t.path().join("bridge-record.json");
        assert!(write_if_changed(&out, "a\n").unwrap());
        let before = fs::metadata(&out).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert!(!write_if_changed(&out, "a\n").unwrap());
        let after = fs::metadata(&out).unwrap();
        assert_eq!(
            (before.ino(), before.mtime_nsec(), before.mtime()),
            (after.ino(), after.mtime_nsec(), after.mtime())
        );
        assert_eq!(after.mode() & 0o777, 0o644);

        assert!(write_if_changed(&out, "b\n").unwrap());
        assert_eq!(fs::read_to_string(&out).unwrap(), "b\n");
        assert_ne!(fs::metadata(&out).unwrap().ino(), before.ino());
        let names: Vec<_> = fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["bridge-record.json"]);
    }

    #[test]
    fn missing_directory_is_an_error_and_leaves_nothing() {
        let t = TempDir::new();
        assert!(write_if_changed(&t.path().join("no/such/dir/out.json"), "a").is_err());
        assert_eq!(fs::read_dir(t.path()).unwrap().count(), 0);
    }
}
