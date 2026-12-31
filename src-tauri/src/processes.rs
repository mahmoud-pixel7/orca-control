//! Finds Orca's own processes, measures them and ends them, straight through Windows.
//!
//! Asking PowerShell or Orca's command line for this starts a whole program each time, which costs
//! more than the answer is worth when it is needed every few seconds.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{
    AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetStdHandle,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// An open process, closed again when dropped.
struct Handle(HANDLE);

impl Handle {
    fn open(pid: u32, access: u32) -> Option<Self> {
        let h = unsafe { OpenProcess(access, 0, pid) };
        (!h.is_null()).then_some(Self(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    /// Lower-case full path; empty for processes Windows does not let us look into
    pub path: String,
    /// Start time, used to tell a real child from a reused parent ID
    pub started: u64,
}

impl Proc {
    fn read(pid: u32, parent: u32) -> Self {
        let mut found = Self { pid, parent, path: String::new(), started: 0 };
        let Some(h) = Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
            return found;
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        if unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) } != 0 {
            found.path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        }
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut a, mut b, mut c) = (zero, zero, zero, zero);
        if unsafe { GetProcessTimes(h.0, &mut created, &mut a, &mut b, &mut c) } != 0 {
            found.started = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        }
        found
    }

    fn age_ms(&self) -> i64 {
        const FROM_1601_TO_1970_MS: i64 = 11_644_473_600_000;
        crate::orca_rpc::now_ms() - ((self.started / 10_000) as i64 - FROM_1601_TO_1970_MS)
    }

    fn file_name(&self) -> &str {
        self.path.rsplit('\\').next().unwrap_or("")
    }

    /// Orca's desktop app, its server, and its terminal host. Orca Control itself never matches.
    pub fn is_orca(&self) -> bool {
        self.path.contains(r"\programs\orca\")
            || self.path.contains(r"\orca\orcad-artifacts\")
            || self.path.contains(r"\orca\daemon-host-profiles\")
    }
}

pub fn snapshot() -> Vec<Proc> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            out.push(Proc::read(entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    out
}

pub fn orca_processes() -> Vec<Proc> {
    snapshot().into_iter().filter(Proc::is_orca).collect()
}

/// The given processes and everything they started, each parent before its children.
fn with_descendants(all: &[Proc], roots: &[u32]) -> Vec<Proc> {
    let by_pid: HashMap<u32, &Proc> = all.iter().map(|p| (p.pid, p)).collect();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut out: Vec<Proc> = Vec::new();
    for root in roots.iter().filter_map(|pid| by_pid.get(pid)) {
        if seen.insert(root.pid) {
            out.push((*root).clone());
        }
    }
    let mut next = 0;
    while next < out.len() {
        let parent = out[next].clone();
        for child in all {
            if child.parent == parent.pid && child.started >= parent.started && seen.insert(child.pid) {
                out.push(child.clone());
            }
        }
        next += 1;
    }
    out
}

pub fn memory_mb(list: &[Proc]) -> f64 {
    let bytes: usize = list
        .iter()
        .filter_map(|p| {
            let h = Handle::open(p.pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
            let mut info: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            (unsafe { K32GetProcessMemoryInfo(h.0, &mut info, size) } != 0).then_some(info.WorkingSetSize)
        })
        .sum();
    (bytes as f64 / 1_048_576.0 * 10.0).round() / 10.0
}

/// Ends the processes with everything they started.
pub fn kill_trees(roots: &[u32]) {
    if roots.is_empty() {
        return;
    }
    for p in with_descendants(&snapshot(), roots) {
        if p.pid == std::process::id() {
            continue;
        }
        if let Some(h) = Handle::open(p.pid, PROCESS_TERMINATE) {
            unsafe { TerminateProcess(h.0, 1) };
        }
    }
}

/// True once the process is gone, or was never there.
pub fn wait_exit(pid: u32, limit: Duration) -> bool {
    let Some(h) = Handle::open(pid, PROCESS_SYNCHRONIZE) else {
        return true;
    };
    (unsafe { WaitForSingleObject(h.0, limit.as_millis() as u32) }) != WAIT_TIMEOUT
}

unsafe extern "system" fn ignore_ctrl(_: u32) -> i32 {
    1
}

/// Presses Ctrl+C in the hidden console of a process, which is how Orca's server is asked to finish
/// cleanly. Orca Control has no console of its own, so it can borrow that one for a moment.
pub fn press_ctrl_c(pid: u32) -> bool {
    // Borrowing a console replaces the standard handles, and they are dead once it is given back:
    // every program started after that would fail with "The handle is invalid"
    const STD: [u32; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    unsafe {
        let own = STD.map(|which| GetStdHandle(which));
        if AttachConsole(pid) == 0 {
            return false;
        }
        SetConsoleCtrlHandler(Some(ignore_ctrl), 1);
        let sent = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) != 0;
        std::thread::sleep(Duration::from_millis(120));
        FreeConsole();
        for (which, handle) in STD.into_iter().zip(own) {
            SetStdHandle(which, handle);
        }
        SetConsoleCtrlHandler(Some(ignore_ctrl), 0);
        sent
    }
}

/// Full command line of a process.
fn command_line(pid: u32) -> Option<String> {
    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum: u16,
        buffer: *const u16,
    }
    type Query = unsafe extern "system" fn(HANDLE, i32, *mut c_void, u32, *mut u32) -> i32;
    const COMMAND_LINE: i32 = 60;

    let h = Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let ntdll: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    unsafe {
        let module = GetModuleHandleW(ntdll.as_ptr());
        let address = GetProcAddress(module, c"NtQueryInformationProcess".as_ptr().cast())?;
        let query: Query = std::mem::transmute(address);
        let mut size = 0u32;
        query(h.0, COMMAND_LINE, std::ptr::null_mut(), 0, &mut size);
        if size == 0 {
            return None;
        }
        // u64 storage keeps the structure at the front aligned
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
        let room = (buf.len() * 8) as u32;
        if query(h.0, COMMAND_LINE, buf.as_mut_ptr().cast(), room, &mut size) < 0 {
            return None;
        }
        let text = &*buf.as_ptr().cast::<UnicodeString>();
        if text.buffer.is_null() {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text.buffer, usize::from(text.length) / 2)))
    }
}

/// Its data is in Orca's own folder, or in a temporary one when Orca had to start it a second time.
fn is_hidden_browser(path_name: &str, command: &str) -> bool {
    path_name == "orca.exe"
        && (command.contains("browser-sidecar-profile") || command.contains(r"\orcad-browser-"))
        && command.contains("--serve-port")
        && !command.contains("--type=")
}

/// The browser Orca's server keeps ready for agents that browse. Orca Control never uses it, it takes
/// more than half of Orca's memory, and the server carries on without it. One that is still coming up
/// is left alone, because Orca answers an early end by starting it again.
pub fn hidden_browser() -> Vec<u32> {
    orca_processes()
        .iter()
        .filter(|p| p.file_name() == "orca.exe" && p.age_ms() > 8_000)
        .filter(|p| command_line(p.pid).map_or(false, |c| is_hidden_browser(p.file_name(), &c)))
        .map(|p| p.pid)
        .collect()
}

fn is_codex_desktop_proc(path_lower: &str, cmd_lower: Option<&str>) -> bool {
    if !path_lower.contains(r"\openai.codex_") {
        return false;
    }
    if path_lower.ends_with(r"\app\chatgpt.exe") {
        return true;
    }
    if path_lower.ends_with(r"\app\resources\codex.exe") {
        if let Some(cmd) = cmd_lower {
            return (cmd.contains("app-server") || cmd.contains("exec-server"))
                && !cmd.contains("exec resume");
        }
    }
    false
}

/// Processes belonging to the Codex Desktop app (and its bundled app-server/exec-server).
/// Never matches standalone `codex.exe exec resume` invocations started by Orca Control.
pub fn codex_desktop_processes() -> Vec<Proc> {
    snapshot()
        .into_iter()
        .filter(|p| {
            if !p.path.contains(r"\openai.codex_") {
                return false;
            }
            if p.path.ends_with(r"\app\chatgpt.exe") {
                return true;
            }
            if p.path.ends_with(r"\app\resources\codex.exe") {
                let cmd = command_line(p.pid).map(|c| c.to_ascii_lowercase());
                return is_codex_desktop_proc(&p.path, cmd.as_deref());
            }
            false
        })
        .collect()
}

/// Closes the Codex Desktop app so its exclusive thread writer locks are released.
/// Returns the number of root processes closed.
pub fn stop_codex_desktop(wait: Duration) -> usize {
    let procs = codex_desktop_processes();
    if procs.is_empty() {
        return 0;
    }
    let pids: Vec<u32> = procs.iter().map(|p| p.pid).collect();
    kill_trees(&pids);
    let per_wait = Duration::from_millis((wait.as_millis() as u64 / pids.len().max(1) as u64).clamp(100, 1_500));
    for pid in &pids {
        let _ = wait_exit(*pid, per_wait);
    }
    pids.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, parent: u32, started: u64, path: &str) -> Proc {
        Proc { pid, parent, path: path.to_lowercase(), started }
    }

    #[test]
    fn only_orca_itself_counts_as_orca() {
        let is = |path: &str| proc(1, 0, 0, path).is_orca();
        assert!(is(r"C:\Users\me\AppData\Local\Programs\Orca\Orca.exe"));
        assert!(is(r"C:\Users\me\AppData\Roaming\orca\orcad-artifacts\win32-x64\runtimes\node-86\node.exe"));
        assert!(is(r"C:\Users\me\AppData\Local\Orca\daemon-host-profiles\26\1.4\build\Orca.exe"));
        assert!(!is(r"C:\Users\me\AppData\Local\OrcaControl\orca-control.exe"));
        assert!(!is(r"C:\Projects\Orca\dashboard\src-tauri\target\release\orca-control.exe"));
        assert!(!is(r"C:\Program Files\nodejs\node.exe"));
    }

    #[test]
    fn a_tree_skips_processes_that_only_reuse_the_parent_id() {
        let all = [proc(10, 1, 100, "a"), proc(11, 10, 150, "b"), proc(12, 11, 160, "c"), proc(13, 10, 50, "older"), proc(14, 1, 200, "other")];
        let pids: Vec<u32> = with_descendants(&all, &[10]).iter().map(|p| p.pid).collect();
        assert_eq!(pids, [10, 11, 12]);
    }

    #[test]
    fn the_hidden_browser_is_told_apart_from_the_server_and_the_desktop() {
        let browser = r"Orca.exe --serve --serve-port 63640 --serve-json --user-data-dir=C:\orca\browser-sidecar-profile";
        assert!(is_hidden_browser("orca.exe", browser));
        assert!(is_hidden_browser("orca.exe", &browser.replace("orca\\browser-sidecar-profile", "Temp\\orcad-browser-VVtcjH")));
        assert!(!is_hidden_browser("orca.exe", &format!("{browser} --type=renderer")));
        assert!(!is_hidden_browser("orca.exe", r"Orca.exe C:\out\cli\index.js serve --no-pairing"));
        assert!(!is_hidden_browser("orca.exe", r"C:\Programs\Orca\Orca.exe"));
        assert!(!is_hidden_browser("node.exe", browser));
    }

    #[test]
    fn reads_this_process() {
        let me = std::process::id();
        let all = snapshot();
        let mine = all.iter().find(|p| p.pid == me).expect("this process is listed");
        assert!((0..600_000).contains(&mine.age_ms()) && mine.path.ends_with(".exe"));
        assert!(memory_mb(std::slice::from_ref(mine)) > 1.0);
        assert!(command_line(me).unwrap().to_lowercase().contains("orca_control"));
    }
}
