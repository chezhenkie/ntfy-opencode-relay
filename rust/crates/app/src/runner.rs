//! Composition root: config, lock, logger, adapter, discovery, and the main
//! loop that drains the inbound queue.
//!
//! Mirrors `main` and `Relay.run` in `ntfy-inbox-relay.mjs`, with the SSE
//! reader in `sse.rs` and the per-message work in `relay.rs`. There is one
//! process and one state writer.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ntfy_relay_control::server::Response;
use ntfy_relay_control::types::{
    AskData, BridgeAckData, BridgeIdData, ErrorCode, FormData, PromptData, PromptRequest,
    ReplyData, SessionData, SessionsData, StatsData, StatusData, TargetData, WakeAckData,
    WakesData,
};
use ntfy_relay_core::adapter::{
    AdapterError, Delivery, FormApi, NewSession, PermissionApi, PromptFile, SessionApi, TargetSink,
};
use ntfy_relay_core::asks::{prune_corrupt_backups as prune_ask_backups, AskStore, ASK_FILE};
use ntfy_relay_core::clock::Clock;
use ntfy_relay_core::config::{default_config_path, home_dir, install_root, load_config, Config};
use ntfy_relay_core::forms::{prune_corrupt_backups as prune_form_backups, FormStore, FORM_FILE};
use ntfy_relay_core::state::{
    prune_corrupt_backups, quarantine_state, read_state_report, State, StateError,
    CORRUPT_BACKUP_TTL_SECS,
};
use ntfy_relay_core::topic::{ProjectRoots, TopicOwners};
use ntfy_relay_inbound::control::engine::{Control, Status};
use ntfy_relay_inbound::control::load::{default_control_path, load_control};
use ntfy_relay_inbound::form_reply::{apply_form_reply_to, FormError};
use ntfy_relay_inbound::permission::{reply_to_permission_ids, PermissionError, PermissionOutcome};
use ntfy_relay_inbound::prompting::{
    deliver_prompt, deliver_prompt_to, prompt_session, DeliverError, DeliveryRequest,
};
use ntfy_relay_inbound::prune::{prune_inboxes, INBOX_PRUNE_INTERVAL_MS, INBOX_RETENTION_MS};
use ntfy_relay_inbound::queue::MessageQueue;
use ntfy_relay_inbound::routing::{Hints, Source, Windows, ROUTE_SESSION_LIMIT};
use ntfy_relay_ntfy::http::{ReqwestTransport, Transport};
use ntfy_relay_ntfy::publish::{NtfyServer, Publisher};
use ntfy_relay_ntfy::stream::StreamTransport;
use ntfy_relay_opencode::adapter::OpenCodeAdapter;
use ntfy_relay_opencode::api::{Api, ModelRef};
use ntfy_relay_opencode::event_stream::EventSource;
use ntfy_relay_outbound::runner::{run as run_outbound, FeedState, OutboundOptions};
use ntfy_relay_outbound::seen::SEEN_FILE;
use tokio::sync::{watch, Mutex, Notify};

use crate::api_client::{ApiFactory, RediscoveringApi};
use crate::config_write;
use crate::control_endpoint::{self, ControlCall, RootChange};
use crate::discovery::{build_project_map, ProjectMap};
use crate::lock::{acquire_lock, lock_path_for, Acquired};
use crate::logger::{format_timestamp, Logger, MAX_LOG_BYTES};
use crate::relay::Relay;
use crate::sse::SseTask;
use crate::status_checks;
use crate::store::StateStore;
use crate::supervisor::{self, RestartPolicy, TASK_STOP_GRACE};
use crate::util::{clip, now_ms};

struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        self.origin.elapsed().as_millis() as i64
    }
}

/// `NTFY_RELAY_CONFIG`, else `<install root>/ntfy-relay.json`, where the root
/// is `NTFY_RELAY_HOME` or the directory that holds the running binary.
pub fn config_path() -> PathBuf {
    if let Some(value) = std::env::var_os("NTFY_RELAY_CONFIG") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    match install_root() {
        Some(root) => default_config_path(&root),
        None => PathBuf::from("ntfy-relay.json"),
    }
}

/// How a normal `run` end is classified. A held lock means another relay owns
/// this root, so the process exits 4 and a supervisor can tell it from a clean
/// stop without parsing the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunExit {
    Clean,
    LockHeld,
}

impl RunExit {
    pub fn code(self) -> i32 {
        match self {
            Self::Clean => 0,
            Self::LockHeld => 4,
        }
    }
}

pub async fn run(config_path: PathBuf) -> Result<RunExit, String> {
    let mut config = load_config(&config_path).map_err(|error| error.to_string())?;
    let logger = Logger::new(
        Some(config.logging.file.clone()),
        config.logging.level,
        config.logging.echo,
        MAX_LOG_BYTES,
    );
    logger.init().map_err(|error| {
        format!(
            "log: cannot open {}: {error}",
            config.logging.file.display()
        )
    })?;

    if !config.unknown_keys.is_empty() {
        logger.warn(&format!(
            "config: unknown keys ignored: {}",
            config.unknown_keys.join(", ")
        ));
    }

    if !config.enabled {
        logger.info("relay disabled by config, stopping any live relay");
        if let Some(root) = install_root() {
            match control_endpoint::request_stop(&root) {
                Ok(true) => logger.info("control stop sent to the live relay"),
                Ok(false) => logger.info("no live relay to stop"),
                Err(error) => logger.warn(&format!("control stop failed: {error}")),
            }
        }
        return Ok(RunExit::Clean);
    }

    if status_checks::is_elevated() {
        logger.warn(
            "relay is running with elevated rights; every agent it drives inherits them, so stop it and start it as the normal user",
        );
    }

    let root =
        install_root().ok_or_else(|| "config: cannot determine the install root".to_string())?;
    let control_path = default_control_path(&root);
    let loaded_control = match load_control(&control_path) {
        Ok(loaded) => loaded,
        Err(error) => {
            logger.error(&error.to_string());
            return Err(error.to_string());
        }
    };
    if loaded_control.missing {
        logger.warn(&format!(
            "control: {} not found, using built-in actions",
            loaded_control.path.display()
        ));
    }

    let lock_file = lock_path_for(&config.state_file);
    let lock = match acquire_lock(&lock_file, std::process::id(), now_ms()) {
        Ok(Acquired::Yes) => LockGuard::new(&lock_file, std::process::id()),
        Ok(Acquired::Running(pid)) => {
            logger.info(&format!("relay already running with pid {pid}, exiting"));
            logger.flush();
            return Ok(RunExit::LockHeld);
        }
        Ok(outcome) => {
            logger.error(&format!(
                "cannot acquire lock {}: {outcome}; another process may hold it",
                lock_file.display()
            ));
            return Err(format!("cannot acquire lock {}", lock_file.display()));
        }
        Err(error) => {
            logger.error(&format!(
                "cannot acquire lock {}: {error}",
                lock_file.display()
            ));
            return Err(error.to_string());
        }
    };

    // The control surface comes up once the lock proves this is the only
    // relay; every later failure drops the endpoint and its runtime file.
    let started = format_timestamp(now_ms());
    let herdr: Arc<dyn ntfy_relay_herdr::HerdrExecutor> =
        Arc::new(ntfy_relay_herdr::Executor::production());
    let (_control, mut control_calls) = control_endpoint::start(&root, &logger, herdr)?;

    let token = match read_token(&config.ntfy.token_file) {
        Some(token) => token,
        None => {
            logger.warn(&format!(
                "token: {} is missing or too short; waiting for ntfy-auth apply",
                config.ntfy.token_file.display()
            ));
            match wait_for_token(&config.ntfy.token_file, &logger, &mut control_calls).await? {
                Some(token) => token,
                None => {
                    logger.info("stopped while waiting for the token");
                    logger.flush();
                    return Ok(RunExit::Clean);
                }
            }
        }
    };

    let deploy_path = config
        .config_path
        .as_ref()
        .and_then(|path| path.parent())
        .map(|root| root.join("ntfy-deploy.json"));

    // The native backend comes up before anything subscribes: the SSE reader
    // needs a live ntfy, and a start failure must be visible in the log rather
    // than a silent retry loop.
    let native = match &config.ntfy.native {
        Some(_) => {
            // The startup auto-switch picks the first available stored profile
            // before the child base URL and the edge read the record. A missing
            // or invalid record leaves the relay start to its normal path.
            if let Some(path) = deploy_path.clone() {
                let auto_logger = logger.clone();
                if let Err(error) =
                    tokio::task::spawn_blocking(move || crate::autoswitch::run(&path, &auto_logger))
                        .await
                {
                    logger.warn(&format!("network: auto task failed: {error}"));
                }
            }
            let native_config = config.clone();
            let native_token = Some(token.clone());
            let native_logger = logger.clone();
            let network_path = deploy_path.clone();
            let started = tokio::task::spawn_blocking(move || {
                crate::native::Native::start(
                    &native_config,
                    native_token,
                    native_logger,
                    network_path,
                )
            })
            .await
            .map_err(|error| format!("native: start task: {error}"))??;
            Some(started)
        }
        None => None,
    };

    let state = match read_state_report(&config.state_file) {
        Ok((state, report)) => {
            if report.truncated_ids > 0 || report.dropped_topics > 0 {
                logger.warn(&format!(
                    "state trimmed ids={} topics={}",
                    report.truncated_ids, report.dropped_topics
                ));
            }
            state
        }
        Err(StateError::Invalid(_))
        | Err(StateError::Version(_))
        | Err(StateError::Oversize)
        | Err(StateError::NotText) => match quarantine_state(&config.state_file, now_ms()) {
            Ok(target) => {
                logger.warn(&format!(
                    "state quarantined to {}, starting empty",
                    target.display()
                ));
                State::new()
            }
            Err(error) => {
                logger.error(&format!("state quarantine failed: {error}"));
                return Err(error.to_string());
            }
        },
        Err(error) => {
            logger.error(&error.to_string());
            return Err(error.to_string());
        }
    };

    match prune_corrupt_backups(&config.state_file, now_ms(), CORRUPT_BACKUP_TTL_SECS) {
        Ok(0) => {}
        Ok(removed) => logger.warn(&format!("state pruned corrupt backups={removed}")),
        Err(error) => logger.warn(&format!("state backup prune failed: {error}")),
    };

    let asks_path = config
        .state_file
        .parent()
        .map(|parent| parent.join(ASK_FILE))
        .unwrap_or_else(|| PathBuf::from(ASK_FILE));
    let (asks, asks_report) = AskStore::open(asks_path.clone(), now_ms());
    if asks_report.trimmed > 0 {
        logger.warn(&format!(
            "asks trimmed rows={} loaded={}",
            asks_report.trimmed, asks_report.loaded
        ));
    }
    if let Some(path) = asks_report.quarantined {
        logger.warn(&format!(
            "asks quarantined to {}, starting empty",
            path.display()
        ));
    }
    if let Some(error) = asks_report.quarantine_error {
        logger.warn(&format!("asks quarantine failed: {error}; starting empty"));
    }
    if let Some(error) = asks_report.read_error {
        logger.warn(&format!("asks read failed: {error}; starting empty"));
    }
    match prune_ask_backups(&asks_path, now_ms(), CORRUPT_BACKUP_TTL_SECS) {
        Ok(0) => {}
        Ok(removed) => logger.warn(&format!("asks pruned corrupt backups={removed}")),
        Err(error) => logger.warn(&format!("asks backup prune failed: {error}")),
    }
    let asks = Arc::new(asks);

    let forms_path = config
        .state_file
        .parent()
        .map(|parent| parent.join(FORM_FILE))
        .unwrap_or_else(|| PathBuf::from(FORM_FILE));
    let (forms, forms_report) = FormStore::open(forms_path.clone(), now_ms());
    if forms_report.trimmed > 0 {
        logger.warn(&format!(
            "forms trimmed rows={} loaded={}",
            forms_report.trimmed, forms_report.loaded
        ));
    }
    if let Some(path) = forms_report.quarantined {
        logger.warn(&format!(
            "forms quarantined to {}, starting empty",
            path.display()
        ));
    }
    if let Some(error) = forms_report.quarantine_error {
        logger.warn(&format!("forms quarantine failed: {error}; starting empty"));
    }
    if let Some(error) = forms_report.read_error {
        logger.warn(&format!("forms read failed: {error}; starting empty"));
    }
    match prune_form_backups(&forms_path, now_ms(), CORRUPT_BACKUP_TTL_SECS) {
        Ok(0) => {}
        Ok(removed) => logger.warn(&format!("forms pruned corrupt backups={removed}")),
        Err(error) => logger.warn(&format!("forms backup prune failed: {error}")),
    }
    let forms = Arc::new(forms);

    let store = Arc::new(
        StateStore::new(config.state_file.clone(), state, logger.clone()).map_err(|error| {
            let message = format!("state writer thread: {error}");
            logger.error(&message);
            message
        })?,
    );
    let home =
        home_dir().ok_or_else(|| "config: cannot determine the home directory".to_string())?;
    let api = build_api(&config, &home, logger.clone()).inspect_err(|error| logger.error(error))?;
    let adapter = build_adapter(&config, api.clone());
    let permissions: Arc<dyn PermissionApi> = adapter.clone();
    let adapter_api: Arc<dyn SessionApi> = adapter.clone();
    let form_api: Arc<dyn FormApi> = adapter.clone();

    let server = NtfyServer::parse(&config.ntfy.server).map_err(|error| {
        let message = format!("config: ntfy.server: {error}");
        logger.error(&message);
        message
    })?;
    let transport_impl = Arc::new(ReqwestTransport::new().map_err(|error| {
        let message = error.to_string();
        logger.error(&message);
        message
    })?);
    // Only the publish path wakes ntfy; the SSE reader gets a refused
    // connection while it is down and retries, which must not start it.
    let transport: Arc<dyn Transport> = match &native {
        Some(native) => Arc::new(crate::native::WakingTransport::new(
            transport_impl.clone(),
            native.clone(),
        )),
        None => transport_impl.clone(),
    };
    let stream: Arc<dyn StreamTransport> = transport_impl;
    let publisher = Publisher::new(server.clone(), Some(token.clone()), transport.clone());

    let log_name = config_path.display().to_string();
    let roots = config
        .project_roots
        .iter()
        .map(|root| root.display().to_string())
        .collect::<Vec<_>>()
        .join(",");
    logger.info(&format!(
        "relay starting config={log_name} roots={roots} outbound={}",
        config.outbound.enabled
    ));

    let (topics_tx, topics_rx) = watch::channel(Vec::new());
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    if let Some(front_config) = &config.front {
        let Some(native) = &native else {
            return Err("config: front needs ntfy.native".to_string());
        };
        let front = Arc::new(native.front(&front_config.listen)?);
        let listener = tokio::net::TcpListener::bind(front.listen)
            .await
            .map_err(|error| format!("front: bind {}: {error}", front.listen))?;
        let bound = listener
            .local_addr()
            .map(|address| address.to_string())
            .unwrap_or_else(|_| front.listen.to_string());
        logger.info(&format!("front: listening on {bound}"));
        let front_shutdown = shutdown_rx.clone();
        tokio::spawn(front.clone().serve(listener, front_shutdown));
        match deploy_path.clone() {
            Some(path) => {
                tokio::spawn(crate::edge::serve(
                    front,
                    path,
                    shutdown_rx.clone(),
                    logger.clone(),
                ));
            }
            None => logger.warn("edge: relay config has no parent; interface listeners disabled"),
        }
    }

    let queue = Arc::new(Mutex::new(MessageQueue::new()));
    let notify = Arc::new(Notify::new());
    let queue_len = Arc::new(AtomicUsize::new(0));
    let last_processed = Arc::new(AtomicI64::new(0));
    let last_event_at = Arc::new(AtomicI64::new(0));
    let topics_count = Arc::new(AtomicUsize::new(0));
    let stopping = Arc::new(AtomicBool::new(false));
    let owners: Arc<RwLock<TopicOwners>> = Arc::new(RwLock::new(TopicOwners::new()));
    // The live root list, shared with discovery and outbound, so a control
    // change reaches outbound scope without a restart.
    let live_roots: Arc<RwLock<ProjectRoots>> =
        Arc::new(RwLock::new(ProjectRoots::new(config.project_roots.clone())));

    // Discovery runs before the outbound task so the shared topic ownership is
    // populated; an empty map owns nothing and would deny every publish.
    let mut projects = ProjectMap::default();
    let mut warning_signature = String::new();
    let mut detail_signature = String::new();
    let mut previous_keys: Vec<String> = Vec::new();
    discover_once(
        api.as_ref(),
        &config,
        &logger,
        &mut projects,
        &owners,
        &live_roots,
        &topics_tx,
        &topics_count,
        &mut previous_keys,
        &mut warning_signature,
        &mut detail_signature,
    )
    .await;

    let mut outbound_supervisor = if config.outbound.enabled {
        let outbound_api: Arc<dyn Api> = api.clone();
        let outbound_events: Arc<dyn EventSource> = api.clone();
        let outbound_config = config.outbound.clone();
        let outbound_roots = live_roots.clone();
        let outbound_server = server.clone();
        let outbound_token = token.clone();
        let outbound_transport = transport.clone();
        let outbound_logger = logger.clone();
        let outbound_shutdown = shutdown_rx.clone();
        let outbound_owners = owners.clone();
        let outbound_asks = asks.clone();
        let outbound_forms = forms.clone();
        let seen_file = config
            .state_file
            .parent()
            .map(|parent| parent.join(SEEN_FILE))
            .unwrap_or_else(|| PathBuf::from(SEEN_FILE));
        let outbound_feed = Arc::new(FeedState::new());
        let outbound_focus = {
            let store = store.clone();
            Arc::new(move || store.tracked_sessions())
        };
        Some(supervisor::spawn(
            "outbound",
            logger.clone(),
            shutdown_rx.clone(),
            RestartPolicy::default(),
            move || {
                run_outbound(OutboundOptions {
                    config: outbound_config.clone(),
                    roots: outbound_roots.clone(),
                    api: outbound_api.clone(),
                    events: outbound_events.clone(),
                    publisher: Publisher::new(
                        outbound_server.clone(),
                        Some(outbound_token.clone()),
                        outbound_transport.clone(),
                    ),
                    log: Arc::new(outbound_logger.clone()),
                    shutdown: outbound_shutdown.clone(),
                    timings: Default::default(),
                    feed: outbound_feed.clone(),
                    focus: outbound_focus.clone(),
                    seen_file: Some(seen_file.clone()),
                    asks: outbound_asks.clone(),
                    forms: outbound_forms.clone(),
                    owners: outbound_owners.clone(),
                })
            },
        ))
    } else {
        logger.info("outbound disabled by config");
        None
    };

    let sse_server = server.clone();
    let sse_token = token.clone();
    let sse_replay_window = config.ntfy.replay_window_minutes;
    let sse_logger = logger.clone();
    let sse_transport = stream;
    let sse_queue = queue.clone();
    let sse_notify = notify.clone();
    let sse_queue_len = queue_len.clone();
    let sse_last_processed = last_processed.clone();
    let sse_last_event_at = last_event_at.clone();
    let sse_topics = topics_rx;
    let sse_shutdown = shutdown_rx.clone();
    let sse_refused = Arc::new(AtomicBool::new(false));
    let task_refused = sse_refused.clone();

    let ready_file = lock_file.clone();
    let ready_pid = std::process::id();
    let ready_logger = logger.clone();
    // The control `stats` phase mirrors the lock phase: starting until the
    // first accepted subscription marks the relay ready.
    let relay_ready = Arc::new(AtomicBool::new(false));
    let ready_flag = relay_ready.clone();
    let sse_ready: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        ready_flag.store(true, Ordering::Relaxed);
        if let Err(error) = crate::lock::set_phase(&ready_file, ready_pid, crate::lock::PHASE_READY)
        {
            ready_logger.warn(&format!("lock: cannot mark the relay ready: {error}"));
        }
    });

    let mut sse_supervisor = Some(supervisor::spawn(
        "inbound sse",
        logger.clone(),
        shutdown_rx.clone(),
        RestartPolicy::default(),
        move || {
            let task = SseTask {
                server: sse_server.clone(),
                token: sse_token.clone(),
                replay_window_minutes: sse_replay_window,
                logger: sse_logger.clone(),
                transport: sse_transport.clone(),
                queue: sse_queue.clone(),
                notify: sse_notify.clone(),
                queue_len: sse_queue_len.clone(),
                last_processed: sse_last_processed.clone(),
                last_event_at: sse_last_event_at.clone(),
                ready: sse_ready.clone(),
                refused: task_refused.clone(),
            };
            let topics = sse_topics.clone();
            let shutdown = sse_shutdown.clone();
            async move {
                task.run(topics, shutdown).await;
                Ok::<(), String>(())
            }
        },
    ));

    // The subscription is live before the inbox walk, so startup latency stays
    // off the replay window.
    prune_now(&config, &logger).await;

    let signal_logger = logger.clone();
    let signal_shutdown = shutdown_tx.clone();
    let signal_stopping = stopping.clone();
    let signal_handle = tokio::spawn(async move {
        let signal = wait_for_signal().await;
        signal_logger.info(&format!("received {signal}, stopping"));
        signal_stopping.store(true, Ordering::Relaxed);
        let _ = signal_shutdown.send(true);
    });

    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let start = Instant::now();
    let status_store = store.clone();
    let status_topics = topics_count.clone();
    let status_queue = queue_len.clone();
    let status_asks = asks.clone();
    let status_sse_refused = sse_refused.clone();
    let status = move || Status {
        topics: status_topics.load(Ordering::Relaxed),
        queue: status_queue.load(Ordering::Relaxed),
        target: Some(status_store.target_summary()),
        asks: status_asks.count(),
        uptime_seconds: Some(start.elapsed().as_secs()),
        sse: status_sse_refused
            .load(Ordering::Relaxed)
            .then(|| "refused".to_string()),
    };
    let target_store = store.clone();
    let hint_now = || now_ms();
    let mut control = Control::new(loaded_control.table, adapter.as_ref(), clock.as_ref())
        .with_status(&status)
        .with_targets(target_store.as_ref())
        .with_hint_clock(&hint_now);
    for warning in control.disabled_warnings() {
        logger.warn(&warning);
    }

    // The control actions share the same adapter, stores and clocks as the
    // phone path; the clones keep both owners alive for the main loop.
    let control_adapter_api = adapter_api.clone();
    let control_permissions = permissions.clone();
    let control_form_api = form_api.clone();
    let control_asks = asks.clone();
    let control_forms = forms.clone();
    let control_store = store.clone();
    let wakes = Arc::new(control_endpoint::Wakes::new());
    let bridge_inbox = Arc::new(control_endpoint::BridgeInbox::new());
    let front_native = native.clone();
    let front_asleep = move || front_native.as_ref().is_some_and(|native| !native.awake());

    let relay = Relay::new(
        config.clone(),
        logger.clone(),
        store,
        adapter_api,
        permissions,
        form_api,
        asks,
        forms,
        publisher,
        transport,
        last_processed,
        server,
        root.join("ntfy-deploy.json"),
    );

    let control_actions = ControlActions {
        adapter: control_adapter_api.as_ref(),
        permissions: control_permissions.as_ref(),
        form_api: control_form_api.as_ref(),
        asks: control_asks.as_ref(),
        forms: control_forms.as_ref(),
        store: control_store.as_ref(),
        wakes: wakes.as_ref(),
        bridge_inbox: bridge_inbox.as_ref(),
        front_asleep: &front_asleep,
        queue: &queue_len,
        last_event: &last_event_at,
        ready: &relay_ready,
    };

    let mut discovery_tick = tokio::time::interval(Duration::from_secs(60));
    discovery_tick.tick().await;
    let mut prune_tick =
        tokio::time::interval(Duration::from_millis(INBOX_PRUNE_INTERVAL_MS as u64));
    prune_tick.tick().await;
    let mut heartbeat_tick = tokio::time::interval(Duration::from_secs_f64(
        config.logging.heartbeat_minutes * 60.0,
    ));
    heartbeat_tick.tick().await;

    let mut sse_done = false;
    let mut outbound_done = false;
    let mut control_closed = false;
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            call = control_calls.recv(), if !control_closed => {
                match call {
                    Some(call) => {
                        let stop = handle_control_call(
                            call,
                            api.as_ref(),
                            &mut config,
                            &config_path,
                            &home,
                            &logger,
                            &mut projects,
                            &owners,
                            &live_roots,
                            &topics_tx,
                            &topics_count,
                            &mut previous_keys,
                            &mut warning_signature,
                            &mut detail_signature,
                            &started,
                            &control_actions,
                        ).await;
                        if stop {
                            break;
                        }
                    }
                    None => control_closed = true,
                }
            }
            result = async {
                sse_supervisor
                    .as_mut()
                    .expect("sse supervisor is active")
                    .await
            }, if !sse_done => {
                sse_done = true;
                if *shutdown_rx.borrow() {
                    break;
                }
                stopping.store(true, Ordering::Relaxed);
                logger.error(&format!("inbound sse supervisor ended: {result:?}"));
                break;
            }
            result = async {
                outbound_supervisor
                    .as_mut()
                    .expect("outbound supervisor is active")
                    .await
            }, if outbound_supervisor.is_some() && !outbound_done => {
                outbound_done = true;
                if *shutdown_rx.borrow() {
                    break;
                }
                stopping.store(true, Ordering::Relaxed);
                logger.error(&format!("outbound supervisor ended: {result:?}"));
                break;
            }
            _ = notify.notified() => {
                relay.drain(&queue, &queue_len, &projects, &mut control, &stopping, &notify).await;
            }
            _ = discovery_tick.tick() => {
                discover_once(
                    api.as_ref(),
                    &config,
                    &logger,
                    &mut projects,
                    &owners,
                    &live_roots,
                    &topics_tx,
                    &topics_count,
                    &mut previous_keys,
                    &mut warning_signature,
                    &mut detail_signature,
                ).await;
            }
            _ = prune_tick.tick() => prune_now(&config, &logger).await,
            _ = heartbeat_tick.tick() => {
                let last = last_event_at.load(Ordering::Relaxed);
                let age = if last > 0 { (now_ms() - last) / 1000 } else { -1 };
                logger.info(&format!(
                    "heartbeat topics={} lastEventAge={} queue={}",
                    topics_count.load(Ordering::Relaxed),
                    age,
                    queue_len.load(Ordering::Relaxed)
                ));
            }
        }
    }

    let _ = shutdown_tx.send(true);
    stopping.store(true, Ordering::Relaxed);
    let stop_wait = TASK_STOP_GRACE + Duration::from_secs(1);
    if !outbound_done {
        if let Some(handle) = outbound_supervisor.take() {
            let _ = tokio::time::timeout(stop_wait, handle).await;
        }
    }
    if !sse_done {
        if let Some(handle) = sse_supervisor.take() {
            let _ = tokio::time::timeout(stop_wait, handle).await;
        }
    }
    signal_handle.abort();
    let dropped = {
        let mut queue = queue.lock().await;
        queue.clear()
    };
    if dropped > 0 {
        logger.warn(&format!("shutdown dropped {dropped} queued message(s)"));
    }
    relay.flush().await;
    logger.info("relay stopped");
    logger.flush();
    drop(lock);
    Ok(RunExit::Clean)
}

/// A token shorter than this is treated as absent, the rule the start applied
/// before it waited.
const MIN_TOKEN_LEN: usize = 10;
const TOKEN_POLL: Duration = Duration::from_secs(1);

fn read_token(path: &Path) -> Option<String> {
    let token = fs::read_to_string(path).ok()?.trim().to_string();
    (token.len() >= MIN_TOKEN_LEN).then_some(token)
}

/// Both stop paths answer with the same success envelope as every other route.
fn stop_response() -> Response {
    Response::ok(())
}

/// A fresh root has no token until `ntfy-auth apply` writes one. The daemon
/// keeps its lock and its control endpoint and waits instead of exiting, so a
/// boot or an install is not reported as a failure, and the token attaches
/// without a restart. `Stop` is answered here, so the CLI can stop a relay that
/// is not on the wire yet; every other route is refused while it waits.
async fn wait_for_token(
    path: &Path,
    logger: &Logger,
    calls: &mut tokio::sync::mpsc::Receiver<ControlCall>,
) -> Result<Option<String>, String> {
    let mut ticker = tokio::time::interval(TOKEN_POLL);
    ticker.tick().await;
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Some(token) = read_token(path) {
                    logger.info(&format!("token: {} appeared, continuing", path.display()));
                    return Ok(Some(token));
                }
            }
            call = calls.recv() => {
                match call {
                    Some(ControlCall::Stop(reply)) => {
                        let _ = reply.send(stop_response());
                        return Ok(None);
                    }
                    Some(call) => refuse_not_ready(call),
                    None => {
                        return Err("control channel closed while waiting for the token".to_string())
                    }
                }
            }
        }
    }
}

fn refuse_not_ready(call: ControlCall) {
    let reply = match call {
        ControlCall::Topics(reply)
        | ControlCall::Status(reply)
        | ControlCall::Sessions(reply)
        | ControlCall::Stats(reply)
        | ControlCall::Wake(reply)
        | ControlCall::BridgeInbox(reply) => reply,
        ControlCall::Add { reply, .. }
        | ControlCall::Remove { reply, .. }
        | ControlCall::Prompt { reply, .. }
        | ControlCall::ReplyPermission { reply, .. }
        | ControlCall::ReplyForm { reply, .. }
        | ControlCall::WakeAck { reply, .. }
        | ControlCall::Bridge { reply, .. }
        | ControlCall::BridgeQueue { reply, .. }
        | ControlCall::BridgeAck { reply, .. } => reply,
        ControlCall::Stop(reply) => reply,
    };
    let _ = reply.send(Response::error(
        ErrorCode::Internal,
        "relay is waiting for its token file",
    ));
}

/// Registration is read once here and again by the wrapper after a transport
/// error or 401, so a service restart does not leave the daemon on a dead port.
fn build_api(
    config: &Config,
    home: &std::path::Path,
    logger: Logger,
) -> Result<Arc<RediscoveringApi>, String> {
    let source = ApiFactory::from_config(config, home, logger.clone())?;
    RediscoveringApi::new(Arc::new(source), logger).map_err(|error| format!("opencode: {error}"))
}

fn build_adapter(config: &Config, api: Arc<dyn Api>) -> Arc<OpenCodeAdapter> {
    let model =
        config.adapter.model.as_ref().and_then(|model| {
            ModelRef::new(&model.provider_id, &model.id, model.variant.as_deref())
        });
    Arc::new(OpenCodeAdapter::new(
        api,
        config.adapter.agent.as_deref(),
        model,
    ))
}

#[allow(clippy::too_many_arguments)]
async fn discover_once(
    api: &dyn Api,
    config: &Config,
    logger: &Logger,
    map: &mut ProjectMap,
    owners: &Arc<RwLock<TopicOwners>>,
    live_roots: &Arc<RwLock<ProjectRoots>>,
    topics_tx: &watch::Sender<Vec<String>>,
    topics_count: &AtomicUsize,
    previous_keys: &mut Vec<String>,
    warning_signature: &mut String,
    detail_signature: &mut String,
) {
    // The root list applies before the query: a removed root denies at once and
    // an added root waits for the owner map, which fails closed.
    if let Ok(mut live) = live_roots.write() {
        live.set(config.project_roots.clone());
    }
    let projects = match api.projects().await {
        Ok(projects) => projects,
        Err(error) => {
            logger.error(&format!(
                "project discovery failed: {error}; discovery pending"
            ));
            return;
        }
    };
    let next = build_project_map(&projects, &config.project_roots);
    apply_project_map(
        next,
        logger,
        map,
        owners,
        topics_tx,
        topics_count,
        previous_keys,
        warning_signature,
        detail_signature,
    );
}

/// Publishes one project map to every consumer: ownership, warnings, the topic
/// log, the subscription watch and the status count.
#[allow(clippy::too_many_arguments)]
fn apply_project_map(
    next: ProjectMap,
    logger: &Logger,
    map: &mut ProjectMap,
    owners: &Arc<RwLock<TopicOwners>>,
    topics_tx: &watch::Sender<Vec<String>>,
    topics_count: &AtomicUsize,
    previous_keys: &mut Vec<String>,
    warning_signature: &mut String,
    detail_signature: &mut String,
) {
    if let Ok(mut owners) = owners.write() {
        owners.clone_from(next.owners());
    }

    let mut warnings: Vec<&str> = next.warnings().iter().map(String::as_str).collect();
    let mut sorted_warnings = warnings.clone();
    sorted_warnings.sort_unstable();
    let signature = sorted_warnings.join("\n");
    if signature != *warning_signature {
        for warning in warnings.drain(..) {
            logger.warn(warning);
        }
        *warning_signature = signature;
    }

    let detail = next
        .topics()
        .into_iter()
        .filter_map(|topic| {
            next.get(&topic).map(|entry| {
                let mut ids = entry.project_ids.clone();
                ids.sort_unstable();
                format!("{}|{}|{}", topic, entry.canonical.display(), ids.join("+"))
            })
        })
        .collect::<Vec<_>>()
        .join("\n");
    if detail != *detail_signature {
        *detail_signature = detail;
        logger.info(&format!("topics now {}", next.len()));
    }

    let mut keys = next.topics();
    keys.sort_unstable();
    if keys != *previous_keys {
        *previous_keys = keys;
        let ordered = next.topics();
        let _ = topics_tx.send(ordered);
    }
    topics_count.store(next.len(), Ordering::Relaxed);
    *map = next;
}

/// What the OpenCode control actions read and drive: the same adapter, ask
/// and form registries, routing store and clocks as the phone path, plus the
/// wake record and the ready flag behind `stats`.
struct ControlActions<'a> {
    adapter: &'a dyn SessionApi,
    permissions: &'a dyn PermissionApi,
    form_api: &'a dyn FormApi,
    asks: &'a AskStore,
    forms: &'a FormStore,
    store: &'a StateStore,
    wakes: &'a control_endpoint::Wakes,
    bridge_inbox: &'a control_endpoint::BridgeInbox,
    front_asleep: &'a dyn Fn() -> bool,
    queue: &'a AtomicUsize,
    last_event: &'a AtomicI64,
    ready: &'a AtomicBool,
}

#[allow(clippy::too_many_arguments)]
async fn handle_control_call(
    call: ControlCall,
    api: &dyn Api,
    config: &mut Config,
    config_path: &Path,
    home: &Path,
    logger: &Logger,
    projects: &mut ProjectMap,
    owners: &Arc<RwLock<TopicOwners>>,
    live_roots: &Arc<RwLock<ProjectRoots>>,
    topics_tx: &watch::Sender<Vec<String>>,
    topics_count: &AtomicUsize,
    previous_keys: &mut Vec<String>,
    warning_signature: &mut String,
    detail_signature: &mut String,
    started: &str,
    actions: &ControlActions<'_>,
) -> bool {
    match call {
        ControlCall::Topics(reply) => {
            let _ = reply.send(Response::ok(control_endpoint::topics_data(
                config, projects,
            )));
            false
        }
        ControlCall::Status(reply) => {
            let data = StatusData {
                pid: std::process::id(),
                started: started.to_string(),
                roots: config
                    .project_roots
                    .iter()
                    .map(|root| root.to_string_lossy().into_owned())
                    .collect(),
                topics: projects.topics(),
            };
            let _ = reply.send(Response::ok(data));
            false
        }
        ControlCall::Add { path, reply } => {
            apply_root_change(
                RootChange::Add,
                path,
                reply,
                api,
                config,
                config_path,
                home,
                logger,
                projects,
                owners,
                live_roots,
                topics_tx,
                topics_count,
                previous_keys,
                warning_signature,
                detail_signature,
            )
            .await;
            false
        }
        ControlCall::Remove { path, reply } => {
            apply_root_change(
                RootChange::Remove,
                path,
                reply,
                api,
                config,
                config_path,
                home,
                logger,
                projects,
                owners,
                live_roots,
                topics_tx,
                topics_count,
                previous_keys,
                warning_signature,
                detail_signature,
            )
            .await;
            false
        }
        ControlCall::Sessions(reply) => {
            let mut sessions = Vec::new();
            let mut failure: Option<Response> = None;
            for entry in projects.entries() {
                match actions
                    .adapter
                    .session_signals(entry, ROUTE_SESSION_LIMIT)
                    .await
                {
                    Ok(signals) => sessions.extend(signals.into_iter().map(|signal| SessionData {
                        id: signal.session.id,
                        topic: entry.topic.clone(),
                        project: entry.canonical.to_string_lossy().into_owned(),
                        parent: signal.parent_id,
                        title: signal.session.title,
                        updated: signal.session.updated,
                        viewed: signal.viewed,
                        running: signal.session.running,
                    })),
                    Err(error) => {
                        failure = Some(adapter_response(&error));
                        break;
                    }
                }
            }
            let _ = reply.send(failure.unwrap_or_else(|| Response::ok(SessionsData { sessions })));
            false
        }
        ControlCall::Prompt { request, reply } => {
            let response = control_prompt(
                &request,
                projects,
                actions,
                config.routing.delivery,
                config.routing.prefer_running,
                logger,
            )
            .await;
            let _ = reply.send(response);
            false
        }
        ControlCall::ReplyPermission {
            session,
            permission,
            decision,
            reply,
        } => {
            let response = match reply_to_permission_ids(
                actions.permissions,
                actions.asks,
                &session,
                &permission,
                decision,
            )
            .await
            {
                Ok(outcome) => {
                    logger.info(&format!(
                        "control permission reply session={session} decision={}",
                        decision.as_str()
                    ));
                    Response::ok(ReplyData {
                        kind: "permission".to_string(),
                        session: session.clone(),
                        id: permission.clone(),
                        decision: Some(decision.as_str().to_string()),
                        already_answered: matches!(
                            outcome,
                            PermissionOutcome::AlreadyAnswered { .. }
                        ),
                    })
                }
                Err(error) => permission_response(&error),
            };
            let _ = reply.send(response);
            false
        }
        ControlCall::ReplyForm {
            session,
            form,
            text,
            reply,
        } => {
            let response =
                match apply_form_reply_to(actions.forms, actions.form_api, &session, &form, &text)
                    .await
                {
                    Ok(_) => {
                        logger.info(&format!("control form reply session={session}"));
                        Response::ok(ReplyData {
                            kind: "form".to_string(),
                            session: session.clone(),
                            id: form.clone(),
                            decision: None,
                            already_answered: false,
                        })
                    }
                    Err(FormError::AlreadyAnswered { .. }) => Response::ok(ReplyData {
                        kind: "form".to_string(),
                        session: session.clone(),
                        id: form.clone(),
                        decision: None,
                        already_answered: true,
                    }),
                    Err(error) => form_response(&error),
                };
            let _ = reply.send(response);
            false
        }
        ControlCall::Stats(reply) => {
            let last = actions.last_event.load(Ordering::Relaxed);
            let age = if last > 0 {
                (now_ms() - last) / 1000
            } else {
                -1
            };
            let data = StatsData {
                pid: std::process::id(),
                started: started.to_string(),
                phase: if actions.ready.load(Ordering::Relaxed) {
                    "ready".to_string()
                } else {
                    "starting".to_string()
                },
                queue: actions.queue.load(Ordering::Relaxed),
                last_event_age: age,
                front_asleep: (actions.front_asleep)(),
                topics: projects.topics(),
                targets: actions
                    .store
                    .targets()
                    .into_iter()
                    .map(|(topic, target)| TargetData {
                        topic,
                        session: target.last,
                        pending: target.pending,
                    })
                    .collect(),
                asks: actions
                    .asks
                    .pending()
                    .into_iter()
                    .map(|ask| AskData {
                        session: ask.session,
                        permission: ask.request,
                        code: ask.code,
                        topic: ask.topic,
                        title: ask.title,
                        pushed: ask.pushed,
                    })
                    .collect(),
                forms: actions
                    .forms
                    .pending()
                    .into_iter()
                    .map(|form| FormData {
                        session: form.session,
                        form: form.form,
                        topic: form.topic,
                        title: form.title,
                        pushed: form.pushed,
                    })
                    .collect(),
                wakes: actions.wakes.pending(),
            };
            let _ = reply.send(Response::ok(data));
            false
        }
        ControlCall::Wake(reply) => {
            let _ = reply.send(Response::ok(WakesData {
                wakes: actions.wakes.pending(),
            }));
            false
        }
        ControlCall::WakeAck { id, reply } => {
            if actions.wakes.ack(&id) {
                logger.info(&format!("control wake ack id={id}"));
                let _ = reply.send(Response::ok(WakeAckData { id, acked: true }));
            } else {
                let _ = reply.send(Response::error(ErrorCode::NotFound, "unknown wake id"));
            }
            false
        }
        ControlCall::Bridge {
            envelope,
            body,
            reply,
        } => {
            let id = envelope.id.clone();
            let request = PromptRequest {
                project: envelope.target.project.clone(),
                session: envelope.target.session.clone(),
                text: body,
                files: Vec::new(),
                create: false,
            };
            let response = control_prompt(
                &request,
                projects,
                actions,
                config.routing.delivery,
                config.routing.prefer_running,
                logger,
            )
            .await;
            let response = if response.status == 200 {
                Response::ok(BridgeIdData { id })
            } else {
                response
            };
            let _ = reply.send(response);
            false
        }
        ControlCall::BridgeQueue { entry, reply } => {
            let id = entry.envelope.id.clone();
            if actions.bridge_inbox.queue(entry) {
                logger.info(&format!("control bridge queued id={id}"));
                let _ = reply.send(Response::ok(BridgeIdData { id }));
            } else {
                let _ = reply.send(Response::error(
                    ErrorCode::Conflict,
                    "bridge inbox id already pending",
                ));
            }
            false
        }
        ControlCall::BridgeInbox(reply) => {
            let _ = reply.send(control_endpoint::bridge_inbox_response(
                &actions.bridge_inbox.pending(),
            ));
            false
        }
        ControlCall::BridgeAck { id, reply } => {
            if actions.bridge_inbox.ack(&id) {
                logger.info(&format!("control bridge ack id={id}"));
                let _ = reply.send(Response::ok(BridgeAckData { id, acked: true }));
            } else {
                let _ = reply.send(Response::error(ErrorCode::NotFound, "unknown bridge id"));
            }
            false
        }
        ControlCall::Stop(reply) => {
            let _ = reply.send(stop_response());
            true
        }
    }
}

/// One `POST /v1/prompt` execution: resolve the project in the live map, then
/// create, name, or route the session exactly as the phone path does. The
/// prompt text is message content and is never logged.
async fn control_prompt(
    request: &PromptRequest,
    projects: &ProjectMap,
    actions: &ControlActions<'_>,
    delivery: Delivery,
    prefer_running: bool,
    logger: &Logger,
) -> Response {
    let Some(entry) = projects.find_project(&request.project) else {
        return Response::error(ErrorCode::NotFound, "unknown project");
    };
    let entry = entry.clone();
    let files: Vec<PromptFile> = request
        .files
        .iter()
        .map(|file| PromptFile {
            path: PathBuf::from(&file.path),
            name: Path::new(&file.path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| file.path.clone()),
        })
        .collect();
    let mut created = false;
    let mut clear_pending = false;
    let result: Result<String, Response> = match (&request.session, request.create) {
        (None, true) => {
            match actions
                .adapter
                .create_session(NewSession {
                    entry: &entry,
                    title: None,
                })
                .await
            {
                Ok(session) => {
                    created = true;
                    let session_id = session.id;
                    match prompt_session(
                        actions.adapter,
                        &entry,
                        &session_id,
                        &request.text,
                        delivery,
                        &files,
                    )
                    .await
                    {
                        Ok(()) => Ok(session_id),
                        Err(error) => Err(deliver_response(&error)),
                    }
                }
                Err(error) => Err(adapter_response(&error)),
            }
        }
        (Some(session_id), _) => {
            match deliver_prompt_to(
                actions.adapter,
                &entry,
                session_id,
                &request.text,
                delivery,
                &files,
            )
            .await
            {
                Ok(_) => Ok(session_id.clone()),
                Err(error) => Err(deliver_response(&error)),
            }
        }
        (None, false) => {
            let target = actions.store.target(&entry.topic);
            let hints = Hints {
                last: target.last.as_deref(),
                last_at: target.last_at,
                pending: target.pending.as_deref(),
                pending_at: target.pending_at,
            };
            match deliver_prompt(
                actions.adapter,
                DeliveryRequest {
                    entry: &entry,
                    hints,
                    prefer_running,
                    windows: Windows::default(),
                    now: now_ms(),
                    text: &request.text,
                    delivery,
                    files: &files,
                },
            )
            .await
            {
                Ok(resolved) => {
                    clear_pending = resolved.source == Source::Pending;
                    Ok(resolved.session.id)
                }
                Err(error) => Err(deliver_response(&error)),
            }
        }
    };
    match result {
        Ok(session) => {
            let at = now_ms();
            actions.store.set_last(&entry.topic, &session, at);
            if clear_pending {
                actions.store.set_pending(&entry.topic, None, at);
            }
            logger.info(&format!(
                "control prompt session={session} created={created} files={}",
                files.len()
            ));
            Response::ok(PromptData {
                session,
                topic: entry.topic.clone(),
                project: entry.canonical.to_string_lossy().into_owned(),
                created,
            })
        }
        Err(response) => response,
    }
}

fn code_for_status(status: u16) -> ErrorCode {
    match status {
        404 => ErrorCode::NotFound,
        400..=499 => ErrorCode::Invalid,
        _ => ErrorCode::Internal,
    }
}

fn adapter_response(error: &AdapterError) -> Response {
    let code = match error.status() {
        Some(status @ 400..=499) if status != 401 => code_for_status(status),
        _ => ErrorCode::Internal,
    };
    Response::error(code, error.message())
}

fn deliver_response(error: &DeliverError) -> Response {
    match error {
        DeliverError::Adapter(adapter) => adapter_response(adapter),
        DeliverError::NoSession | DeliverError::NotFound => {
            Response::error(ErrorCode::NotFound, &error.message())
        }
        DeliverError::ChildSession => Response::error(ErrorCode::Invalid, &error.message()),
    }
}

fn permission_response(error: &PermissionError) -> Response {
    match error {
        PermissionError::Server { status, message } => {
            Response::error(code_for_status(*status), message)
        }
        PermissionError::Adapter(adapter) => adapter_response(adapter),
        PermissionError::NoAsk | PermissionError::UnknownCode { .. } => {
            Response::error(ErrorCode::NotFound, &error.message())
        }
        PermissionError::Ambiguous { .. } => Response::error(ErrorCode::Conflict, &error.message()),
    }
}

fn form_response(error: &FormError) -> Response {
    match error {
        FormError::Server { status, message } => Response::error(code_for_status(*status), message),
        FormError::Adapter(adapter) => adapter_response(adapter),
        FormError::NoForm => Response::error(ErrorCode::NotFound, &error.message()),
        FormError::AlreadyAnswered { .. } => Response::error(ErrorCode::Conflict, &error.message()),
    }
}

#[allow(clippy::too_many_arguments)]
async fn apply_root_change(
    change: RootChange,
    path: String,
    reply: std::sync::mpsc::Sender<Response>,
    api: &dyn Api,
    config: &mut Config,
    config_path: &Path,
    home: &Path,
    logger: &Logger,
    projects: &mut ProjectMap,
    owners: &Arc<RwLock<TopicOwners>>,
    live_roots: &Arc<RwLock<ProjectRoots>>,
    topics_tx: &watch::Sender<Vec<String>>,
    topics_count: &AtomicUsize,
    previous_keys: &mut Vec<String>,
    warning_signature: &mut String,
    detail_signature: &mut String,
) {
    let verb = match change {
        RootChange::Add => "add",
        RootChange::Remove => "remove",
    };
    let edit = match control_endpoint::edit_roots(&config.project_roots, change, &path, home) {
        Ok(edit) => edit,
        Err((code, message)) => {
            logger.warn(&format!(
                "control roots {verb} rejected path={path}: {message}"
            ));
            let _ = reply.send(Response::error(code, &message));
            return;
        }
    };
    if let Err(error) = config_write::write_roots(config_path, &edit.roots, home) {
        logger.error(&format!("control roots {verb} failed path={path}: {error}"));
        let _ = reply.send(Response::error(ErrorCode::Internal, &error));
        return;
    }
    config.project_roots = edit.roots;
    // The new root list applies before the query: a removed root stops routing
    // at once, and an added root waits for the owner map, which fails closed.
    let mut filtered = projects.clone();
    filtered.retain_roots(&config.project_roots);
    apply_project_map(
        filtered,
        logger,
        projects,
        owners,
        topics_tx,
        topics_count,
        previous_keys,
        warning_signature,
        detail_signature,
    );
    // The filtered map is already live and the reply goes out before the query,
    // so a slow or timing-out discovery never turns a landed edit into a CLI
    // timeout. The next tick publishes anything the query adds.
    let _ = reply.send(Response::ok(control_endpoint::topics_data(
        config, projects,
    )));
    discover_once(
        api,
        config,
        logger,
        projects,
        owners,
        live_roots,
        topics_tx,
        topics_count,
        previous_keys,
        warning_signature,
        detail_signature,
    )
    .await;
    let dropped = if edit.dropped.is_empty() {
        String::new()
    } else {
        format!(" dropped={}", edit.dropped.join(","))
    };
    logger.info(&format!(
        "control roots {verb} path={}{} roots={} topics={}",
        edit.resolved.display(),
        dropped,
        config.project_roots.len(),
        projects.len()
    ));
}

async fn prune_now(config: &Config, logger: &Logger) {
    let roots = config.project_roots.clone();
    let inbox_dir = config.files.inbox_dir.clone();
    let totals = tokio::task::spawn_blocking(move || {
        prune_inboxes(&roots, &inbox_dir, now_ms(), INBOX_RETENTION_MS)
    })
    .await;
    let totals = match totals {
        Ok(totals) => totals,
        Err(error) => {
            logger.warn(&format!("inbox prune task failed: {error}"));
            return;
        }
    };
    for (root, error) in &totals.failed_roots {
        logger.warn(&format!(
            "inbox prune failed for {}: {}",
            root.display(),
            clip(error, 300)
        ));
    }
    logger.info(&format!(
        "inbox-prune roots={} removed={} bytes={} failed={}",
        totals.roots, totals.removed, totals.bytes, totals.failed
    ));
}

/// Releasing on drop covers every early return after the lock is taken.
struct LockGuard {
    path: PathBuf,
    pid: u32,
}

impl LockGuard {
    fn new(path: &std::path::Path, pid: u32) -> Self {
        Self {
            path: path.to_path_buf(),
            pid,
        }
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        crate::lock::release_lock(&self.path, self.pid);
    }
}

#[cfg(unix)]
async fn wait_for_signal() -> &'static str {
    use tokio::signal::unix::{signal, SignalKind};
    if let Ok(mut terminate) = signal(SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => "SIGINT",
            _ = terminate.recv() => "SIGTERM",
        }
    } else {
        let _ = tokio::signal::ctrl_c().await;
        "SIGINT"
    }
}

#[cfg(not(unix))]
async fn wait_for_signal() -> &'static str {
    let _ = tokio::signal::ctrl_c().await;
    "SIGINT"
}

#[cfg(test)]
mod tests {
    use super::*;
    use ntfy_relay_core::config::LogLevel;
    use ntfy_relay_opencode::api::ApiError;

    fn temp(tag: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("temp")
            .join("app-runner-tests")
            .join(tag);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn logger(dir: &Path) -> Logger {
        Logger::new(
            Some(dir.join("relay.log")),
            LogLevel::Info,
            false,
            MAX_LOG_BYTES,
        )
    }

    fn calls() -> (
        tokio::sync::mpsc::Sender<ControlCall>,
        tokio::sync::mpsc::Receiver<ControlCall>,
    ) {
        tokio::sync::mpsc::channel(8)
    }

    async fn settle() {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    }

    #[test]
    fn a_missing_or_short_token_reads_as_absent() {
        let dir = temp("absent");
        let path = dir.join("ntfy-token.txt");
        assert_eq!(read_token(&path), None);
        fs::write(&path, "short\n").unwrap();
        assert_eq!(read_token(&path), None);
        fs::write(&path, "token-123456\n").unwrap();
        assert_eq!(read_token(&path), Some("token-123456".to_string()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_token_that_appears_ends_the_wait() {
        let dir = temp("appears");
        let path = dir.join("ntfy-token.txt");
        let log = logger(&dir);
        let (_tx, mut rx) = calls();
        let task_path = path.clone();
        let task = tokio::spawn(async move { wait_for_token(&task_path, &log, &mut rx).await });

        settle().await;
        tokio::time::advance(Duration::from_secs(2)).await;
        settle().await;
        assert!(!task.is_finished());

        fs::write(&path, "token-123456\n").unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(task.await.unwrap(), Ok(Some("token-123456".to_string())));
    }

    #[tokio::test(start_paused = true)]
    async fn stop_ends_the_wait_with_ok() {
        let dir = temp("stop");
        let path = dir.join("ntfy-token.txt");
        let log = logger(&dir);
        let (tx, mut rx) = calls();
        let task_path = path.clone();
        let task = tokio::spawn(async move { wait_for_token(&task_path, &log, &mut rx).await });

        let (reply, answer) = std::sync::mpsc::channel();
        tx.send(ControlCall::Stop(reply)).await.unwrap();
        settle().await;

        let response = answer.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(response.status, 200);
        let body: serde_json::Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["ok"], true);
        assert!(body.get("data").is_some(), "{}", response.body);
        assert_eq!(task.await.unwrap(), Ok(None));
    }

    #[test]
    fn the_stop_reply_uses_the_success_envelope() {
        let response = stop_response();
        assert_eq!(response.status, 200);
        let body: serde_json::Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["ok"], true);
        assert!(body.get("data").is_some(), "{}", response.body);
    }

    #[tokio::test(start_paused = true)]
    async fn other_routes_are_refused_until_the_token_appears() {
        let dir = temp("refused");
        let path = dir.join("ntfy-token.txt");
        let log = logger(&dir);
        let (tx, mut rx) = calls();
        let task_path = path.clone();
        let task = tokio::spawn(async move { wait_for_token(&task_path, &log, &mut rx).await });

        let (reply, answer) = std::sync::mpsc::channel();
        tx.send(ControlCall::Topics(reply)).await.unwrap();
        settle().await;

        let response = answer.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(response.status, 500);
        assert!(
            response.body.contains("waiting for its token file"),
            "{}",
            response.body
        );
        assert!(!task.is_finished());

        fs::write(&path, "token-123456\n").unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(task.await.unwrap(), Ok(Some("token-123456".to_string())));
    }

    #[tokio::test(start_paused = true)]
    async fn open_code_routes_are_refused_until_the_token_appears() {
        let dir = temp("refused-open-code");
        let path = dir.join("ntfy-token.txt");
        let log = logger(&dir);
        let (tx, mut rx) = calls();
        let task_path = path.clone();
        let task = tokio::spawn(async move { wait_for_token(&task_path, &log, &mut rx).await });

        let (reply, answer) = std::sync::mpsc::channel();
        tx.send(ControlCall::Sessions(reply)).await.unwrap();
        settle().await;

        let response = answer.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(response.status, 500);
        assert!(
            response.body.contains("waiting for its token file"),
            "{}",
            response.body
        );
        assert!(!task.is_finished());

        fs::write(&path, "token-123456\n").unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(task.await.unwrap(), Ok(Some("token-123456".to_string())));
    }

    use ntfy_relay_core::adapter::{
        Capability, Permission, PermissionDecision, PromptRequest, Session, SessionSignal,
    };
    use ntfy_relay_core::config::load_config_from_text;
    use ntfy_relay_opencode::api::{ProjectInfo, ProjectTime};
    use serde_json::Value;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct ControlFake {
        signals: Vec<SessionSignal>,
        prompts: StdMutex<Vec<(String, String)>>,
        replies: StdMutex<Vec<(String, String, PermissionDecision)>>,
        cancels: StdMutex<Vec<(String, String, String)>>,
        reply_fail: StdMutex<Option<u16>>,
    }

    #[async_trait::async_trait]
    impl SessionApi for ControlFake {
        fn capabilities(&self) -> &[Capability] {
            static CAPABILITIES: [Capability; 5] = [
                Capability::SessionCreate,
                Capability::SessionList,
                Capability::SessionPin,
                Capability::SessionAuto,
                Capability::Prompt,
            ];
            &CAPABILITIES
        }

        async fn create_session(&self, request: NewSession<'_>) -> Result<Session, AdapterError> {
            Ok(Session {
                id: "ses_new".to_string(),
                title: request.title.map(str::to_string),
                running: false,
                updated: 300,
                project_id: request.entry.project_ids.first().cloned(),
            })
        }

        async fn list_sessions(
            &self,
            _entry: &ntfy_relay_core::adapter::ProjectEntry,
            limit: usize,
        ) -> Result<Vec<Session>, AdapterError> {
            Ok(self
                .signals
                .iter()
                .take(limit)
                .map(|signal| signal.session.clone())
                .collect())
        }

        async fn session_signals(
            &self,
            _entry: &ntfy_relay_core::adapter::ProjectEntry,
            _limit: usize,
        ) -> Result<Vec<SessionSignal>, AdapterError> {
            Ok(self.signals.clone())
        }

        async fn prompt(&self, request: PromptRequest<'_>) -> Result<(), AdapterError> {
            self.prompts
                .lock()
                .unwrap()
                .push((request.session_id.to_string(), request.text.to_string()));
            Ok(())
        }
    }

    #[async_trait::async_trait]
    impl PermissionApi for ControlFake {
        async fn list_permissions(
            &self,
            _session_id: &str,
        ) -> Result<Vec<Permission>, AdapterError> {
            Ok(Vec::new())
        }

        async fn reply_permission(
            &self,
            session_id: &str,
            permission_id: &str,
            decision: PermissionDecision,
        ) -> Result<(), AdapterError> {
            if let Some(status) = *self.reply_fail.lock().unwrap() {
                return Err(AdapterError::with_status(status, "fake refusal"));
            }
            self.replies.lock().unwrap().push((
                session_id.to_string(),
                permission_id.to_string(),
                decision,
            ));
            Ok(())
        }
    }

    #[async_trait::async_trait]
    impl FormApi for ControlFake {
        async fn cancel_form(
            &self,
            session_id: &str,
            form_id: &str,
            message: &str,
        ) -> Result<(), AdapterError> {
            self.cancels.lock().unwrap().push((
                session_id.to_string(),
                form_id.to_string(),
                message.to_string(),
            ));
            Ok(())
        }
    }

    fn signal(id: &str, title: &str, updated: i64, parent: Option<&str>) -> SessionSignal {
        SessionSignal {
            session: Session {
                id: id.to_string(),
                title: Some(title.to_string()),
                running: false,
                updated,
                project_id: Some("p1".to_string()),
            },
            viewed: updated,
            parent_id: parent.map(str::to_string),
        }
    }

    struct ControlFixture {
        root: PathBuf,
        config: Config,
        projects: ProjectMap,
        adapter: Arc<ControlFake>,
        adapter_api: Arc<dyn SessionApi>,
        permissions: Arc<dyn PermissionApi>,
        form_api: Arc<dyn FormApi>,
        asks: Arc<AskStore>,
        forms: Arc<FormStore>,
        store: Arc<StateStore>,
        wakes: Arc<control_endpoint::Wakes>,
        bridge_inbox: Arc<control_endpoint::BridgeInbox>,
        front_asleep_flag: Arc<AtomicBool>,
        queue: AtomicUsize,
        last_event: AtomicI64,
        ready: AtomicBool,
        _dir: ntfy_relay_core::test_support::Scratch,
    }

    impl ControlFixture {
        fn new(tag: &str) -> Self {
            let dir =
                ntfy_relay_core::test_support::Scratch::new(&format!("app-runner-control-{tag}"));
            let root = dir.path().to_path_buf();
            let config = load_config_from_text(
                &serde_json::json!({
                    "ntfy": { "server": "https://ntfy.test", "tokenFile": "token.txt" },
                    "projectRoots": [root.to_string_lossy()],
                    "logging": { "file": root.join("relay.log").to_string_lossy() },
                    "stateFile": root.join("state.json").to_string_lossy()
                })
                .to_string(),
                Some(&root.join("ntfy-relay.json")),
                &root,
            )
            .unwrap();
            let projects = build_project_map(
                &[ProjectInfo {
                    id: "p1".to_string(),
                    canonical: Some(root.join("proj").to_string_lossy().into_owned()),
                    time: ProjectTime { active: 1 },
                }],
                std::slice::from_ref(&root),
            );
            let adapter = Arc::new(ControlFake {
                signals: vec![
                    signal("ses_1", "Fix links", 100, None),
                    signal("ses_child", "Child", 200, Some("ses_1")),
                ],
                ..ControlFake::default()
            });
            let (asks, _) = AskStore::open(root.join(ASK_FILE), 0);
            let (forms, _) = FormStore::open(root.join(FORM_FILE), 0);
            let store = Arc::new(
                StateStore::new(
                    root.join("state.json"),
                    State::new(),
                    Logger::new(None, LogLevel::Info, false, 1024),
                )
                .unwrap(),
            );
            Self {
                root,
                config,
                projects,
                adapter: adapter.clone(),
                adapter_api: adapter.clone(),
                permissions: adapter.clone(),
                form_api: adapter,
                asks: Arc::new(asks),
                forms: Arc::new(forms),
                store,
                wakes: Arc::new(control_endpoint::Wakes::new()),
                bridge_inbox: Arc::new(control_endpoint::BridgeInbox::new()),
                front_asleep_flag: Arc::new(AtomicBool::new(false)),
                queue: AtomicUsize::new(0),
                last_event: AtomicI64::new(0),
                ready: AtomicBool::new(false),
                _dir: dir,
            }
        }

        fn project_path(&self) -> String {
            self.root.join("proj").to_string_lossy().into_owned()
        }

        async fn dispatch(
            &mut self,
            make: impl FnOnce(std::sync::mpsc::Sender<Response>) -> ControlCall,
        ) -> Response {
            let (reply, answer) = std::sync::mpsc::channel();
            // Built from field paths so the mutable config and project map
            // borrows below stay disjoint from these shared ones.
            let asleep_flag = self.front_asleep_flag.clone();
            let front_asleep = move || asleep_flag.load(Ordering::Relaxed);
            let actions = ControlActions {
                adapter: self.adapter_api.as_ref(),
                permissions: self.permissions.as_ref(),
                form_api: self.form_api.as_ref(),
                asks: self.asks.as_ref(),
                forms: self.forms.as_ref(),
                store: self.store.as_ref(),
                wakes: self.wakes.as_ref(),
                bridge_inbox: self.bridge_inbox.as_ref(),
                front_asleep: &front_asleep,
                queue: &self.queue,
                last_event: &self.last_event,
                ready: &self.ready,
            };
            let owners: Arc<RwLock<TopicOwners>> = Arc::new(RwLock::new(TopicOwners::new()));
            let live_roots: Arc<RwLock<ProjectRoots>> =
                Arc::new(RwLock::new(ProjectRoots::new(vec![self.root.clone()])));
            let (topics_tx, _topics_rx) = watch::channel(Vec::new());
            let topics_count = AtomicUsize::new(0);
            let mut previous_keys = Vec::new();
            let mut warning_signature = String::new();
            let mut detail_signature = String::new();
            let log = Logger::new(None, LogLevel::Info, false, 1024);
            let config_path = self.root.join("ntfy-relay.json");
            let stop = handle_control_call(
                make(reply),
                &FailingApi,
                &mut self.config,
                &config_path,
                &self.root.clone(),
                &log,
                &mut self.projects,
                &owners,
                &live_roots,
                &topics_tx,
                &topics_count,
                &mut previous_keys,
                &mut warning_signature,
                &mut detail_signature,
                "started",
                &actions,
            )
            .await;
            assert!(!stop);
            answer.recv_timeout(Duration::from_secs(5)).unwrap()
        }
    }

    fn data_of(response: &Response) -> Value {
        serde_json::from_str(&response.body).expect("json")
    }

    fn prompt_request(
        project: &str,
        session: Option<&str>,
        create: bool,
    ) -> ntfy_relay_control::types::PromptRequest {
        ntfy_relay_control::types::PromptRequest {
            project: project.to_string(),
            session: session.map(str::to_string),
            text: "fix it".to_string(),
            files: Vec::new(),
            create,
        }
    }

    fn bridge_envelope(
        id: &str,
        kind: &str,
        reply: Option<&str>,
        session: Option<&str>,
    ) -> ntfy_relay_control::types::BridgeEnvelope {
        ntfy_relay_control::types::BridgeEnvelope {
            v: 1,
            id: id.to_string(),
            kind: kind.to_string(),
            bridge: "bridge:mail".to_string(),
            target: ntfy_relay_control::types::BridgeTarget {
                project: "proj".to_string(),
                session: session.map(str::to_string),
            },
            action: "read".to_string(),
            args: serde_json::json!({"folder": "inbox"}),
            reply: reply.map(str::to_string),
        }
    }

    fn bridge_body(envelope: &ntfy_relay_control::types::BridgeEnvelope) -> String {
        serde_json::to_string(envelope).expect("envelope json")
    }

    fn bridge_entry(
        envelope: ntfy_relay_control::types::BridgeEnvelope,
    ) -> crate::control_endpoint::BridgeInboxEntry {
        let body = bridge_body(&envelope);
        let body_hash = ntfy_relay_control::types::compute_body_hash(body.as_bytes());
        crate::control_endpoint::BridgeInboxEntry {
            body,
            envelope,
            body_hash,
        }
    }

    #[tokio::test]
    async fn sessions_are_listed_per_project() {
        let mut fixture = ControlFixture::new("sessions");
        let response = fixture.dispatch(ControlCall::Sessions).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let value = data_of(&response);
        let sessions = value["data"]["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0]["id"], "ses_1");
        assert_eq!(sessions[0]["topic"], "proj");
        assert!(sessions[0]["project"].as_str().unwrap().ends_with("proj"));
        assert!(sessions[0]["parent"].is_null());
        assert_eq!(sessions[0]["title"], "Fix links");
        assert_eq!(sessions[0]["updated"], 100);
        assert_eq!(sessions[0]["viewed"], 100);
        assert_eq!(sessions[1]["parent"], "ses_1");
    }

    #[tokio::test]
    async fn a_routed_prompt_uses_the_phone_target_rules() {
        let mut fixture = ControlFixture::new("routed");
        // The topic form resolves too; the child session is never routed to.
        let response = fixture
            .dispatch(|reply| ControlCall::Prompt {
                request: prompt_request("proj", None, false),
                reply,
            })
            .await;
        assert_eq!(response.status, 200, "{}", response.body);
        let value = data_of(&response);
        assert_eq!(value["data"]["session"], "ses_1");
        assert_eq!(value["data"]["created"], false);
        assert_eq!(
            fixture.adapter.prompts.lock().unwrap().as_slice(),
            &[("ses_1".to_string(), "fix it".to_string())]
        );
        assert_eq!(fixture.store.target("proj").last.as_deref(), Some("ses_1"));
    }

    #[tokio::test]
    async fn an_explicit_prompt_names_its_session() {
        let mut fixture = ControlFixture::new("explicit");
        let project = fixture.project_path();
        let response = fixture
            .dispatch(|reply| ControlCall::Prompt {
                request: prompt_request(&project, Some("ses_1"), false),
                reply,
            })
            .await;
        assert_eq!(response.status, 200, "{}", response.body);
        assert_eq!(data_of(&response)["data"]["session"], "ses_1");
        assert_eq!(fixture.store.target("proj").last.as_deref(), Some("ses_1"));
    }

    #[tokio::test]
    async fn explicit_child_and_unknown_sessions_are_refused() {
        let mut fixture = ControlFixture::new("explicit-refused");
        let project = fixture.project_path();
        let child = fixture
            .dispatch(|reply| ControlCall::Prompt {
                request: prompt_request(&project, Some("ses_child"), false),
                reply,
            })
            .await;
        assert_eq!(child.status, 400, "{}", child.body);
        assert_eq!(data_of(&child)["error"]["code"], "invalid");
        let unknown = fixture
            .dispatch(|reply| ControlCall::Prompt {
                request: prompt_request(&project, Some("ses_nope"), false),
                reply,
            })
            .await;
        assert_eq!(unknown.status, 404, "{}", unknown.body);
        assert_eq!(data_of(&unknown)["error"]["code"], "not-found");
        assert!(fixture.adapter.prompts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn prompt_create_makes_and_prompts_a_session() {
        let mut fixture = ControlFixture::new("create");
        let project = fixture.project_path();
        let response = fixture
            .dispatch(|reply| ControlCall::Prompt {
                request: prompt_request(&project, None, true),
                reply,
            })
            .await;
        assert_eq!(response.status, 200, "{}", response.body);
        let value = data_of(&response);
        assert_eq!(value["data"]["session"], "ses_new");
        assert_eq!(value["data"]["created"], true);
        assert_eq!(
            fixture.adapter.prompts.lock().unwrap().as_slice(),
            &[("ses_new".to_string(), "fix it".to_string())]
        );
        assert_eq!(
            fixture.store.target("proj").last.as_deref(),
            Some("ses_new")
        );
    }

    #[tokio::test]
    async fn prompt_to_an_unknown_project_is_not_found() {
        let mut fixture = ControlFixture::new("unknown-project");
        let response = fixture
            .dispatch(|reply| ControlCall::Prompt {
                request: prompt_request("/no/such/project", None, false),
                reply,
            })
            .await;
        assert_eq!(response.status, 404, "{}", response.body);
        assert_eq!(data_of(&response)["error"]["code"], "not-found");
    }

    #[tokio::test]
    async fn a_permission_reply_by_ids_removes_the_ask() {
        let mut fixture = ControlFixture::new("reply-permission");
        fixture
            .asks
            .register("per_1", "ses_1", "proj", "Fix links", 100)
            .unwrap();
        let response = fixture
            .dispatch(|reply| ControlCall::ReplyPermission {
                session: "ses_1".to_string(),
                permission: "per_1".to_string(),
                decision: PermissionDecision::Once,
                reply,
            })
            .await;
        assert_eq!(response.status, 200, "{}", response.body);
        let value = data_of(&response);
        assert_eq!(value["data"]["kind"], "permission");
        assert_eq!(value["data"]["id"], "per_1");
        assert_eq!(value["data"]["decision"], "once");
        assert_eq!(value["data"]["alreadyAnswered"], false);
        assert_eq!(
            fixture.adapter.replies.lock().unwrap().as_slice(),
            &[(
                "ses_1".to_string(),
                "per_1".to_string(),
                PermissionDecision::Once
            )]
        );
        assert_eq!(fixture.asks.count(), 0);

        *fixture.adapter.reply_fail.lock().unwrap() = Some(404);
        fixture
            .asks
            .register("per_2", "ses_1", "proj", "Fix links", 200)
            .unwrap();
        let settled = fixture
            .dispatch(|reply| ControlCall::ReplyPermission {
                session: "ses_1".to_string(),
                permission: "per_2".to_string(),
                decision: PermissionDecision::Reject,
                reply,
            })
            .await;
        assert_eq!(settled.status, 200, "{}", settled.body);
        assert_eq!(data_of(&settled)["data"]["alreadyAnswered"], true);
        assert_eq!(fixture.asks.count(), 0);
    }

    #[tokio::test]
    async fn a_form_reply_by_ids_cancels_with_the_text() {
        let mut fixture = ControlFixture::new("reply-form");
        let register = |form: &str, pushed: i64| ntfy_relay_core::forms::FormRecord {
            code: String::new(),
            form: form.to_string(),
            session: "ses_1".to_string(),
            topic: "proj".to_string(),
            title: "Questions".to_string(),
            pushed,
            fields: Vec::new(),
        };
        fixture.forms.register(register("frm_1", 1)).unwrap();
        let response = fixture
            .dispatch(|reply| ControlCall::ReplyForm {
                session: "ses_1".to_string(),
                form: "frm_1".to_string(),
                text: "keep both".to_string(),
                reply,
            })
            .await;
        assert_eq!(response.status, 200, "{}", response.body);
        assert_eq!(data_of(&response)["data"]["kind"], "form");
        assert_eq!(fixture.forms.count(), 0);

        fixture.forms.register(register("frm_2", 2)).unwrap();
        let empty = fixture
            .dispatch(|reply| ControlCall::ReplyForm {
                session: "ses_1".to_string(),
                form: "frm_2".to_string(),
                text: String::new(),
                reply,
            })
            .await;
        assert_eq!(empty.status, 200, "{}", empty.body);
        assert_eq!(
            fixture.adapter.cancels.lock().unwrap().as_slice(),
            &[
                (
                    "ses_1".to_string(),
                    "frm_1".to_string(),
                    "keep both".to_string()
                ),
                (
                    "ses_1".to_string(),
                    "frm_2".to_string(),
                    ntfy_relay_inbound::form_reply::EMPTY_ANSWER.to_string()
                ),
            ]
        );
    }

    #[tokio::test]
    async fn stats_carries_asks_forms_wakes_targets_and_phase() {
        let mut fixture = ControlFixture::new("stats");
        let registered = fixture
            .asks
            .register("per_1", "ses_1", "proj", "Fix links", 100)
            .unwrap();
        fixture
            .forms
            .register(ntfy_relay_core::forms::FormRecord {
                code: String::new(),
                form: "frm_1".to_string(),
                session: "ses_1".to_string(),
                topic: "proj".to_string(),
                title: "Questions".to_string(),
                pushed: 100,
                fields: Vec::new(),
            })
            .unwrap();
        let wake = fixture.wakes.record(
            Some("svc-a".to_string()),
            Some("proj".to_string()),
            None,
            1234,
        );
        fixture.store.set_last("proj", "ses_1", 111);
        fixture.queue.store(3, Ordering::Relaxed);
        fixture.last_event.store(now_ms() - 5000, Ordering::Relaxed);
        fixture.ready.store(true, Ordering::Relaxed);

        let response = fixture.dispatch(ControlCall::Stats).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let value = data_of(&response);
        assert_eq!(value["data"]["phase"], "ready");
        assert_eq!(value["data"]["queue"], 3);
        let age = value["data"]["lastEventAge"].as_i64().unwrap();
        assert!((4..=6).contains(&age), "lastEventAge={age}");
        assert_eq!(value["data"]["topics"][0], "proj");
        assert_eq!(value["data"]["targets"][0]["topic"], "proj");
        assert_eq!(value["data"]["targets"][0]["session"], "ses_1");
        assert_eq!(value["data"]["asks"][0]["permission"], "per_1");
        assert_eq!(value["data"]["asks"][0]["code"], registered.code);
        assert_eq!(value["data"]["asks"][0]["session"], "ses_1");
        assert_eq!(value["data"]["forms"][0]["form"], "frm_1");
        assert_eq!(value["data"]["forms"][0]["title"], "Questions");
        assert_eq!(value["data"]["wakes"][0]["id"], wake.id);
        assert_eq!(value["data"]["wakes"][0]["service"], "svc-a");
        assert_eq!(value["data"]["frontAsleep"], false);
        fixture.front_asleep_flag.store(true, Ordering::Relaxed);
        let asleep = fixture.dispatch(ControlCall::Stats).await;
        assert_eq!(asleep.status, 200, "{}", asleep.body);
        assert_eq!(data_of(&asleep)["data"]["frontAsleep"], true);
    }

    #[tokio::test]
    async fn wake_poll_and_ack_round_trip() {
        let mut fixture = ControlFixture::new("wake");
        let wake = fixture.wakes.record(
            Some("svc-a".to_string()),
            None,
            Some("ses_1".to_string()),
            100,
        );
        let listed = fixture.dispatch(ControlCall::Wake).await;
        assert_eq!(listed.status, 200, "{}", listed.body);
        assert_eq!(data_of(&listed)["data"]["wakes"][0]["id"], wake.id);

        let unknown = fixture
            .dispatch(|reply| ControlCall::WakeAck {
                id: "wake-nope".to_string(),
                reply,
            })
            .await;
        assert_eq!(unknown.status, 404, "{}", unknown.body);

        let acked = fixture
            .dispatch(|reply| ControlCall::WakeAck {
                id: wake.id.clone(),
                reply,
            })
            .await;
        assert_eq!(acked.status, 200, "{}", acked.body);
        assert_eq!(data_of(&acked)["data"]["acked"], true);
        assert!(fixture.wakes.pending().is_empty());
    }

    #[tokio::test]
    async fn a_bridge_request_prompts_the_routed_session() {
        let mut fixture = ControlFixture::new("bridge-deliver");
        let envelope = bridge_envelope("a1b2c3d4e5f60718", "request", None, None);
        let response = fixture
            .dispatch(|reply| ControlCall::Bridge {
                body: bridge_body(&envelope),
                envelope: envelope.clone(),
                reply,
            })
            .await;
        assert_eq!(response.status, 200, "{}", response.body);
        assert_eq!(data_of(&response)["data"]["id"], "a1b2c3d4e5f60718");
        let prompt_text = {
            let prompts = fixture.adapter.prompts.lock().unwrap();
            assert_eq!(prompts.len(), 1);
            assert_eq!(prompts[0].0, "ses_1");
            prompts[0].1.clone()
        };
        let text: Value = serde_json::from_str(&prompt_text).expect("envelope json");
        assert_eq!(text["id"], "a1b2c3d4e5f60718");
        assert_eq!(text["bridge"], "bridge:mail");
        assert_eq!(text["args"]["folder"], "inbox");

        let child_envelope =
            bridge_envelope("b1b2c3d4e5f60718", "request", None, Some("ses_child"));
        let child = fixture
            .dispatch(|reply| ControlCall::Bridge {
                body: bridge_body(&child_envelope),
                envelope: child_envelope,
                reply,
            })
            .await;
        assert_eq!(child.status, 400, "{}", child.body);
        assert_eq!(fixture.adapter.prompts.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn bridge_queue_inbox_and_ack_round_trip() {
        let mut fixture = ControlFixture::new("bridge-queue");
        let request_id = "a1b2c3d4e5f60718";
        let first = bridge_envelope("b1b2c3d4e5f60718", "request", None, Some("ses_1"));
        let first_body = bridge_body(&first);
        let first_hash = ntfy_relay_control::types::compute_body_hash(first_body.as_bytes());
        let first_entry = crate::control_endpoint::BridgeInboxEntry {
            body_hash: first_hash.clone(),
            body: first_body,
            envelope: first,
        };
        let queued = fixture
            .dispatch(|reply| ControlCall::BridgeQueue {
                entry: first_entry.clone(),
                reply,
            })
            .await;
        assert_eq!(queued.status, 200, "{}", queued.body);
        assert_eq!(data_of(&queued)["data"]["id"], "b1b2c3d4e5f60718");
        assert!(fixture.adapter.prompts.lock().unwrap().is_empty());

        let duplicate = fixture
            .dispatch(|reply| ControlCall::BridgeQueue {
                entry: first_entry,
                reply,
            })
            .await;
        assert_eq!(duplicate.status, 409, "{}", duplicate.body);

        let response_env = bridge_envelope(
            "c1b2c3d4e5f60718",
            "response",
            Some(request_id),
            Some("ses_1"),
        );
        let queued_response = fixture
            .dispatch(|reply| ControlCall::BridgeQueue {
                entry: bridge_entry(response_env),
                reply,
            })
            .await;
        assert_eq!(queued_response.status, 200, "{}", queued_response.body);

        let listed = fixture.dispatch(ControlCall::BridgeInbox).await;
        assert_eq!(listed.status, 200, "{}", listed.body);
        let entries = data_of(&listed)["data"]["inbox"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["bodyHash"], first_hash);
        assert_eq!(entries[0]["body"]["id"], "b1b2c3d4e5f60718");
        assert!(entries[1]["bodyHash"]
            .as_str()
            .is_some_and(|value| { ntfy_relay_control::types::is_valid_body_hash(value) }));
        assert_eq!(entries[1]["body"]["kind"], "response");
        assert_eq!(entries[1]["body"]["reply"], request_id);

        let unknown = fixture
            .dispatch(|reply| ControlCall::BridgeAck {
                id: "d1b2c3d4e5f60718".to_string(),
                reply,
            })
            .await;
        assert_eq!(unknown.status, 404, "{}", unknown.body);

        let acked = fixture
            .dispatch(|reply| ControlCall::BridgeAck {
                id: "b1b2c3d4e5f60718".to_string(),
                reply,
            })
            .await;
        assert_eq!(acked.status, 200, "{}", acked.body);
        assert_eq!(data_of(&acked)["data"]["acked"], true);
        assert_eq!(fixture.bridge_inbox.pending().len(), 1);
    }

    struct FailingApi;

    #[async_trait::async_trait]
    impl Api for FailingApi {
        async fn projects(&self) -> Result<Vec<ntfy_relay_opencode::api::ProjectInfo>, ApiError> {
            Err(ApiError::with_status(500, "unavailable"))
        }

        async fn sessions(
            &self,
            _project_id: &str,
            _limit: usize,
        ) -> Result<Vec<ntfy_relay_opencode::api::SessionInfo>, ApiError> {
            unimplemented!()
        }

        async fn session(
            &self,
            _id: &str,
        ) -> Result<ntfy_relay_opencode::api::SessionInfo, ApiError> {
            unimplemented!()
        }

        async fn active_ids(&self) -> Result<Vec<String>, ApiError> {
            unimplemented!()
        }

        async fn messages(
            &self,
            _session_id: &str,
            _limit: usize,
            _cursor: Option<&str>,
        ) -> Result<ntfy_relay_opencode::api::MessagePage, ApiError> {
            unimplemented!()
        }

        async fn create_session(
            &self,
            _request: ntfy_relay_opencode::api::CreateSession<'_>,
        ) -> Result<ntfy_relay_opencode::api::SessionInfo, ApiError> {
            unimplemented!()
        }

        async fn prompt(
            &self,
            _session_id: &str,
            _text: &str,
            _delivery: ntfy_relay_opencode::api::Delivery,
            _files: &[ntfy_relay_opencode::api::PromptFile],
        ) -> Result<(), ApiError> {
            unimplemented!()
        }

        async fn permissions(
            &self,
            _session_id: &str,
        ) -> Result<Vec<ntfy_relay_opencode::api::PermissionInfo>, ApiError> {
            unimplemented!()
        }

        async fn reply_permission(
            &self,
            _session_id: &str,
            _permission_id: &str,
            _decision: ntfy_relay_opencode::api::ReplyDecision,
        ) -> Result<(), ApiError> {
            unimplemented!()
        }

        async fn cancel_form(
            &self,
            _session_id: &str,
            _form_id: &str,
            _message: &str,
        ) -> Result<(), ApiError> {
            unimplemented!()
        }
    }

    #[tokio::test]
    async fn a_removed_root_stops_routing_when_discovery_fails() {
        let dir = std::env::temp_dir().join(format!("ntfy-app-remove-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let kept_root = dir.join("roots/a");
        let gone_root = dir.join("roots/b");
        let kept = kept_root.join("proj");
        let gone = gone_root.join("other");
        fs::create_dir_all(&kept).unwrap();
        fs::create_dir_all(&gone).unwrap();

        let projects = build_project_map(
            &[
                ntfy_relay_opencode::api::ProjectInfo {
                    id: "p1".to_string(),
                    canonical: Some(kept.to_string_lossy().into_owned()),
                    time: Default::default(),
                },
                ntfy_relay_opencode::api::ProjectInfo {
                    id: "p2".to_string(),
                    canonical: Some(gone.to_string_lossy().into_owned()),
                    time: Default::default(),
                },
            ],
            &[kept_root.clone(), gone_root.clone()],
        );
        assert!(projects.get("proj").is_some());
        assert!(projects.get("other").is_some());
        let mut map = projects.clone();
        let owners = Arc::new(RwLock::new(projects.owners().clone()));
        let live_roots = Arc::new(RwLock::new(ProjectRoots::new(vec![
            kept_root.clone(),
            gone_root.clone(),
        ])));
        let (topics_tx, topics_rx) = watch::channel(projects.topics());
        let count = AtomicUsize::new(projects.len());
        let mut previous_keys = projects.topics();
        previous_keys.sort_unstable();
        let mut warning_signature = String::new();
        let mut detail_signature = String::new();

        let config_path = dir.join("ntfy-relay.json");
        let text = serde_json::json!({
            "ntfy": { "server": "http://127.0.0.1:8810" },
            "projectRoots": [kept_root.to_string_lossy(), gone_root.to_string_lossy()]
        })
        .to_string();
        fs::write(&config_path, text).unwrap();
        let home = dir.join("home");
        fs::create_dir_all(&home).unwrap();
        let mut config = ntfy_relay_core::config::load_config_from_text(
            &fs::read_to_string(&config_path).unwrap(),
            Some(&config_path),
            &home,
        )
        .unwrap();

        let log = logger(&dir);
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        apply_root_change(
            RootChange::Remove,
            gone_root.to_string_lossy().into_owned(),
            reply_tx,
            &FailingApi,
            &mut config,
            &config_path,
            &home,
            &log,
            &mut map,
            &owners,
            &live_roots,
            &topics_tx,
            &count,
            &mut previous_keys,
            &mut warning_signature,
            &mut detail_signature,
        )
        .await;

        let response = reply_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(response.status, 200, "roots={:?}", config.project_roots);
        assert!(map.get("proj").is_some());
        assert!(
            map.get("other").is_none(),
            "the removed topic stops routing before discovery answers"
        );
        assert!(!owners.read().unwrap().owns("other", &gone));
        assert_eq!(*topics_rx.borrow(), vec!["proj".to_string()]);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        log.flush();
        let text = fs::read_to_string(dir.join("relay.log")).unwrap_or_default();
        assert!(text.contains("discovery pending"), "{text}");
        assert!(!text.is_empty());
    }
}
