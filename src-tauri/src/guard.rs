//! Notices files that change while a room is only talking or reviewing. Agents are told not to edit
//! in those rounds; this is how the user finds out when one did.
//!
//! Works in Git folders only, where asking what changed is quick and ignores build output.

use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_FILES: usize = 4_000;
const GIT_TIMEOUT: Duration = Duration::from_secs(4);

/// Changed files: path -> (git state, size, modified time)
type Snapshot = BTreeMap<String, (String, u64, u128)>;

fn snapshots() -> &'static Mutex<HashMap<String, Snapshot>> {
    static ALL: OnceLock<Mutex<HashMap<String, Snapshot>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

fn git(ws: &str, args: &[&str]) -> Option<String> {
    let child = Command::new("git")
        .args(["-C", ws])
        .args(args)
        // Reading must never hold the lock an agent's own git command needs
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(child.wait_with_output()));
    match rx.recv_timeout(GIT_TIMEOUT) {
        Ok(Ok(out)) if out.status.success() => Some(String::from_utf8_lossy(&out.stdout).to_string()),
        Ok(_) => None,
        Err(_) => {
            crate::processes::kill_trees(&[pid]);
            None
        }
    }
}

fn snapshot(ws: &str) -> Option<Snapshot> {
    let root = git(ws, &["rev-parse", "--show-toplevel"])?;
    let root = Path::new(root.trim());
    let head = git(ws, &["rev-parse", "HEAD"]).unwrap_or_default();
    let status = git(ws, &["status", "--porcelain=v1", "-z", "-uall", "--no-renames", "--", "."])?;
    let mut out = Snapshot::new();
    out.insert("HEAD".into(), (head.trim().to_string(), 0, 0));
    for entry in status.split('\0').filter(|e| e.len() > 3) {
        if out.len() > MAX_FILES {
            return None;
        }
        let (state, path) = (&entry[..2], &entry[3..]);
        let meta = std::fs::metadata(root.join(path)).ok();
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis());
        out.insert(path.to_string(), (state.to_string(), meta.map_or(0, |m| m.len()), modified));
    }
    Some(out)
}

fn differences(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut paths: Vec<String> = after
        .iter()
        .filter(|(path, now)| before.get(*path) != Some(*now))
        .map(|(path, _)| path.clone())
        .collect();
    paths.extend(before.keys().filter(|path| !after.contains_key(*path)).cloned());
    paths.sort();
    // A commit alone shows as HEAD moving; keep it only when nothing more telling changed
    if paths.len() > 1 {
        paths.retain(|p| p != "HEAD");
    }
    paths
}

/// Remembers the folder as it is before a read-only round. Joining a running round changes nothing.
pub fn before_round(room_id: &str, ws: &str) {
    if snapshots().lock().contains_key(room_id) {
        return;
    }
    if let Some(now) = snapshot(ws) {
        snapshots().lock().insert(room_id.to_string(), now);
    }
}

/// Files that changed since `before_round`. Empty when nothing did or the folder cannot be compared.
pub fn after_round(room_id: &str, ws: &str) -> Vec<String> {
    let Some(before) = snapshots().lock().remove(room_id) else {
        return Vec::new();
    };
    snapshot(ws).map_or_else(Vec::new, |after| differences(&before, &after))
}

pub fn forget(room_id: &str) {
    snapshots().lock().remove(room_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_only_round_that_changes_files_is_noticed() {
        let dir = std::env::temp_dir().join(format!("orca-control-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ws = dir.to_string_lossy().to_string();
        let id = ws.clone();
        before_round(&id, &ws);
        assert!(after_round(&id, &ws).is_empty(), "a folder without Git is left alone");

        git(&ws, &["init", "-q"]).unwrap();
        std::fs::write(dir.join("ملف.txt"), "one").unwrap();
        before_round(&id, &ws);
        assert!(after_round(&id, &ws).is_empty());

        before_round(&id, &ws);
        std::fs::write(dir.join("ملف.txt"), "one two").unwrap();
        std::fs::write(dir.join("new.txt"), "x").unwrap();
        before_round(&id, &ws); // a message joining the round must not hide the change
        assert_eq!(after_round(&id, &ws), vec!["new.txt".to_string(), "ملف.txt".to_string()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
