use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir("..").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some(s)
}

fn watch_git_and_ui() {
    println!("cargo:rerun-if-changed=../ui");
    let git_dir = Path::new("../.git");
    if !git_dir.is_dir() {
        return;
    }
    let head = git_dir.join("HEAD");
    println!("cargo:rerun-if-changed={}", head.display());
    println!("cargo:rerun-if-changed={}", git_dir.join("packed-refs").display());
    println!("cargo:rerun-if-changed={}", git_dir.join("index").display());
    if let Ok(head_text) = std::fs::read_to_string(&head) {
        if let Some(ref_path) = head_text.trim().strip_prefix("ref: ") {
            println!("cargo:rerun-if-changed={}", git_dir.join(ref_path).display());
        }
    }
}

fn main() {
    watch_git_and_ui();

    let count = git(&["rev-list", "--count", "HEAD"]).unwrap_or_default();
    let hash = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_default();
    let dirty = git(&["status", "--porcelain"])
        .map(|s| !s.is_empty())
        .unwrap_or(false);

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    // Use commit timestamp for clean builds so rebuilding the same commit is identical.
    let commit_ts_ms = if dirty {
        None
    } else {
        git(&["log", "-1", "--format=%ct"])
            .and_then(|s| s.parse::<i64>().ok())
            .map(|secs| secs * 1000)
    };
    let built_at_ms = commit_ts_ms.unwrap_or(now_ms);

    println!("cargo:rustc-env=ORCA_CONTROL_COMMIT_COUNT={count}");
    println!("cargo:rustc-env=ORCA_CONTROL_COMMIT_HASH={hash}");
    println!("cargo:rustc-env=ORCA_CONTROL_BUILD_TS_MS={built_at_ms}");
    println!("cargo:rustc-env=ORCA_CONTROL_DIRTY={}", if dirty { "1" } else { "0" });

    // The file itself carries the version that the app shows, so other programs can tell which build it is.
    let shown = std::env::var("CARGO_PKG_VERSION").ok().and_then(|package| {
        let (major_minor, _) = package.rsplit_once('.')?;
        count.parse::<u64>().ok().filter(|&n| n > 0).map(|n| format!("{major_minor}.{n}"))
    });
    if let Some(version) = shown.filter(|_| std::env::var_os("TAURI_CONFIG").is_none()) {
        std::env::set_var("TAURI_CONFIG", format!("{{\"version\":\"{version}\"}}"));
        std::env::set_var("CARGO_PKG_VERSION", version); // the texts beside the number, only in this build step
    }

    tauri_build::build()
}
