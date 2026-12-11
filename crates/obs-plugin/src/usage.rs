//! OBS のプロセスの使用状況（メモリ・ハンドル・スレッド）を測って、ログの1行にする。
//!
//! 「時間がたつほど増えていないか」を後からログで見るためのもの。測る部分は Windows の関数、
//! 文の整形と「5分に1回」の判定は OBS にも Windows にも依存しない（試験できる）。

use std::time::{Duration, Instant};

/// ログに出す間隔
pub const LOG_INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    /// プライベートメモリ（バイト）。測れなければ None
    pub private_bytes: Option<u64>,
    pub handles: Option<u32>,
    pub threads: Option<u32>,
    pub participants: usize,
    pub held_items: usize,
}

fn or_dash<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or("不明".to_string(), |v| v.to_string())
}

/// 「使用状況: メモリ（プライベート）◯◯MB、ハンドル数 ◯◯、スレッド数 ◯◯、参加者 ◯人、保持している項目 ◯個」
pub fn format_line(u: &Usage) -> String {
    let mb = u.private_bytes.map(|b| (b + 512 * 1024) / (1024 * 1024));
    format!(
        "使用状況: メモリ（プライベート）{}MB、ハンドル数 {}、スレッド数 {}、参加者 {}人、保持している項目 {}個",
        or_dash(mb),
        or_dash(u.handles),
        or_dash(u.threads),
        u.participants,
        u.held_items
    )
}

/// 「最初の1回はすぐ、そのあとは一定の間隔ごとに1回」を答える
pub struct Throttle {
    every: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub fn new(every: Duration) -> Self {
        Self { every, last: None }
    }

    pub fn due(&mut self, now: Instant) -> bool {
        match self.last {
            Some(t) if now.saturating_duration_since(t) < self.every => false,
            _ => {
                self.last = Some(now);
                true
            }
        }
    }
}

/// いまの使用状況を測る。測れなかった項目は None
pub fn sample(participants: usize, held_items: usize) -> Usage {
    let (private_bytes, handles, threads) = os_counters();
    Usage { private_bytes, handles, threads, participants, held_items }
}

#[cfg(windows)]
fn os_counters() -> (Option<u64>, Option<u32>, Option<u32>) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetProcessHandleCount};

    unsafe {
        let process = GetCurrentProcess();

        let mut mem: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let private = if GetProcessMemoryInfo(process, &mut mem as *mut _ as *mut _, mem.cb) != 0 { Some(mem.PrivateUsage as u64) } else { None };

        let mut h: u32 = 0;
        let handles = if GetProcessHandleCount(process, &mut h) != 0 { Some(h) } else { None };

        let mut threads = None;
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        // INVALID_HANDLE_VALUE は -1
        if !snap.is_null() && snap as isize != -1 {
            let pid = GetCurrentProcessId();
            let mut e: THREADENTRY32 = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut n = 0u32;
            let mut ok = Thread32First(snap, &mut e) != 0;
            while ok {
                if e.th32OwnerProcessID == pid {
                    n += 1;
                }
                ok = Thread32Next(snap, &mut e) != 0;
            }
            threads = Some(n);
            CloseHandle(snap);
        }
        (private, handles, threads)
    }
}

#[cfg(not(windows))]
fn os_counters() -> (Option<u64>, Option<u32>, Option<u32>) {
    (None, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_has_all_fields() {
        let u = Usage { private_bytes: Some(512 * 1024 * 1024 + 300_000), handles: Some(2345), threads: Some(120), participants: 3, held_items: 17 };
        assert_eq!(format_line(&u), "使用状況: メモリ（プライベート）512MB、ハンドル数 2345、スレッド数 120、参加者 3人、保持している項目 17個");
    }

    #[test]
    fn unknown_values_are_shown_as_fumei() {
        let u = Usage { private_bytes: None, handles: None, threads: None, participants: 0, held_items: 0 };
        assert!(format_line(&u).contains("メモリ（プライベート）不明MB、ハンドル数 不明、スレッド数 不明"));
    }

    #[test]
    fn megabytes_round_to_nearest() {
        let u = |b| Usage { private_bytes: Some(b), handles: None, threads: None, participants: 0, held_items: 0 };
        assert!(format_line(&u(1024 * 1024 * 10 + 600 * 1024)).contains("11MB"));
        assert!(format_line(&u(1024 * 1024 * 10 + 100 * 1024)).contains("10MB"));
    }

    #[test]
    fn throttle_fires_first_then_every_interval() {
        let t0 = Instant::now();
        let mut t = Throttle::new(Duration::from_secs(300));
        assert!(t.due(t0));
        assert!(!t.due(t0 + Duration::from_secs(1)));
        assert!(!t.due(t0 + Duration::from_secs(299)));
        assert!(t.due(t0 + Duration::from_secs(300)));
        assert!(!t.due(t0 + Duration::from_secs(301)));
        assert!(t.due(t0 + Duration::from_secs(600)));
    }

    #[cfg(windows)]
    #[test]
    fn os_counters_are_measured_on_windows() {
        let u = sample(1, 2);
        assert!(u.private_bytes.unwrap_or(0) > 0);
        assert!(u.handles.unwrap_or(0) > 0);
        assert!(u.threads.unwrap_or(0) > 0);
    }
}
