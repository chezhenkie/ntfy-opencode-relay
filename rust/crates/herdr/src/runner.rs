//! Program execution seam. Production runs one child with capped, drained
//! output and a deadline; tests inject `FakeRunner` and spawn nothing.

use std::collections::VecDeque;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::error::{clip_error_text, HerdrError, MAX_OUTPUT_BYTES};

const POLL: Duration = Duration::from_millis(5);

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

/// Reads one piped stream to EOF on its own thread, keeping the first
/// `max_output_bytes` and draining the rest so the child never blocks on a
/// full pipe. Overflow only sets the flag; the poll loop kills the child.
fn spawn_reader<R>(
    reader: R,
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
                    let chunk = &buffer[..read];
                    if kept.len() < max_output_bytes {
                        let take = (max_output_bytes - kept.len()).min(read);
                        kept.extend_from_slice(&chunk[..take]);
                        if take < read {
                            overflow.store(true, Ordering::SeqCst);
                        }
                    } else {
                        overflow.store(true, Ordering::SeqCst);
                    }
                }
                Err(_) => break,
            }
        }
        kept
    })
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

        let overflow = Arc::new(AtomicBool::new(false));
        let stdout_handle = match child.stdout.take() {
            Some(stdout) => spawn_reader(stdout, self.max_output_bytes, overflow.clone()),
            None => thread::spawn(Vec::new),
        };
        let stderr_handle = match child.stderr.take() {
            Some(stderr) => spawn_reader(stderr, self.max_output_bytes, overflow.clone()),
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

        // One cleanup path: failure kills and reaps, then both readers join.
        // A child that exited on its own is already reaped by `try_wait`.
        if outcome.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout = stdout_handle.join().unwrap_or_default();
        let stderr = stderr_handle.join().unwrap_or_default();

        let status = outcome?;
        if overflow.load(Ordering::SeqCst) {
            return Err(HerdrError::OutputTooLarge);
        }
        Ok(ProgramOutput {
            success: status.success(),
            stdout,
            stderr,
        })
    }
}

pub struct FakeRunner {
    queue: Mutex<VecDeque<Result<ProgramOutput, HerdrError>>>,
    calls: Mutex<Vec<(String, Vec<String>)>>,
}

impl FakeRunner {
    pub fn new(responses: Vec<Result<ProgramOutput, HerdrError>>) -> Self {
        Self {
            queue: Mutex::new(responses.into_iter().collect()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn push(&self, response: Result<ProgramOutput, HerdrError>) {
        self.queue.lock().unwrap().push_back(response);
    }

    pub fn calls(&self) -> Vec<(String, Vec<String>)> {
        self.calls.lock().unwrap().clone()
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl Runner for FakeRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<ProgramOutput, HerdrError> {
        self.calls
            .lock()
            .unwrap()
            .push((program.to_string(), args.to_vec()));
        self.queue.lock().unwrap().pop_front().unwrap_or_else(|| {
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
                "fake runner: no programmed response".into()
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
}
