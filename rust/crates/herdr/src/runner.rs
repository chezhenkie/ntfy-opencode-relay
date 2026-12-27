//! Program execution seam. Production runs one child with capped, drained
//! output and a deadline; tests inject `FakeRunner` and spawn nothing.

use std::collections::VecDeque;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::error::{clip_error_text, HerdrError, MAX_OUTPUT_BYTES};

const POLL: Duration = Duration::from_millis(5);

/// How long the readers may take to reach EOF after the child has exited
/// or been killed before they are detached instead of joined forever. A
/// descendant that inherited the pipes can hold them open past the
/// child's death; the direct child closing its ends gives EOF at once,
/// so this grace is only burned in that case.
const JOIN_GRACE: Duration = Duration::from_secs(2);

pub trait Runner: Send + Sync {
    fn run(&self, program: &str, args: &[String]) -> Result<ProgramOutput, HerdrError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ProgramOutput {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            success: true,
            stdout: stdout.into().into_bytes(),
            stderr: Vec::new(),
        }
    }

    pub fn failed(stdout: impl Into<String>, stderr: impl Into<String>) -> Self {
        Self {
            success: false,
            stdout: stdout.into().into_bytes(),
            stderr: stderr.into().into_bytes(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandRunner {
    timeout: Duration,
    max_output_bytes: usize,
}

impl CommandRunner {
    pub fn new(timeout: Duration, max_output_bytes: usize) -> Self {
        Self {
            timeout,
            max_output_bytes,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(Duration::from_secs(10), MAX_OUTPUT_BYTES)
    }
}

impl Default for CommandRunner {
    fn default() -> Self {
        Self::with_defaults()
    }
}

/// Reserves `want` bytes of the combined retained-output budget and
/// returns how many bytes were granted (fewer than `want` at the cap).
fn reserve_budget(retained: &AtomicUsize, cap: usize, want: usize) -> usize {
    loop {
        let current = retained.load(Ordering::SeqCst);
        if current >= cap {
            return 0;
        }
        let take = want.min(cap - current);
        if retained
            .compare_exchange(current, current + take, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return take;
        }
    }
}

/// Reads one piped stream to EOF on its own thread, retaining bytes
/// against the shared combined budget and draining the rest so the
/// child never blocks on a full pipe. Overflow only sets the flag; the
/// poll loop kills the child.
fn spawn_reader<R>(
    reader: R,
    retained: Arc<AtomicUsize>,
    max_output_bytes: usize,
    overflow: Arc<AtomicBool>,
) -> JoinHandle<Vec<u8>>
where
    R: Read + Send + 'static,
{
    thread::spawn(move || {
        let mut reader = reader;
        let mut kept = Vec::with_capacity(max_output_bytes.min(8192));
        let mut buffer = [0_u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let take = reserve_budget(&retained, max_output_bytes, read);
                    if take > 0 {
                        kept.extend_from_slice(&buffer[..take]);
                    }
                    if take < read {
                        overflow.store(true, Ordering::SeqCst);
                    }
                }
                Err(_) => break,
            }
        }
        kept
    })
}

/// Joins a reader thread, waiting at most `grace` for it to finish.
/// Returns `None` when the grace expires; dropping the handle then
/// detaches the thread, which ends when its pipe finally reaches EOF.
fn join_reader(handle: JoinHandle<Vec<u8>>, grace: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + grace;
    loop {
        if handle.is_finished() {
            return handle.join().ok();
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(POLL);
    }
}

impl Runner for CommandRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<ProgramOutput, HerdrError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .spawn()
            .map_err(|error| HerdrError::SpawnFailed(clip_error_text(&error.to_string())))?;

        let retained = Arc::new(AtomicUsize::new(0));
        let overflow = Arc::new(AtomicBool::new(false));
        let stdout_handle = match child.stdout.take() {
            Some(stdout) => spawn_reader(
                stdout,
                retained.clone(),
                self.max_output_bytes,
                overflow.clone(),
            ),
            None => thread::spawn(Vec::new),
        };
        let stderr_handle = match child.stderr.take() {
            Some(stderr) => spawn_reader(
                stderr,
                retained.clone(),
                self.max_output_bytes,
                overflow.clone(),
            ),
            None => thread::spawn(Vec::new),
        };

        let deadline = Instant::now() + self.timeout;
        let outcome: Result<ExitStatus, HerdrError> = loop {
            if overflow.load(Ordering::SeqCst) {
                break Err(HerdrError::OutputTooLarge);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        break Err(HerdrError::Timeout);
                    }
                    thread::sleep(POLL);
                }
                Err(error) => {
                    break Err(HerdrError::ExecutionFailed(clip_error_text(
                        &error.to_string(),
                    )));
                }
            }
        };

        // One cleanup path: failure kills and reaps, then both readers
        // join within the grace period. A child that exited on its own
        // is already reaped by `try_wait`.
        if outcome.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout_joined = join_reader(stdout_handle, JOIN_GRACE);
        let stderr_joined = join_reader(stderr_handle, JOIN_GRACE);
        let detached = stdout_joined.is_none() || stderr_joined.is_none();
        let stdout = stdout_joined.unwrap_or_default();
        let stderr = stderr_joined.unwrap_or_default();

        let status = outcome?;
        if overflow.load(Ordering::SeqCst) {
            return Err(HerdrError::OutputTooLarge);
        }
        if detached {
            return Err(HerdrError::ExecutionFailed(clip_error_text(
                "executor output did not complete",
            )));
        }
        Ok(ProgramOutput {
            success: status.success(),
            stdout,
            stderr,
        })
    }
}

struct FakeState {
    queue: VecDeque<Result<ProgramOutput, HerdrError>>,
    calls: Vec<(String, Vec<String>)>,
}

pub struct FakeRunner {
    state: Mutex<FakeState>,
}

impl FakeRunner {
    pub fn new(responses: Vec<Result<ProgramOutput, HerdrError>>) -> Self {
        Self {
            state: Mutex::new(FakeState {
                queue: responses.into_iter().collect(),
                calls: Vec::new(),
            }),
        }
    }

    pub fn push(&self, response: Result<ProgramOutput, HerdrError>) {
        self.state.lock().unwrap().queue.push_back(response);
    }

    pub fn calls(&self) -> Vec<(String, Vec<String>)> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn call_count(&self) -> usize {
        self.state.lock().unwrap().calls.len()
    }
}

impl Runner for FakeRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<ProgramOutput, HerdrError> {
        // Record and pop under one lock so concurrent calls cannot
        // misattribute queued responses to the wrong caller.
        let mut state = self.state.lock().unwrap();
        state.calls.push((program.to_string(), args.to_vec()));
        state.queue.pop_front().unwrap_or_else(|| {
            Err(HerdrError::ExecutionFailed(
                "fake runner: no programmed response".into(),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_returns_queued_responses_in_order_and_records_calls() {
        let fake = FakeRunner::new(vec![Ok(ProgramOutput::ok("first"))]);
        fake.push(Ok(ProgramOutput::failed("second out", "second err")));

        assert_eq!(
            fake.run("prog-a", &["one".to_string()]),
            Ok(ProgramOutput::ok("first"))
        );
        assert_eq!(
            fake.run("prog-b", &["two".to_string(), "three".to_string()]),
            Ok(ProgramOutput::failed("second out", "second err"))
        );
        assert_eq!(
            fake.calls(),
            vec![
                ("prog-a".to_string(), vec!["one".to_string()]),
                (
                    "prog-b".to_string(),
                    vec!["two".to_string(), "three".to_string()],
                ),
            ]
        );
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn fake_propagates_a_queued_error() {
        let fake = FakeRunner::new(vec![Err(HerdrError::Timeout)]);
        assert_eq!(fake.run("prog", &[]), Err(HerdrError::Timeout));
        assert_eq!(fake.call_count(), 1);
    }

    #[test]
    fn fake_with_empty_queue_errors_after_recording_the_call() {
        let fake = FakeRunner::new(vec![]);
        assert_eq!(
            fake.run("prog", &["arg".to_string()]),
            Err(HerdrError::ExecutionFailed(
                "fake runner: no programmed response".into(),
            ))
        );
        assert_eq!(
            fake.calls(),
            vec![("prog".to_string(), vec!["arg".to_string()])]
        );
    }

    #[test]
    fn command_runner_spawn_failure_for_a_nonexistent_program() {
        let runner = CommandRunner::with_defaults();
        let result = runner.run("ntfy-relay-no-such-program-phase1-test", &[]);
        assert!(
            matches!(result, Err(HerdrError::SpawnFailed(_))),
            "{result:?}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn command_runner_runs_a_child_to_success() {
        let runner = CommandRunner::with_defaults();
        let output = runner
            .run("sh", &["-c".to_string(), "printf hello".to_string()])
            .unwrap();
        assert!(output.success);
        assert_eq!(output.stdout, b"hello");
    }

    #[test]
    #[cfg(unix)]
    fn command_runner_times_out_and_kills_the_child() {
        let runner = CommandRunner::new(Duration::from_millis(200), MAX_OUTPUT_BYTES);
        let started = Instant::now();
        let result = runner.run("sh", &["-c".to_string(), "sleep 30".to_string()]);
        assert!(matches!(result, Err(HerdrError::Timeout)), "{result:?}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timeout return took {:?}",
            started.elapsed()
        );
    }

    #[test]
    #[cfg(unix)]
    fn command_runner_caps_combined_output_across_streams() {
        // 800 bytes on each stream exceeds the 1024-byte combined cap
        // even though neither stream reaches it alone.
        let runner = CommandRunner::new(Duration::from_secs(10), 1024);
        let result = runner.run(
            "sh",
            &[
                "-c".to_string(),
                "head -c 800 /dev/zero; head -c 800 /dev/zero >&2".to_string(),
            ],
        );
        assert!(
            matches!(result, Err(HerdrError::OutputTooLarge)),
            "{result:?}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn command_runner_returns_when_a_descendant_holds_the_pipe() {
        // The background subshell inherits stdout and outlives the
        // exiting child; the bounded join must detach instead of
        // hanging past the grace period.
        let runner = CommandRunner::with_defaults();
        let started = Instant::now();
        let result = runner.run(
            "sh",
            &[
                "-c".to_string(),
                "(sleep 10; printf late) & printf now; exit 0".to_string(),
            ],
        );
        assert!(
            matches!(result, Err(HerdrError::ExecutionFailed(_))),
            "{result:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "bounded return took {:?}",
            started.elapsed()
        );
    }
}
