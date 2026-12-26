//! What needs the system itself: tying Java to the life of this app, metrics, the Recycle Bin and the firewall.
use crate::error::{AppError, Result};
use std::{io, path::Path, sync::Arc, time::{SystemTime, UNIX_EPOCH}};
use tokio::process::{Child, Command};

#[cfg(windows)]
use win as sys;
#[cfg(unix)]
use linux as sys;

/// Ties every process started through it to this app: if the app dies for any reason, they die too, with their children.
/// Clones share one job. When the last clone is dropped, everything in the job ends, so the app keeps one until it closes.
#[derive(Clone)]
pub struct Job(Arc<sys::Job>);

impl Default for Job { fn default() -> Self { Self::new() } }
impl Job {
    /// Never fails: without a job the servers still work, only the protection is missing (see `ready`).
    pub fn new() -> Self { Self(Arc::new(sys::Job::new())) }
    pub fn ready(&self) -> bool { self.0.ready() }
    /// Starts a program with no window and already inside the job, so nothing it starts can be outside.
    pub fn spawn(&self, cmd: &mut Command) -> io::Result<Child> { sys::spawn(cmd, Some(&self.0)) }
}
/// The same hidden start, without the protection.
pub fn spawn_free(cmd: &mut Command) -> io::Result<Child> { sys::spawn(cmd, None) }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample { pub cpu_ms: u64, pub ram: u64 }
/// Total CPU time and working set of one process, or `None` when it no longer exists.
pub fn sample(pid: u32) -> Option<Sample> { sys::sample(pid) }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory { pub total: u64, pub free: u64 }
/// Physical memory of the PC. `free` is what programs can still get, as Windows reports it.
pub fn memory() -> Memory {
    let Ok(mut s) = sysinfo::System::new() else { return Memory { total: 0, free: 0 } };
    s.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
    Memory { total: s.total_memory(), free: s.available_memory() }
}

/// CPU share of the whole PC since the previous sample.
#[derive(Debug, Clone)]
pub struct CpuMeter { cores: f64, last: Option<(f64, f64)> }
impl Default for CpuMeter { fn default() -> Self { Self::new() } }
impl CpuMeter {
    pub fn new() -> Self { Self::with_cores(std::thread::available_parallelism().map_or(1, |n| n.get())) }
    pub fn with_cores(cores: usize) -> Self { Self { cores: cores as f64, last: None } }
    pub fn push(&mut self, cpu_ms: u64) -> f64 { self.push_at(cpu_ms, now_ms()) }
    pub fn push_at(&mut self, cpu_ms: u64, now: u64) -> f64 {
        let (cpu, now) = (cpu_ms as f64, now as f64);
        match self.last.replace((now, cpu)) {
            Some((t, before)) if now > t => ((cpu - before) / (now - t) / self.cores * 100.0).clamp(0.0, 100.0),
            _ => 0.0,
        }
    }
}
/// Milliseconds since 1970, like `Date.now()`.
pub fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

/// Moves a file or folder to the Recycle Bin. It fails, and deletes nothing, if Windows could only delete it for good.
pub async fn trash(path: &Path) -> Result<()> {
    let p = path.to_path_buf();
    tokio::task::spawn_blocking(move || sys::trash(&p)).await.map_err(AppError::unexpected)?
}

/// Asks for administrator rights and lets friends reach this Java, on private networks only.
/// Returns once Windows accepts or refuses to start `netsh`; its own result is not known.
pub async fn allow_in_firewall(name: &str, port: u16, java: &Path) -> Result<()> {
    let args = firewall_args(name, port, java).ok_or_else(|| AppError::new("firewallFailed"))?;
    let ok = tokio::task::spawn_blocking(move || sys::run_netsh_elevated(&args)).await.unwrap_or(false);
    if ok { Ok(()) } else { Err(AppError::new("firewallFailed")) }
}
/// The arguments for `netsh`, or `None` if a value could change the meaning of the command that runs as administrator.
pub fn firewall_args(name: &str, port: u16, java: &Path) -> Option<String> {
    let label: String = name.chars().map(|c| if "\"%^&|<>".contains(c) { ' ' } else { c }).collect();
    let exe = java.to_str()?;
    let bad = |c: char| c == '"' || matches!(c, '\0' | '\r' | '\n');
    if label.contains(bad) || exe.contains(bad) || exe.is_empty() { return None; }
    Some(format!("advfirewall firewall add rule name=\"Egg-N-Play: {label} ({port})\" dir=in action=allow protocol=TCP localport={port} profile=private program=\"{exe}\""))
}

#[cfg(unix)]
mod linux {
    //! Only for development and tests: the app itself is for Windows.
    use super::*;
    use std::sync::{Mutex, PoisonError};

    /// Leaders of the process groups, with their start time so a reused number is never touched.
    pub struct Job(Mutex<Vec<(i32, u64)>>);
    impl Job {
        pub fn new() -> Self { Self(Mutex::new(Vec::new())) }
        pub fn ready(&self) -> bool { true }
    }
    impl Drop for Job {
        fn drop(&mut self) {
            for &(group, born) in self.0.get_mut().unwrap_or_else(PoisonError::into_inner).iter() {
                if start_time(group).is_none_or(|t| t == born) {
                    // SAFETY: plain system call without pointers. The group is ours: a number stays taken while its group has members.
                    unsafe { libc::killpg(group, libc::SIGKILL) };
                }
            }
        }
    }
    fn fields(pid: i32) -> Option<Vec<String>> {
        let s = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
        let s = String::from_utf8_lossy(&s);
        Some(s.get(s.rfind(')')? + 2..)?.split(' ').map(str::to_owned).collect())
    }
    fn start_time(pid: i32) -> Option<u64> { fields(pid)?.get(19)?.parse().ok() }

    pub fn spawn(cmd: &mut Command, job: Option<&Job>) -> io::Result<Child> {
        if job.is_some() {
            let parent = std::process::id();
            cmd.process_group(0);
            // SAFETY: between fork and exec it only makes two system calls that are safe there and allocates nothing.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 { return Err(io::Error::last_os_error()); }
                    if libc::getppid() as u32 != parent { return Err(io::Error::from_raw_os_error(libc::ESRCH)); }
                    Ok(())
                })
            };
        }
        let child = cmd.spawn()?;
        if let (Some(job), Some(pid)) = (job, child.id()) {
            let pid = pid as i32;
            if let Some(t) = start_time(pid) { job.0.lock().unwrap_or_else(PoisonError::into_inner).push((pid, t)); }
        }
        Ok(child)
    }
    pub fn sample(pid: u32) -> Option<Sample> {
        let f = fields(pid as i32)?;
        let n = |i: usize| f.get(i).and_then(|x| x.parse::<u64>().ok());
        Some(Sample { cpu_ms: (n(11)? + n(12)?) * 10, ram: n(21)? * 4096 })
    }
    pub fn trash(_: &Path) -> Result<()> { Err(AppError::unexpected("the Recycle Bin needs Windows")) }
    pub fn run_netsh_elevated(_: &str) -> bool { false }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}};
    use windows::core::{implement, Ref, HRESULT, PCWSTR};
    use windows::Win32::{
        Foundation::{E_ABORT, FILETIME, HANDLE},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32},
            JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            SystemInformation::GetSystemDirectoryW,
            Threading::{GetProcessTimes, OpenProcess, OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, PROCESS_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME},
        },
        UI::Shell::{
            FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName, ShellExecuteExW, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE,
            FOFX_SHOWELEVATIONPROMPT, FOF_NOERRORUI, FOF_NO_UI, FOF_SILENT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    };

    /// Closes the handle when dropped.
    struct Owned(OwnedHandle);
    impl Owned {
        /// # Safety
        /// `h` must be an open handle that nobody else closes.
        unsafe fn new(h: HANDLE) -> Self {
            // SAFETY: promised by the caller.
            Self(unsafe { OwnedHandle::from_raw_handle(h.0) })
        }
        fn get(&self) -> HANDLE { HANDLE(self.0.as_raw_handle()) }
    }
    fn wide(s: &std::ffi::OsStr) -> Vec<u16> { s.encode_wide().chain([0]).collect() }

    pub struct Job(Option<Owned>);
    impl Job {
        pub fn new() -> Self { Self(Self::create().ok()) }
        fn create() -> windows::core::Result<Owned> {
            // SAFETY: no attributes and no name. The new handle has no other owner, and children cannot inherit it.
            let job = unsafe { Owned::new(CreateJobObjectW(None, PCWSTR::null())?) };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: pointer and size describe `info`, which is the structure for this class and outlives the call.
            unsafe { SetInformationJobObject(job.get(), JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32)? };
            Ok(job)
        }
        pub fn ready(&self) -> bool { self.0.is_some() }
    }

    pub fn spawn(cmd: &mut Command, job: Option<&Job>) -> io::Result<Child> {
        let Some(job) = job.and_then(|j| j.0.as_ref()) else { return cmd.creation_flags(CREATE_NO_WINDOW.0).spawn(); };
        // It starts frozen, so it cannot create anything before it is inside the job.
        let mut child = cmd.creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0).spawn()?;
        if let Some(h) = child.raw_handle() {
            // SAFETY: both handles are open: `job` is borrowed and `child` is alive. As before, a refusal does not stop the server.
            let _ = unsafe { AssignProcessToJobObject(job.get(), HANDLE(h)) };
        }
        let woken = child.id().map_or(Err(io::ErrorKind::NotFound.into()), resume);
        if let Err(e) = woken { let _ = child.start_kill(); return Err(e); }
        Ok(child)
    }
    /// Wakes a process that was created frozen. The standard library does not give its main thread, so it is looked up.
    fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: no pointers. The new handle has no other owner.
        let snap = unsafe { Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?) };
        let mut t = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut woken = false;
        // SAFETY: `t` is valid for writing and has its size set, as both calls need.
        let mut more = unsafe { Thread32First(snap.get(), &mut t) };
        while more.is_ok() {
            if t.th32OwnerProcessID == pid {
                // SAFETY: opens by number, without pointers. The new handle has no other owner and is open during the call.
                woken |= unsafe { let h = Owned::new(OpenThread(THREAD_SUSPEND_RESUME, false, t.th32ThreadID)?); ResumeThread(h.get()) != u32::MAX };
            }
            // SAFETY: as above.
            more = unsafe { Thread32Next(snap.get(), &mut t) };
        }
        if woken { Ok(()) } else { Err(io::Error::other("the new process could not be resumed")) }
    }

    pub fn sample(pid: u32) -> Option<Sample> {
        // SAFETY: opens by number, without pointers. The new handle has no other owner.
        let h = unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?) };
        let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the handle is open and the four places are valid for writing.
        unsafe { GetProcessTimes(h.get(), &mut created, &mut ended, &mut kernel, &mut user).ok()? };
        let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of_val(&m) as u32;
        // SAFETY: the handle is open and pointer and size describe `m`.
        let known = unsafe { K32GetProcessMemoryInfo(h.get(), &mut m, size) }.as_bool();
        Some(Sample { cpu_ms: (ticks(kernel) + ticks(user)) / 10_000, ram: if known { m.WorkingSetSize as u64 } else { 0 } })
    }

    /// COM for this thread while it lives.
    struct Com(bool);
    impl Com {
        fn start() -> Self {
            // SAFETY: no pointers. Each success is balanced in `drop` on the same thread, because `Com` never leaves its function.
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances the successful call in `start`.
                unsafe { CoUninitialize() }
            }
        }
    }

    pub fn trash(path: &Path) -> Result<()> {
        if !path.is_absolute() { return Err(AppError::unexpected(format!("not a full path: {}", path.display()))); }
        std::fs::symlink_metadata(path).map_err(|e| AppError::io(e, path))?;
        let _com = Com::start();
        recycle(path).map_err(|e| {
            // 0x8007xxxx carries a plain Windows error, which has its own message for the person.
            if (e.code().0 as u32) >> 16 == 0x8007 { AppError::io(io::Error::from_raw_os_error(e.code().0 & 0xffff), path) } else { AppError::unexpected(format!("{e}: {}", path.display())) }
        })
    }
    fn recycle(path: &Path) -> windows::core::Result<()> {
        let text: Vec<u16> = path.as_os_str().encode_wide().map(|c| if c == u16::from(b'/') { u16::from(b'\\') } else { c }).chain([0]).collect();
        // SAFETY: COM is started on this thread, `text` ends in zero and outlives the call, and the rest are owned references.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOperationFlags(FOF_NO_UI | FOFX_ADDUNDORECORD | FOF_NOERRORUI | FOF_SILENT | FOFX_SHOWELEVATIONPROMPT | FOFX_RECYCLEONDELETE)?;
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(text.as_ptr()), None)?;
            let sink: IFileOperationProgressSink = OnlyRecycle.into();
            op.DeleteItem(&item, &sink)?;
            op.PerformOperations()?;
            // Without this, a refusal inside the operation looks like a success.
            if op.GetAnyOperationsAborted()?.as_bool() { return Err(E_ABORT.into()); }
        }
        Ok(())
    }
    /// Stops the operation when Windows would delete for good: disks without a Recycle Bin or items that are too big for it.
    #[implement(IFileOperationProgressSink)]
    pub(super) struct OnlyRecycle;
    type Item<'a> = Ref<'a, IShellItem>;
    type Done = windows::core::Result<()>;
    impl IFileOperationProgressSink_Impl for OnlyRecycle_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Item) -> Done { if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0 { Ok(()) } else { Err(E_ABORT.into()) } }
        fn StartOperations(&self) -> Done { Ok(()) }
        fn FinishOperations(&self, _: HRESULT) -> Done { Ok(()) }
        fn PreRenameItem(&self, _: u32, _: Item, _: &PCWSTR) -> Done { Ok(()) }
        fn PostRenameItem(&self, _: u32, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Done { Ok(()) }
        fn PreMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Done { Ok(()) }
        fn PostMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Done { Ok(()) }
        fn PreCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Done { Ok(()) }
        fn PostCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Done { Ok(()) }
        fn PostDeleteItem(&self, _: u32, _: Item, _: HRESULT, _: Item) -> Done { Ok(()) }
        fn PreNewItem(&self, _: u32, _: Item, _: &PCWSTR) -> Done { Ok(()) }
        fn PostNewItem(&self, _: u32, _: Item, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Item) -> Done { Ok(()) }
        fn UpdateProgress(&self, _: u32, _: u32) -> Done { Ok(()) }
        fn ResetTimer(&self) -> Done { Ok(()) }
        fn PauseTimer(&self) -> Done { Ok(()) }
        fn ResumeTimer(&self) -> Done { Ok(()) }
    }

    pub fn run_netsh_elevated(args: &str) -> bool {
        let mut dir = [0u16; 261];
        // SAFETY: the buffer is valid for writing and its length goes with it.
        let n = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
        let Some(dir) = dir.get(..n).filter(|d| !d.is_empty()) else { return false };
        let file: Vec<u16> = dir.iter().copied().chain("\\netsh.exe\0".encode_utf16()).collect();
        run_elevated(&file, args)
    }
    /// `file` must end in zero.
    fn run_elevated(file: &[u16], args: &str) -> bool {
        let _com = Com::start();
        let (verb, args) = (wide("runas".as_ref()), wide(args.as_ref()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()), lpFile: PCWSTR(file.as_ptr()), lpParameters: PCWSTR(args.as_ptr()), nShow: 0, ..Default::default()
        };
        // SAFETY: the size is set, and the three texts end in zero and outlive the call. No process handle is asked for.
        unsafe { ShellExecuteExW(&mut info) }.is_ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn nothing_is_deleted_for_good() {
            let sink: IFileOperationProgressSink = OnlyRecycle.into();
            // SAFETY: `sink` is our own object and no item is a valid value.
            unsafe {
                assert!(sink.PreDeleteItem(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, None).is_ok());
                assert_eq!(sink.PreDeleteItem(0, None).map_err(|e| e.code()), Err(E_ABORT));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn cpu_meter_is_the_share_of_the_whole_pc() {
        let mut m = CpuMeter::with_cores(4);
        assert_eq!(m.push_at(0, 0), 0.0);
        assert_eq!(m.push_at(2000, 1000), 50.0);
        assert_eq!(m.push_at(9000, 1000), 0.0, "the clock did not move");
        assert_eq!(m.push_at(99_000, 1100), 100.0);
        assert_eq!(m.push_at(0, 1200), 0.0, "never negative");
    }
    #[test]
    fn sample_of_this_process() {
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < 150 { std::hint::black_box(0); }
        let s = sample(std::process::id()).unwrap();
        assert!(s.cpu_ms >= 50 && s.cpu_ms < 600_000, "{s:?}");
        assert!(s.ram > 1 << 20 && s.ram < 4 << 30, "{s:?}");
        assert_eq!(sample(0x7fff_fff0), None);
        let m = memory();
        assert!(m.total > 1 << 30 && m.free > 0 && m.free < m.total, "{m:?}");
    }
    #[test]
    fn firewall_command_is_exact_and_closed_to_injection() {
        let java = Path::new(r"C:\Users\Año Nuevo\java\java-25\bin\java.exe");
        assert_eq!(firewall_args("Mi granja", 25565, java).unwrap(), "advfirewall firewall add rule name=\"Egg-N-Play: Mi granja (25565)\" dir=in action=allow protocol=TCP localport=25565 profile=private program=\"C:\\Users\\Año Nuevo\\java\\java-25\\bin\\java.exe\"");
        let a = firewall_args("x\" dir=out %PATH%^&|<>", 1, java).unwrap();
        assert!(a.contains("name=\"Egg-N-Play: x  dir=out  PATH       (1)\" dir=in"), "{a}");
        assert_eq!(a.matches('"').count(), 4);
        for name in ["a\0b", "a\nb", "a\rb"] { assert_eq!(firewall_args(name, 1, java), None); }
        for exe in ["", "C:\\a\" program=\"b", "C:\\a\0b"] { assert_eq!(firewall_args("x", 1, Path::new(exe)), None); }
    }
}
