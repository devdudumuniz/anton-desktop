//! Processor, memory, disks, network traffic. Read only while something shows them.
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use smooth_core::health;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
    /// How much of the time the drive it is on was at work, 0–1.
    pub busy: f32,
    /// False until two valid readings of the same drive are available.
    pub busy_valid: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stats {
    pub sample_id: u64,
    pub sampled_at: i64,
    pub duration_ms: u64,
    /// 0–1.
    pub cpu: f32,
    pub cpu_valid: bool,
    /// Physical total minus available; never a sum of process commit/working sets.
    pub mem_used: u64,
    pub mem_total: u64,
    pub memory: health::Memory,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub down: f64,
    pub up: f64,
    pub network_valid: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Process {
    pub exe: String,
    pub cpu: f32,
    pub cpu_valid: bool,
    /// Resident PRIVATE working set of identified processes with this image path, in bytes.
    /// None is unavailable, not zero. Shared pages are excluded, not counted per process.
    pub memory: Option<u64>,
    /// Private committed virtual memory; may be larger than resident physical memory.
    pub private_commit: Option<u64>,
    /// Full working set only when this image has one process. Never sum shared working sets.
    pub working_set: Option<u64>,
    pub process_count: u32,
    pub measured_count: u32,
    pub commit_count: u32,
}

#[derive(Clone, Debug)]
pub struct Reading {
    pub stats: Stats,
    pub processes: Option<Vec<Process>>,
    pub health: health::Snapshot,
}

#[derive(Default)]
pub struct Sampler {
    cpu: (u64, u64),
    net: Option<(u32, u64, u64, Instant)>,
    sequence: u64,
    /// Idle time and clock of each drive, by its number.
    drives: HashMap<u32, (i64, i64)>,
    /// `(creation_time, kernel + user)` per PID for `top()`.
    per_process: HashMap<u32, (u64, u64)>,
    process_total: u64,
    top_at: Option<Instant>,
}

fn ft(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
fn cpu_times() -> (u64, u64) {
    let (mut i, mut k, mut u) = Default::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
    }
    // Kernel time includes idle time.
    (ft(i), ft(k) + ft(u))
}

impl Sampler {
    pub fn sample(&mut self, disks: bool, disk_activity: bool) -> Stats {
        let started = Instant::now();
        self.sequence = self.sequence.wrapping_add(1);
        let sampled_at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs().min(i64::MAX as u64) as i64).unwrap_or(0);
        let (idle, total) = cpu_times();
        let (di, dt) = (idle.saturating_sub(self.cpu.0), total.saturating_sub(self.cpu.1));
        let first = self.cpu.1 == 0;
        self.cpu = (idle, total);
        let cpu_valid = !first && dt > 0 && total >= idle && di <= dt;
        let memory = system_memory();
        let now = Instant::now();
        let (mut down, mut up) = (0.0, 0.0);
        let mut network_valid = false;
        if let Some((interface, rx, tx)) = traffic() {
            if let Some((was_interface, r0, t0, at)) = self.net {
                let seconds = now.saturating_duration_since(at).as_secs_f64();
                if interface == was_interface && rx >= r0 && tx >= t0 && seconds > 0.0 {
                    (down, up) = ((rx - r0) as f64 / seconds, (tx - t0) as f64 / seconds);
                    network_valid = true;
                }
            }
            self.net = Some((interface, rx, tx, now));
        } else {
            self.net = None;
        }
        let mut list = if disks { self::disks() } else { vec![] };
        if disk_activity && !list.is_empty() {
            self.activity(&mut list);
        } else {
            self.drives.clear();
        }
        Stats { sample_id: self.sequence, sampled_at, duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            cpu: if cpu_valid { (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0) } else { 0.0 }, cpu_valid,
            mem_used: memory.used().unwrap_or(0), mem_total: memory.physical_total.unwrap_or(0), memory, disks: list, down, up, network_valid }
    }

    /// One capture window for existing UI data, health answers and the physical-memory chart.
    /// Only collect process metadata while a visible widget or an explicit query needs it.
    pub fn read(&mut self, disks: bool, disk_activity: bool, applications: bool) -> Reading {
        let started = Instant::now();
        let mut stats = self.sample(disks, disk_activity);
        let (processes, apps) = if applications {
            let (mut rows, coverage) = self.collect_top();
            sort_top(&mut rows, true);
            let apps = health::Applications { rows: rows.iter().map(|p| health::Application {
                exe: p.exe.clone(), cpu: p.cpu_valid.then_some(p.cpu), resident_private: p.memory,
                private_commit: p.private_commit, working_set: p.working_set, process_count: p.process_count,
                measured_count: p.measured_count, commit_count: p.commit_count,
            }).collect(), coverage };
            (Some(rows), Some(apps))
        } else { self.clear_top(); (None, None) };
        stats.duration_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let health = health::Snapshot {
            id: stats.sample_id, at: stats.sampled_at, duration_ms: stats.duration_ms,
            cpu: stats.cpu_valid.then_some(stats.cpu), memory: stats.memory.clone(),
            disks: disks.then(|| stats.disks.iter().map(|d| health::Disk { name: format!("{}:", d.letter), free: d.free,
                total: d.total, busy: (disk_activity && d.busy_valid).then_some(d.busy) }).collect()),
            network: stats.network_valid.then_some(health::Network { down: stats.down, up: stats.up }),
            apps, gpu: None, temperature_c: None,
        };
        Reading { stats, processes, health }
    }

    /// Partitions of one drive share its activity, as in Task Manager.
    fn activity(&mut self, disks: &mut [Disk]) {
        let mut seen = std::collections::HashMap::new();
        for d in disks {
            let Some(n) = drive(d.letter) else { continue };
            let Some(now) = seen.get(&n).copied().or_else(|| drive_times(n)) else { continue };
            seen.insert(n, now);
            if let Some(was) = self.drives.get(&n) {
                d.busy_valid = now.1 > was.1 && now.0 >= was.0;
                if d.busy_valid { d.busy = busy(*was, now); }
            }
        }
        self.drives = seen;
    }

    /// Drop cached per-process timings so reopening the widget starts fresh.
    pub fn clear_top(&mut self) {
        self.per_process.clear();
        self.process_total = 0;
        self.top_at = None;
    }

    /// The hungriest executable images, with private resident bytes added across their PIDs.
    pub fn top(&mut self, n: usize, by_memory: bool) -> Vec<Process> {
        let (mut out, _) = self.collect_top();
        if by_memory { out.retain(|p| p.memory.is_some()); }
        sort_top(&mut out, by_memory);
        out.truncate(n);
        out
    }

    fn collect_top(&mut self) -> (Vec<Process>, health::Coverage) {
        let now = Instant::now();
        // When the widget was closed (e.g. with no stats island on the bar), old deltas are stale.
        if self.top_at.is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(5)) {
            self.clear_top();
        }
        let mut by_exe: HashMap<String, Aggregate> = HashMap::new();
        let mut seen = HashMap::with_capacity(self.per_process.len());
        let mut pids = HashSet::new();
        let mut coverage = health::Coverage::default();
        let (_, total) = cpu_times();
        let dt = if self.process_total > 0 { total.saturating_sub(self.process_total) } else { 0 };
        let mut buf = [0u16; 1024];
        unsafe {
            let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                coverage.truncated = true;
                self.clear_top();
                return (vec![], coverage);
            };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(s, &mut e).is_ok();
            if !more { coverage.truncated = true; }
            while more {
                // Bound the optional scan. A partial scan is explicitly reported, never a total.
                if coverage.enumerated >= 4096 || now.elapsed() >= Duration::from_millis(750) {
                    coverage.truncated = true;
                    break;
                }
                let pid = e.th32ProcessID;
                if pid > 4 && pids.insert(pid) {
                    coverage.enumerated += 1;
                    if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let memory = process_memory(p);
                        let (mut a, mut b, mut k, mut u) = Default::default();
                        let times = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_ok();
                        let mut len = buf.len() as u32;
                        let named = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok()
                            && len > 0 && (len as usize) <= buf.len();
                        let exe = if named { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() };
                        let _ = CloseHandle(p);
                        let (created, used) = (ft(a), ft(k) + ft(u));
                        let previous = self.per_process.get(&pid).copied();
                        let cpu_valid = times && created > 0 && dt > 0 && previous.is_some_and(|(old, was)| old == created && used >= was);
                        let cpu = if cpu_valid { process_cpu(previous, created, used, dt).clamp(0.0, 1.0) } else { 0.0 };
                        if times && created > 0 { seen.insert(pid, (created, used)); }
                        if !exe.is_empty() {
                            coverage.identified += 1;
                            if memory.resident.is_some() { coverage.measured += 1; } else { coverage.unavailable += 1; }
                            // Windows image paths are case-insensitive in the normal application layout.
                            // This is an image group, not guessed ownership of shared WebView runtimes.
                            by_exe.entry(exe.to_lowercase()).or_insert_with(|| Aggregate::new(exe))
                                .add(memory, cpu, cpu_valid);
                        } else { coverage.unavailable += 1; }
                    } else { coverage.inaccessible += 1; }
                }
                more = Process32NextW(s, &mut e).is_ok();
            }
            let _ = CloseHandle(s);
        }
        self.per_process = seen;
        self.process_total = total;
        self.top_at = Some(now);
        (by_exe.into_values().map(Aggregate::finish).collect(), coverage)
    }
}

fn sort_top(rows: &mut [Process], by_memory: bool) {
    if by_memory { rows.sort_by(|a, b| b.memory.cmp(&a.memory).then(a.exe.cmp(&b.exe))); }
    else { rows.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)).then(a.exe.cmp(&b.exe))); }
}

#[derive(Clone, Copy, Default)]
struct ProcessMemory { resident: Option<u64>, committed: Option<u64>, working_set: Option<u64> }
fn process_memory(process: HANDLE) -> ProcessMemory {
    unsafe {
        // Sentinels and the returned cb prevent an EX-only response from masquerading as a
        // measured zero private WS on an older Windows build. Failure never falls back to commit.
        let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 { PrivateWorkingSetSize: usize::MAX, SharedCommitUsage: u64::MAX, ..Default::default() };
        if GetProcessMemoryInfo(process, (&mut ex2 as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(), size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32).is_ok() {
            if let Some(memory) = memory_ex2(&ex2) { return memory; }
        }
        let mut ex = PROCESS_MEMORY_COUNTERS_EX::default();
        if GetProcessMemoryInfo(process, (&mut ex as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32).is_ok() {
            ProcessMemory { resident: None, committed: Some(ex.PrivateUsage as u64), working_set: Some(ex.WorkingSetSize as u64) }
        } else { ProcessMemory::default() }
    }
}

fn memory_ex2(ex2: &PROCESS_MEMORY_COUNTERS_EX2) -> Option<ProcessMemory> {
    if (ex2.cb as usize) < size_of::<PROCESS_MEMORY_COUNTERS_EX>() { return None; }
    let resident = (ex2.cb as usize == size_of::<PROCESS_MEMORY_COUNTERS_EX2>()
        && ex2.PrivateWorkingSetSize <= ex2.WorkingSetSize && ex2.SharedCommitUsage != u64::MAX)
        .then_some(ex2.PrivateWorkingSetSize as u64);
    Some(ProcessMemory { resident, committed: Some(ex2.PrivateUsage as u64), working_set: Some(ex2.WorkingSetSize as u64) })
}

struct Aggregate {
    exe: String,
    cpu: f32,
    cpu_valid: bool,
    resident: Option<u64>,
    committed: Option<u64>,
    working_set: Option<u64>,
    count: u32,
    resident_count: u32,
    commit_count: u32,
}
impl Aggregate {
    fn new(exe: String) -> Self {
        Self { exe, cpu: 0.0, cpu_valid: true, resident: Some(0), committed: Some(0), working_set: None,
            count: 0, resident_count: 0, commit_count: 0 }
    }
    fn add(&mut self, memory: ProcessMemory, cpu: f32, cpu_valid: bool) {
        self.count += 1;
        self.cpu += cpu;
        self.cpu_valid &= cpu_valid;
        if let Some(value) = memory.resident {
            self.resident_count += 1;
            self.resident = self.resident.and_then(|was| was.checked_add(value));
        }
        if let Some(value) = memory.committed {
            self.commit_count += 1;
            self.committed = self.committed.and_then(|was| was.checked_add(value));
        }
        self.working_set = if self.count == 1 { memory.working_set } else { None };
    }
    fn finish(self) -> Process {
        Process { exe: self.exe, cpu: self.cpu.clamp(0.0, 1.0), cpu_valid: self.cpu_valid,
            memory: (self.resident_count > 0).then_some(self.resident).flatten(),
            private_commit: (self.commit_count > 0).then_some(self.committed).flatten(), working_set: self.working_set,
            process_count: self.count, measured_count: self.resident_count, commit_count: self.commit_count }
    }
}

fn system_memory() -> health::Memory {
    let mut memory = health::Memory::default();
    unsafe {
        let mut physical = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut physical).is_ok() && physical.ullTotalPhys > 0 && physical.ullAvailPhys <= physical.ullTotalPhys {
            memory.physical_total = Some(physical.ullTotalPhys);
            memory.physical_available = Some(physical.ullAvailPhys);
        }
        let mut perf = PERFORMANCE_INFORMATION::default();
        if GetPerformanceInfo(&mut perf, size_of::<PERFORMANCE_INFORMATION>() as u32).is_ok() && perf.PageSize > 0 {
            let amount = |pages: usize| (pages as u64).checked_mul(perf.PageSize as u64);
            memory.committed = amount(perf.CommitTotal);
            memory.commit_limit = amount(perf.CommitLimit);
            memory.system_cache = amount(perf.SystemCache);
            memory.kernel_paged = amount(perf.KernelPaged);
            memory.kernel_nonpaged = amount(perf.KernelNonpaged);
            if memory.physical_total.is_none() && perf.PhysicalTotal > 0 && perf.PhysicalAvailable <= perf.PhysicalTotal {
                memory.physical_total = amount(perf.PhysicalTotal);
                memory.physical_available = amount(perf.PhysicalAvailable);
            }
        }
    }
    memory
}

fn process_cpu(old: Option<(u64, u64)>, created: u64, used: u64, dt: u64) -> f32 {
    match old {
        // Ignore a reused PID so a new process does not inherit an old one's CPU delta.
        Some((old_created, old_used)) if old_created == created && dt > 0 => used.saturating_sub(old_used) as f32 / dt as f32,
        _ => 0.0,
    }
}

fn traffic() -> Option<(u32, u64, u64)> {
    unsafe {
        // Only the interface that leads to the internet; virtual ones would count twice.
        let mut i = 0u32;
        if GetBestInterface(u32::from_le_bytes([1, 1, 1, 1]), &mut i) != 0 {
            return None;
        }
        let mut row = MIB_IF_ROW2 { InterfaceIndex: i, ..Default::default() };
        if GetIfEntry2(&mut row).is_err() {
            return None;
        }
        Some((i, row.InOctets, row.OutOctets))
    }
}

/// The part of the time between two readings of (idle time, clock) that was not idle.
fn busy(was: (i64, i64), now: (i64, i64)) -> f32 {
    let (idle, time) = (now.0 - was.0, now.1 - was.1);
    if time <= 0 {
        return 0.0;
    }
    (1.0 - idle as f64 / time as f64).clamp(0.0, 1.0) as f32
}
/// Ask a drive something that needs no rights and does not wake it up.
fn ask<T: Default>(path: &str, code: u32) -> Option<T> {
    unsafe {
        let h = CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let (mut out, mut n) = (T::default(), 0u32);
        let done = DeviceIoControl(h, code, None, 0, Some(&mut out as *mut T as _), size_of::<T>() as u32, Some(&mut n), None);
        let _ = CloseHandle(h);
        done.ok().map(|_| out)
    }
}
/// The number of the drive a letter is on. A volume over several drives has none.
fn drive(letter: char) -> Option<u32> {
    ask::<STORAGE_DEVICE_NUMBER>(&format!(r"\\.\{letter}:"), IOCTL_STORAGE_GET_DEVICE_NUMBER).map(|d| d.DeviceNumber)
}
fn drive_times(n: u32) -> Option<(i64, i64)> {
    ask::<DISK_PERFORMANCE>(&format!(r"\\.\PhysicalDrive{n}"), IOCTL_DISK_PERFORMANCE).map(|p| (p.IdleTime, p.QueryTime))
}

/// The letters of the disks that are built in, or behave like it.
pub(crate) fn fixed() -> Vec<char> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let letters = (0..26u32).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i as u8) as char);
    letters.filter(|l| unsafe { GetDriveTypeW(&HSTRING::from(format!("{l}:\\"))) == FIXED }).collect()
}
pub fn disks() -> Vec<Disk> {
    fixed()
        .into_iter()
        .filter_map(|letter| unsafe {
            let root = HSTRING::from(format!("{letter}:\\"));
            let (mut free, mut total) = (0u64, 0u64);
            GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
            let mut b = [0u16; 64];
            let _ = GetVolumeInformationW(&root, Some(&mut b), None, None, None, None);
            (total > 0).then(|| Disk { letter, label: crate::util::text(&b), free, total, busy: 0.0, busy_valid: false })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_is_the_time_not_idle() {
        assert_eq!(busy((0, 0), (75, 100)), 0.25);
        assert_eq!(busy((50, 100), (50, 200)), 1.0);
        // The two clocks are not read at the very same moment.
        assert_eq!(busy((0, 0), (101, 100)), 0.0);
        assert_eq!(busy((10, 100), (10, 100)), 0.0);
        // After a drive was taken out and another has its number.
        assert_eq!(busy((500, 900), (1, 2)), 0.0);
    }
    #[test]
    fn process_cpu_ignores_reused_pids_and_clears_state() {
        assert_eq!(process_cpu(None, 10, 50, 100), 0.0);
        assert_eq!(process_cpu(Some((10, 20)), 10, 45, 100), 0.25);
        assert_eq!(process_cpu(Some((10, 20)), 99, 45, 100), 0.0);
        let mut s = Sampler { process_total: 123, top_at: Some(Instant::now()), ..Default::default() };
        s.per_process.insert(42, (10, 20));
        s.clear_top();
        assert!(s.per_process.is_empty());
        assert_eq!(s.process_total, 0);
        assert!(s.top_at.is_none());
    }
    #[test]
    fn sample_skips_disks_and_clears_drive_history_when_unused() {
        let mut s = Sampler::default();
        s.drives.insert(0, (10, 20));
        let out = s.sample(false, false);
        assert!(out.disks.is_empty());
        assert!(s.drives.is_empty());
    }
    #[test]
    fn private_resident_and_commit_are_distinct_and_shared_working_sets_are_not_added() {
        let mut group = Aggregate::new("example.exe".into());
        group.add(ProcessMemory { resident: Some(100), committed: Some(600), working_set: Some(400) }, 0.1, true);
        group.add(ProcessMemory { resident: Some(200), committed: Some(900), working_set: Some(500) }, 0.2, true);
        let out = group.finish();
        assert_eq!(out.memory, Some(300));
        assert_eq!(out.private_commit, Some(1500));
        assert_eq!(out.working_set, None);
        assert_eq!((out.process_count, out.measured_count, out.commit_count), (2, 2, 2));
        assert!(out.cpu_valid);
    }
    #[test]
    fn unavailable_or_partial_resident_is_never_replaced_by_private_commit() {
        let mut group = Aggregate::new("example.exe".into());
        group.add(ProcessMemory { resident: None, committed: Some(900), working_set: Some(500) }, 0.0, false);
        let unknown = group.finish();
        assert_eq!(unknown.memory, None);
        assert_eq!(unknown.private_commit, Some(900));
        assert!(!unknown.cpu_valid);
        let mut group = Aggregate::new("example.exe".into());
        group.add(ProcessMemory { resident: Some(100), ..Default::default() }, 0.0, true);
        group.add(ProcessMemory::default(), 0.0, false);
        let partial = group.finish();
        assert_eq!(partial.memory, Some(100));
        assert_eq!((partial.process_count, partial.measured_count), (2, 1));
        assert!(!partial.cpu_valid);
    }
    #[test]
    fn overflow_and_unavailable_values_cannot_be_ranked_as_measured_zero() {
        let mut group = Aggregate::new("overflow.exe".into());
        group.add(ProcessMemory { resident: Some(u64::MAX), committed: Some(u64::MAX), working_set: None }, 0.0, true);
        group.add(ProcessMemory { resident: Some(1), committed: Some(1), working_set: None }, 0.0, true);
        let overflow = group.finish();
        assert_eq!(overflow.memory, None);
        assert_eq!(overflow.private_commit, None);
        let mut rows = vec![Process { exe: "unknown.exe".into(), ..Default::default() },
            Process { exe: "measured.exe".into(), memory: Some(0), ..Default::default() }];
        sort_top(&mut rows, true);
        assert_eq!(rows[0].exe, "measured.exe");
    }
    #[test]
    fn extended_counters_must_confirm_private_resident_support() {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            WorkingSetSize: 400, PrivateUsage: 900, PrivateWorkingSetSize: 100, SharedCommitUsage: 0, ..Default::default() };
        let observed = memory_ex2(&counters).unwrap();
        assert_eq!((observed.resident, observed.committed, observed.working_set), (Some(100), Some(900), Some(400)));
        counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        assert_eq!(memory_ex2(&counters).unwrap().resident, None);
        counters.cb = 0;
        assert!(memory_ex2(&counters).is_none());
        counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        counters.PrivateWorkingSetSize = 401;
        assert_eq!(memory_ex2(&counters).unwrap().resident, None);
        counters.PrivateWorkingSetSize = 0;
        counters.SharedCommitUsage = u64::MAX;
        assert_eq!(memory_ex2(&counters).unwrap().resident, None);
        counters.SharedCommitUsage = 0;
        assert_eq!(memory_ex2(&counters).unwrap().resident, Some(0));
    }
}
