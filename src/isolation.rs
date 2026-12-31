//! Process budgets shared by the decoder and the disposable scripting runtime.
use std::{
    io,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command, Stdio},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, ProcessStatus::*, Threading::*},
};
pub const MIB: usize = 1024 * 1024;

// Hard resident-set ceilings; no periodic trimming. Commit and GPU allocations
// are different metrics. Do not request any pinned/minimum working set.
pub(crate) fn cap(process: HANDLE, mib: usize) -> io::Result<()> {
    use windows_sys::Win32::System::Memory::*;
    unsafe {
        let (mut low, mut high, mut flags) = (0, 0, 0);
        let max = mib * MIB;
        if SetProcessWorkingSetSizeEx(
            process,
            256 * 1024,
            max,
            QUOTA_LIMITS_HARDWS_MAX_ENABLE | QUOTA_LIMITS_HARDWS_MIN_DISABLE,
        ) == 0
            || GetProcessWorkingSetSizeEx(process, &mut low, &mut high, &mut flags) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if flags & QUOTA_LIMITS_HARDWS_MAX_ENABLE == 0 || high > max {
            return Err(io::Error::other("Не удалось проверить лимит RAM"));
        }
    }
    Ok(())
}
pub fn cap_browser() -> io::Result<()> {
    cap(unsafe { GetCurrentProcess() }, 40)
}

pub struct Job(OwnedHandle);
impl Job {
    pub fn spawn(mode: &str, resident_mib: usize, commit_mib: usize) -> io::Result<(Job, Child)> {
        let job = Job::new(commit_mib)?;
        let mut child = Command::new(std::env::current_exe()?)
            .arg(mode)
            .env_clear()
            .env(
                "SystemRoot",
                std::env::var_os("SystemRoot").unwrap_or_default(),
            )
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        // Worker waits on its private pipe. Never pass a URL on the command line or start
        // the worker without a job, even if the host disallows nested job objects.
        if unsafe { AssignProcessToJobObject(job.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let e = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        // Fail closed if the host does not permit limiting the worker.
        cap(child.as_raw_handle(), resident_mib)?;
        Ok((job, child))
    }

    fn new(commit_mib: usize) -> io::Result<Self> {
        unsafe {
            let h = CreateJobObjectW(null(), null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(OwnedHandle::from_raw_handle(h));
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.BasicLimitInformation.ActiveProcessLimit = 1;
            info.ProcessMemoryLimit = commit_mib * MIB;
            if SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&info) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }
}
pub fn working_set(proc: HANDLE) -> io::Result<usize> {
    let mut metrics = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of_val(&metrics) as u32;
    metrics.cb = size;
    if unsafe { K32GetProcessMemoryInfo(proc, &mut metrics, size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(metrics.WorkingSetSize)
}

/// Called only by the script worker, before any input is read. No JIT, Win32k
/// drawing/input calls, or medium-integrity writes. Not a full AppContainer.
pub fn restrict_scripts() -> bool {
    use std::ptr::null_mut;
    use windows_sys::Win32::Security::*;
    unsafe {
        let enabled = 1u32;
        for policy in [ProcessDynamicCodePolicy, ProcessSystemCallDisablePolicy] {
            if SetProcessMitigationPolicy(policy, (&enabled as *const u32).cast(), 4) == 0 {
                return false;
            }
        }
        let mut storage = [0u32; 17];
        let sid = storage.as_mut_ptr().cast();
        let mut len = size_of_val(&storage) as u32;
        let mut token = null_mut();
        if CreateWellKnownSid(WinLowLabelSid, null_mut(), sid, &mut len) == 0
            || OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_DEFAULT | TOKEN_QUERY,
                &mut token,
            ) == 0
        {
            return false;
        }
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: 0x20, /* SE_GROUP_INTEGRITY */
            },
        };
        let ok = SetTokenInformation(
            token,
            TokenIntegrityLevel,
            (&label as *const TOKEN_MANDATORY_LABEL).cast(),
            size_of_val(&label) as u32 + len,
        );
        CloseHandle(token);
        ok != 0
    }
}
