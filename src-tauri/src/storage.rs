//! Crash-safe JSON persistence shared by rooms, preferences and auto-continue rules.
//!
//! Writes go to a temp file that atomically replaces the real one, so a crash or power cut mid-write
//! can never leave a half-written file. The previous good copy is kept as `.bak`, and a file that
//! cannot be parsed is set aside as `.corrupt-<time>` instead of being silently overwritten.

use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const BACKUP_MIN_AGE: Duration = Duration::from_secs(300);

static WRITE_LOCK: Mutex<()> = Mutex::new(());

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn backup_is_due(backup: &Path) -> bool {
    backup
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map_or(true, |age| age >= BACKUP_MIN_AGE)
}

pub fn atomic_write(path: &Path, body: &str) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock();
    let tmp = sibling(path, ".tmp");
    let backup = sibling(path, ".bak");
    let mut fh = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    fh.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    fh.sync_all().map_err(|e| e.to_string())?;
    drop(fh);
    if path.is_file() && backup_is_due(&backup) {
        let _ = fs::copy(path, &backup);
    }
    // Antivirus / indexers can hold the target open for a moment on Windows
    let mut last_err = String::new();
    for attempt in 0..5u64 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(20 + attempt * 40));
    }
    Err(last_err)
}

pub fn load_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let read = |p: &Path| {
        fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str::<T>(s.trim_start_matches('\u{feff}')).ok())
    };
    if let Some(val) = read(path) {
        return Some(val);
    }
    if path.is_file() {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let _ = fs::copy(path, sibling(path, &format!(".corrupt-{stamp}")));
    }
    read(&sibling(path, ".bak"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orca-control-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn half_written_file_falls_back_to_backup_and_is_preserved() {
        let path = temp_file("rooms.json");
        atomic_write(&path, "[1,2]").unwrap();
        atomic_write(&path, "[1,2,3]").unwrap(); // first copy becomes the backup
        fs::write(&path, "[1,2,").unwrap(); // simulated crash mid-write
        assert_eq!(load_json::<Vec<i32>>(&path), Some(vec![1, 2]));
        let kept = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt-"));
        assert!(kept);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_file_is_none() {
        assert_eq!(load_json::<Vec<i32>>(&temp_file("none.json")), None);
    }
}
