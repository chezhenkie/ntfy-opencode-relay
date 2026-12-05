//! Fakes: no podman runs in CI, and every command is observable.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::auth::AuthError;
use crate::config::Permission;
use crate::runner::{CommandOutput, CommandRunner};
use crate::server::{BackendServer, NativeServer, ServerGuard};

static DIRS: AtomicUsize = AtomicUsize::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ntfy-auth-{tag}-{}-{}",
            std::process::id(),
            DIRS.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).expect("create the test directory");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Default)]
struct State {
    users: Vec<String>,
    admins: Vec<String>,
    rows: Vec<(String, Permission, String)>,
    tokens: Vec<(String, String)>,
    calls: Vec<RecordedCall>,
    fail: Vec<(String, i32)>,
    token_output: bool,
    counter: usize,
}

pub type RecordedCall = (String, Vec<String>, Vec<(String, String)>);

pub struct FakeRunner {
    state: Mutex<State>,
}

impl FakeRunner {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                token_output: true,
                ..State::default()
            }),
        }
    }

    pub fn with_user(name: &str) -> Self {
        let runner = Self::new();
        runner.state.lock().unwrap().users.push(name.to_string());
        runner
    }

    /// A user the listing shows with `role: admin`, which `apply` must refuse.
    pub fn with_admin(name: &str) -> Self {
        let runner = Self::with_user(name);
        runner.state.lock().unwrap().admins.push(name.to_string());
        runner
    }

    pub fn with_access(name: &str, permission: Permission, topic: &str) -> Self {
        let runner = Self::with_user(name);
        runner
            .state
            .lock()
            .unwrap()
            .rows
            .push((name.to_string(), permission, topic.to_string()));
        runner
    }

    pub fn with_token(name: &str, token: &str) -> Self {
        let runner = Self::with_access(name, Permission::Rw, "*");
        runner
            .state
            .lock()
            .unwrap()
            .tokens
            .push((name.to_string(), token.to_string()));
        runner
    }

    /// A `token add` that prints nothing useful, used to prove the parse guard.
    pub fn without_token_output(mut self) -> Self {
        self.state.get_mut().unwrap().token_output = false;
        self
    }

    pub fn fail_on(&self, key: &str, status: i32) {
        self.state
            .lock()
            .unwrap()
            .fail
            .push((key.to_string(), status));
    }

    pub fn calls(&self) -> Vec<RecordedCall> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn keys(&self) -> Vec<String> {
        self.calls()
            .iter()
            .map(|(program, args, _)| key(program, args))
            .collect()
    }

    pub fn clear_calls(&self) {
        self.state.lock().unwrap().calls.clear();
    }
}

fn key(program: &str, args: &[String]) -> String {
    let base = base_index(program, args);
    match (
        args.get(base).map(String::as_str),
        args.get(base + 1).map(String::as_str),
    ) {
        (Some("user"), Some("list")) => "user list",
        (Some("user"), Some("add")) => "user add",
        (Some("access"), Some(_)) if args.len() == base + 2 => "access list",
        (Some("access"), Some(_)) => "access add",
        (Some("token"), Some("list")) => "token list",
        (Some("token"), Some("add")) => "token add",
        _ => "other",
    }
    .to_string()
}

/// The index of the ntfy subcommand: after `podman exec [-e NAME ...] <container>`,
/// or zero when the runner starts the native binary directly.
fn base_index(program: &str, args: &[String]) -> usize {
    if program != "podman" {
        return 0;
    }
    let mut index = 1;
    while args.get(index).map(String::as_str) == Some("-e") {
        index += 2;
    }
    index + 2
}

impl CommandRunner for &FakeRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<CommandOutput, AuthError> {
        <FakeRunner as CommandRunner>::run(*self, program, args, env)
    }
}

fn arg(args: &[String], index: usize) -> &str {
    args.get(index).map(String::as_str).unwrap_or_default()
}

impl CommandRunner for FakeRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<CommandOutput, AuthError> {
        let key = key(program, args);
        let mut state = self.state.lock().unwrap();
        state
            .calls
            .push((program.to_string(), args.to_vec(), env.to_vec()));
        if let Some((_, status)) = state
            .fail
            .iter()
            .find(|(failed, _)| failed == &key)
            .cloned()
        {
            return Ok(CommandOutput {
                status,
                stdout: String::new(),
                stderr: format!("fake {key} failure"),
            });
        }
        let stdout = match key.as_str() {
            "user list" => {
                let mut text = String::new();
                for user in &state.users {
                    let role = if state.admins.contains(user) {
                        "admin"
                    } else {
                        "user"
                    };
                    text.push_str(&format!("user {user} (role: {role}, tier: none)\n"));
                    for (name, permission, topic) in &state.rows {
                        if name == user {
                            text.push_str(&format!(
                                "- {} access to topic {topic}\n",
                                permission.access_text()
                            ));
                        }
                    }
                }
                text.push_str("user * (role: anonymous, tier: none)\n");
                text
            }
            "user add" => {
                let user = arg(args, args.len() - 1);
                if !state.users.iter().any(|name| name == user) {
                    state.users.push(user.to_string());
                }
                String::new()
            }
            "access list" => {
                let user = arg(args, base_index(program, args) + 1);
                let mut text = format!("user {user}\n");
                for (name, permission, topic) in &state.rows {
                    if name == user {
                        text.push_str(&format!(
                            "- {} access to topic {topic}\n",
                            permission.access_text()
                        ));
                    }
                }
                text
            }
            "access add" => {
                let base = base_index(program, args);
                let user = arg(args, base + 1).to_string();
                let topic = arg(args, base + 2).to_string();
                let permission = match arg(args, base + 3) {
                    "rw" => Permission::Rw,
                    "read" => Permission::Read,
                    "write" => Permission::Write,
                    other => panic!("unexpected permission {other}"),
                };
                state.rows.push((user, permission, topic));
                String::new()
            }
            "token list" => {
                let user = arg(args, base_index(program, args) + 2);
                let mut text = format!("user {user}\n");
                for (name, token) in &state.tokens {
                    if name == user {
                        text.push_str(&format!("- {token} (fake), never expires\n"));
                    }
                }
                text
            }
            "token add" => {
                let user = arg(args, args.len() - 1).to_string();
                state.counter += 1;
                let token = format!("tk_{:026}", state.counter);
                state.tokens.push((user, token.clone()));
                if state.token_output {
                    format!("{token}\n")
                } else {
                    String::new()
                }
            }
            _ => String::new(),
        };
        Ok(CommandOutput {
            status: 0,
            stdout,
            stderr: String::new(),
        })
    }
}

/// A server bootstrap that creates the auth file without a process and counts
/// its calls and guard drops.
#[derive(Clone, Default)]
pub struct FakeServer {
    state: Arc<FakeServerState>,
}

#[derive(Default)]
struct FakeServerState {
    ensures: AtomicUsize,
    drops: AtomicUsize,
}

impl FakeServer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ensure_count(&self) -> usize {
        self.state.ensures.load(Ordering::SeqCst)
    }

    pub fn drops(&self) -> usize {
        self.state.drops.load(Ordering::SeqCst)
    }
}

impl BackendServer for FakeServer {
    fn ensure_auth_file(
        &self,
        server: &NativeServer,
    ) -> Result<Option<Box<dyn ServerGuard>>, AuthError> {
        self.state.ensures.fetch_add(1, Ordering::SeqCst);
        if let Some(parent) = server.auth_file.parent() {
            fs::create_dir_all(parent).expect("create the fake native data folder");
        }
        fs::write(&server.auth_file, "db").expect("create the fake auth database");
        Ok(Some(Box::new(FakeGuard {
            state: self.state.clone(),
        })))
    }
}

struct FakeGuard {
    state: Arc<FakeServerState>,
}

impl ServerGuard for FakeGuard {}

impl Drop for FakeGuard {
    fn drop(&mut self) {
        self.state.drops.fetch_add(1, Ordering::SeqCst);
    }
}
