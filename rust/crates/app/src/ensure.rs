//! `ensure`: the one-shot watchdog step.
//!
//! Exits 0 when the relay is already running, is disabled by config, or the
//! root is managed by the bridge (the marker). Otherwise it starts the daemon
//! detached from this process, redirects its output to the install-root logs,
//! and waits for the lock. The scheduled task names this subcommand, so the
//! start wrapper is not in its path. On Windows the daemon is created with an
//! explicit handle list, so no pipe or file held by the caller reaches it.

#[cfg(windows)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::Child;
#[cfg(any(unix, test))]
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use ntfy_relay_core::config::{install_root, load_config};

use crate::control_endpoint;
use crate::lock::{live_lock, lock_owner, lock_path_for, PHASE_READY};
use crate::logger::format_timestamp;
use crate::util::now_ms;

/// A cold start takes well under a second. A minute leaves room for a slow
/// antivirus scan or a busy config while keeping the watchdog call short.
/// A managed root carries this marker; the bridge owns start and stop, so
/// `ensure` reports `managed` and touches nothing. The deploy installer writes
/// it for `install --no-autostart` and deletes it for a plain install.
pub const MANAGED_MARKER: &str = "ntfy-relay-managed.json";

const START_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(250);
const LOG_LIMIT: u64 = 1024 * 1024;

pub fn ensure(config_path: &Path) -> Result<(), String> {
    let root = install_root();
    ensure_at(config_path, root.as_deref())
}

fn ensure_at(config_path: &Path, root: Option<&Path>) -> Result<(), String> {
    if is_managed(root) {
        println!("managed");
        return Ok(());
    }
    let config = load_config(config_path).map_err(|error| error.to_string())?;
    let lock_file = lock_path_for(&config.state_file);

    if !config.enabled {
        let live = live_lock(&lock_file)
            .map_err(|error| format!("lock {}: {error}", lock_file.display()))?;
        if let (Some(body), Some(root)) = (live, root) {
            if let Err(error) = control_endpoint::request_stop(root) {
                append_line(
                    &root.join("logs").join("relay-ensure.log"),
                    &format!("FAIL stop pid={} {error}", body.pid),
                );
                println!("disabled, stop failed: {error}");
                return Ok(());
            }
        }
        println!("disabled");
        return Ok(());
    }

    if let Some(body) =
        live_lock(&lock_file).map_err(|error| format!("lock {}: {error}", lock_file.display()))?
    {
        println!("{}", live_line(&body));
        return Ok(());
    }

    let root = root.ok_or_else(|| "cannot determine the install root".to_string())?;
    let logs = root.join("logs");
    fs::create_dir_all(&logs).map_err(|error| format!("logs {}: {error}", logs.display()))?;
    let ensure_log = logs.join("relay-ensure.log");
    append_line(&ensure_log, "relay down, starting");

    let mut child = spawn(root, &logs).map_err(|error| {
        append_line(&ensure_log, &format!("FAIL relay-start {error}"));
        error
    })?;

    match wait_for_start(&lock_file, &mut child, START_TIMEOUT) {
        Ok(pid) => {
            println!("started pid={pid}");
            Ok(())
        }
        Err(detail) => {
            let error = format!(
                "relay not running: {detail}, see {}",
                logs.join("relay-stderr.log").display()
            );
            append_line(&ensure_log, &format!("FAIL relay-start {error}"));
            Err(error)
        }
    }
}

/// The one flush point for a start or a failure. The watcher stays silent while
/// the relay is alive, so a healthy five-minute tick writes nothing.
fn append_line(file: &Path, text: &str) {
    let _ = write_line(file, text);
}

fn live_line(body: &crate::lock::LockBody) -> String {
    if body.phase == PHASE_READY {
        format!("running pid={}", body.pid)
    } else {
        format!("starting pid={}", body.pid)
    }
}

/// The marker is install state: its presence means the bridge starts and stops
/// the relay, so the watchdog does nothing.
fn is_managed(root: Option<&Path>) -> bool {
    root.is_some_and(|root| root.join(MANAGED_MARKER).exists())
}

fn write_line(file: &Path, text: &str) -> io::Result<()> {
    write_line_limited(file, text, LOG_LIMIT)
}

fn write_line_limited(file: &Path, text: &str, limit: u64) -> io::Result<()> {
    if matches!(fs::metadata(file), Ok(meta) if meta.len() >= limit) {
        let rotated = file.with_extension("log.1");
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(file, &rotated);
    }
    let mut handle = OpenOptions::new().create(true).append(true).open(file)?;
    writeln!(handle, "{} {text}", format_timestamp(now_ms()))
}

#[cfg(unix)]
type Spawned = Child;
#[cfg(windows)]
type Spawned = Started;

fn spawn(root: &Path, logs: &Path) -> Result<Spawned, String> {
    let exe = std::env::current_exe().map_err(|error| format!("current exe: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let stdout = open_log(&logs.join("relay-stdout.log"))?;
        let stderr = open_log(&logs.join("relay-stderr.log"))?;
        let mut command = Command::new(&exe);
        command
            .arg("run")
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        // A new process group keeps the daemon off the terminal's SIGHUP path.
        command.process_group(0);
        command
            .spawn()
            .map_err(|error| format!("spawn {}: {error}", exe.display()))
    }
    #[cfg(windows)]
    {
        let stdin = File::open("NUL").map_err(|error| format!("stdin NUL: {error}"))?;
        let stdout = open_log(&logs.join("relay-stdout.log"))?;
        let stderr = open_log(&logs.join("relay-stderr.log"))?;
        spawn_process(&exe, &["run"], root, stdin, stdout, stderr)
    }
}

/// The daemon of a Windows start. The raw process handle replaces
/// `std::process::Child` because the explicit handle list is the point.
#[cfg(windows)]
struct Started {
    process: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Started {
    /// `Some(status)` once the process has exited.
    fn exit_state(&mut self) -> io::Result<Option<String>> {
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        match unsafe { WaitForSingleObject(self.process, 0) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                if unsafe { GetExitCodeProcess(self.process, &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(format!("exit code: {code}")))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

#[cfg(windows)]
impl Drop for Started {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.process) };
    }
}

/// The part of a child that the start wait needs. Windows uses `Started`, and
/// the tests use `std::process::Child`.
trait Waitable {
    fn finished(&mut self) -> io::Result<Option<String>>;
}

impl Waitable for Child {
    fn finished(&mut self) -> io::Result<Option<String>> {
        Ok(self.try_wait()?.map(|status| status.to_string()))
    }
}

#[cfg(windows)]
impl Waitable for Started {
    fn finished(&mut self) -> io::Result<Option<String>> {
        self.exit_state()
    }
}

#[cfg(windows)]
struct OwnedHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// A duplicate the child can inherit. The parent's copy stays non-inheritable,
/// so only the listed handles cross the process boundary.
#[cfg(windows)]
fn duplicate_inheritable(
    handle: windows_sys::Win32::Foundation::HANDLE,
) -> Result<OwnedHandle, String> {
    use windows_sys::Win32::Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut duplicate: HANDLE = std::ptr::null_mut();
    let created = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            handle,
            GetCurrentProcess(),
            &mut duplicate,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if created == 0 {
        return Err(format!("duplicate handle: {}", io::Error::last_os_error()));
    }
    Ok(OwnedHandle(duplicate))
}

/// `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`: the child inherits exactly these
/// handles, not every inheritable handle the caller happens to hold. The list
/// stores a pointer to the handle array, so this struct owns that array until
/// after `CreateProcessW` returns.
#[cfg(windows)]
struct AttributeList {
    _buffer: Vec<usize>,
    _handles: Vec<windows_sys::Win32::Foundation::HANDLE>,
    list: windows_sys::Win32::System::Threading::LPPROC_THREAD_ATTRIBUTE_LIST,
}

#[cfg(windows)]
impl AttributeList {
    fn new(handles: &[windows_sys::Win32::Foundation::HANDLE]) -> Result<Self, String> {
        use std::ffi::c_void;
        use std::mem::size_of;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::System::Threading::{
            InitializeProcThreadAttributeList, UpdateProcThreadAttribute,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        };

        let mut size = 0usize;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
        if size == 0 {
            return Err(format!(
                "attribute list size: {}",
                io::Error::last_os_error()
            ));
        }
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = buffer.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
            return Err(format!("attribute list: {}", io::Error::last_os_error()));
        }
        let attributes = Self {
            _buffer: buffer,
            _handles: handles.to_vec(),
            list,
        };
        if unsafe {
            UpdateProcThreadAttribute(
                attributes.list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                attributes._handles.as_ptr().cast::<c_void>(),
                std::mem::size_of_val(attributes._handles.as_slice()),
                null_mut(),
                null(),
            )
        } == 0
        {
            return Err(format!(
                "attribute list handles: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(attributes)
    }
}

#[cfg(windows)]
impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::System::Threading::DeleteProcThreadAttributeList(self.list) };
    }
}

#[cfg(windows)]
fn spawn_process(
    exe: &Path,
    args: &[&str],
    root: &Path,
    stdin: File,
    stdout: File,
    stderr: File,
) -> Result<Started, String> {
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, CREATE_NO_WINDOW, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
        STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    let stdin = duplicate_inheritable(stdin.as_raw_handle() as _)?;
    let stdout = duplicate_inheritable(stdout.as_raw_handle() as _)?;
    let stderr = duplicate_inheritable(stderr.as_raw_handle() as _)?;
    let attributes = AttributeList::new(&[stdin.0, stdout.0, stderr.0])?;

    let exe_path: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut command_line: Vec<u16> = Vec::with_capacity(exe_path.len() + 32);
    command_line.push(u16::from(b'"'));
    command_line.extend(exe.as_os_str().encode_wide());
    command_line.push(u16::from(b'"'));
    for arg in args {
        command_line.push(u16::from(b' '));
        command_line.extend(arg.encode_utf16());
    }
    command_line.push(0);
    let root_path: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();

    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = stdin.0;
    startup.StartupInfo.hStdOutput = stdout.0;
    startup.StartupInfo.hStdError = stderr.0;
    startup.lpAttributeList = attributes.list;

    let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
    let created = unsafe {
        CreateProcessW(
            exe_path.as_ptr(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            std::ptr::null(),
            root_path.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        )
    };
    if created == 0 {
        return Err(format!(
            "spawn {}: {}",
            exe.display(),
            io::Error::last_os_error()
        ));
    }
    unsafe { CloseHandle(info.hThread) };
    Ok(Started {
        process: info.hProcess,
    })
}

fn open_log(path: &Path) -> Result<std::fs::File, String> {
    if matches!(fs::metadata(path), Ok(meta) if meta.len() >= LOG_LIMIT) {
        let rotated = path.with_extension("log.1");
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(path, &rotated);
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|error| format!("log {}: {error}", path.display()))
}

/// Polls the lock until it names a live relay image. A child that exits first is
/// reported at once, unless another start won the race and holds the lock. A
/// file caught mid-write reads as corrupt, so a read error is retried until the
/// deadline.
fn wait_for_start(lock: &Path, child: &mut dyn Waitable, timeout: Duration) -> Result<u32, String> {
    let deadline = Instant::now() + timeout;
    let mut last_error: Option<io::Error>;
    loop {
        match lock_owner(lock) {
            Ok(Some(pid)) => return Ok(pid),
            Ok(None) => last_error = None,
            Err(error) => last_error = Some(error),
        }
        match child.finished() {
            Ok(Some(status)) => {
                return match lock_owner(lock) {
                    Ok(Some(pid)) => Ok(pid),
                    _ => Err(format!("relay exited with {status}")),
                }
            }
            Ok(None) => {}
            Err(error) => return Err(format!("relay process: {error}")),
        }
        if Instant::now() >= deadline {
            return Err(match last_error {
                Some(error) => format!(
                    "no live lock after {} s, lock unreadable: {error}",
                    timeout.as_secs()
                ),
                None => format!("no live lock after {} s", timeout.as_secs()),
            });
        }
        thread::sleep(POLL.min(timeout));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ntfy_relay_core::test_support::Scratch;

    fn temp_dir(name: &str) -> Scratch {
        Scratch::new(&format!("app-ensure-{name}"))
    }

    #[test]
    fn only_a_ready_lock_reports_running() {
        let ready = crate::lock::LockBody {
            pid: 42,
            started: "x".to_string(),
            phase: PHASE_READY.to_string(),
            exe: String::new(),
        };
        assert_eq!(live_line(&ready), "running pid=42");
        let starting = crate::lock::LockBody {
            phase: crate::lock::PHASE_STARTING.to_string(),
            ..ready
        };
        assert_eq!(live_line(&starting), "starting pid=42");
    }

    #[test]
    fn a_managed_root_reports_managed_and_starts_nothing() {
        let dir = temp_dir("managed");
        fs::write(
            dir.join(MANAGED_MARKER),
            "{\"version\":1,\"mode\":\"managed\",\"by\":\"bridge\"}",
        )
        .unwrap();
        // The marker answers before the config is read, so a managed root with
        // no config still succeeds and creates no log or child.
        assert!(ensure_at(&dir.join("ntfy-relay.json"), Some(&dir)).is_ok());
        assert!(!dir.join("logs").exists());
        assert!(is_managed(Some(&dir)));
        assert!(!is_managed(None));
    }

    #[test]
    fn without_the_marker_a_missing_config_is_still_an_error() {
        let dir = temp_dir("unmanaged");
        let error = ensure_at(&dir.join("missing.json"), Some(&dir)).unwrap_err();
        assert!(error.contains("cannot read"), "{error}");
        assert!(!dir.join("logs").exists());
    }

    #[test]
    fn a_full_child_log_rotates_and_starts_empty() {
        let dir = temp_dir("log-rotate");
        let path = dir.join("relay-stdout.log");
        fs::write(&path, vec![b'x'; (LOG_LIMIT + 1) as usize]).unwrap();
        drop(open_log(&path).unwrap());
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert_eq!(
            fs::metadata(dir.join("relay-stdout.log.1")).unwrap().len(),
            LOG_LIMIT + 1
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_child_log_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("log-mode");
        let path = dir.join("relay-stderr.log");
        drop(open_log(&path).unwrap());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn a_live_lock_ends_the_wait_at_once() {
        let dir = temp_dir("live");
        let path = dir.join("relay.lock");
        let pid = std::process::id();
        fs::write(&path, format!(r#"{{"pid":{pid},"started":"x"}}"#)).unwrap();
        let mut child = sleeper();
        let started = Instant::now();
        assert_eq!(
            wait_for_start(&path, &mut child, Duration::from_secs(5)),
            Ok(pid)
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        stop(&mut child);
    }

    #[test]
    fn an_exited_child_is_reported_without_the_deadline() {
        let dir = temp_dir("exited");
        let path = dir.join("relay.lock");
        let (program, args) = exit_command();
        let mut child = Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        let error = wait_for_start(&path, &mut child, Duration::from_secs(30)).unwrap_err();
        assert!(error.contains("relay exited"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(2));
        let _ = child.wait();
    }

    #[test]
    fn a_missing_lock_times_out() {
        let dir = temp_dir("missing");
        let path = dir.join("relay.lock");
        let mut child = sleeper();
        let error = wait_for_start(&path, &mut child, POLL).unwrap_err();
        assert!(error.contains("no live lock"), "{error}");
        stop(&mut child);
    }

    #[test]
    fn a_corrupt_lock_reports_the_read_error() {
        let dir = temp_dir("corrupt");
        let path = dir.join("relay.lock");
        fs::write(&path, "not json").unwrap();
        let mut child = sleeper();
        let error = wait_for_start(&path, &mut child, POLL).unwrap_err();
        assert!(error.contains("lock unreadable"), "{error}");
        stop(&mut child);
    }

    #[test]
    fn a_log_rotates_at_the_limit() {
        let dir = temp_dir("rotate");
        let path = dir.join("relay-ensure.log");
        fs::write(&path, "0123456789\n").unwrap();
        write_line_limited(&path, "new", 4).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap().matches("new").count(), 1);
        let old = fs::read_to_string(path.with_extension("log.1")).unwrap();
        assert_eq!(old, "0123456789\n");
    }

    /// A daemon spawn must not keep a caller's pipe open. The probe runs in its
    /// own test process, so no parallel test can inherit the pipe between the
    /// inherit flag and the spawn.
    #[cfg(windows)]
    #[test]
    fn the_daemon_spawn_does_not_inherit_an_extra_pipe() {
        let exe = std::env::current_exe().unwrap();
        let status = Command::new(exe)
            .args(["--exact", "ensure::tests::handle_leak_probe"])
            .env("NTFY_HANDLE_LEAK_PROBE", "1")
            .status()
            .unwrap();
        assert!(status.success(), "probe failed: {status}");
    }

    #[cfg(windows)]
    #[test]
    fn handle_leak_probe() {
        use windows_sys::Win32::Foundation::{
            CloseHandle, SetHandleInformation, ERROR_BROKEN_PIPE, HANDLE, HANDLE_FLAG_INHERIT,
        };
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};

        if std::env::var_os("NTFY_HANDLE_LEAK_PROBE").is_none() {
            return;
        }
        let dir = temp_dir("handle-list");
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 0,
        };
        let mut read: HANDLE = std::ptr::null_mut();
        let mut write: HANDLE = std::ptr::null_mut();
        assert_ne!(
            unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) },
            0
        );
        // The caller's captured output is an inheritable handle in the parent.
        assert_ne!(
            unsafe { SetHandleInformation(write, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) },
            0
        );

        let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
        let mut child = spawn_process(
            Path::new(&comspec),
            &["/c", "ping", "-n", "3", "127.0.0.1"],
            &dir,
            File::open("NUL").unwrap(),
            open_log(&dir.join("stdout.log")).unwrap(),
            open_log(&dir.join("stderr.log")).unwrap(),
        )
        .unwrap();
        // With the parent copy closed, only an inherited one can hold the pipe.
        unsafe { CloseHandle(write) };
        thread::sleep(Duration::from_millis(300));
        let mut available = 0u32;
        let open = unsafe {
            PeekNamedPipe(
                read,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        let error = io::Error::last_os_error();
        assert_eq!(open, 0, "the child inherited the pipe write end");
        assert_eq!(
            error.raw_os_error(),
            Some(ERROR_BROKEN_PIPE as i32),
            "unexpected pipe error: {error}"
        );
        assert!(child.finished().unwrap().is_none());
        unsafe { CloseHandle(read) };
    }

    fn stop(child: &mut Child) {
        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(windows)]
    fn sleeper() -> Child {
        Command::new("cmd.exe")
            .args(["/c", "ping", "-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[cfg(target_os = "linux")]
    fn sleeper() -> Child {
        Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[cfg(windows)]
    fn exit_command() -> (&'static str, &'static [&'static str]) {
        ("cmd.exe", &["/c", "exit", "7"])
    }

    #[cfg(target_os = "linux")]
    fn exit_command() -> (&'static str, &'static [&'static str]) {
        ("sh", &["-c", "exit 7"])
    }
}
