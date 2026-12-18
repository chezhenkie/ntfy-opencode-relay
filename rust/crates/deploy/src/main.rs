//! `ntfy-deploy apply|status|mode|init|profile`.
//!
//! Exit codes: 0 ok, 2 invalid config, 3 unhealthy, 4 platform command failed.

use std::path::PathBuf;
use std::sync::Arc;

use ntfy_relay_deploy::backend::{self, Backend};
use ntfy_relay_deploy::config::DeployConfig;
use ntfy_relay_deploy::deploy::{ApplyState, Deployer, HealthRetry, Report, TcpHealth};
use ntfy_relay_deploy::install::{self, InstallPaths};
use ntfy_relay_deploy::mode::{self, Choice};
use ntfy_relay_deploy::platform::Platform;
use ntfy_relay_deploy::status::{self, StatusReport};
use ntfy_relay_deploy::SystemRunner;

const USAGE: &str = "usage: ntfy-deploy apply [--config <path>] [--dry-run]\n       ntfy-deploy status [--config <path>]\n       ntfy-deploy mode [<profile|tailscale|nord|lan>] [--config <path>] [--dry-run]\n       ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url> [--config <path>]\n       ntfy-deploy profile list [--config <path>]\n       ntfy-deploy profile add --id <id> --kind <direct|proxy> [--interface <name>] [--url <url>] [--port <n>] [--target <addr>] [--config <path>]\n       ntfy-deploy profile remove <id> [--config <path>]\n       ntfy-deploy install [--no-autostart] [--migrate-native] [--dry-run]\n       ntfy-deploy remove [--dry-run]";
const CONFIG_FILE: &str = "ntfy-deploy.json";

fn main() {
    std::process::exit(dispatch());
}

fn dispatch() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        println!("{USAGE}");
        return 0;
    }
    if command == "install" || command == "remove" {
        return dispatch_install(command, &args[1..]);
    }
    if command == "init" {
        return dispatch_init(&args[1..]);
    }
    if command == "profile" {
        return dispatch_profile(&args[1..]);
    }
    if command != "apply" && command != "status" && command != "mode" {
        eprintln!("{USAGE}");
        return 2;
    }
    let mut config_path: Option<PathBuf> = None;
    let mut dry_run = false;
    let mut target: Option<String> = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                match args.get(index) {
                    Some(value) if !value.is_empty() => {
                        config_path = Some(PathBuf::from(value));
                    }
                    _ => {
                        eprintln!("--config needs a path");
                        return 2;
                    }
                }
            }
            "--dry-run" if command == "apply" || command == "mode" => dry_run = true,
            other => {
                let positional = command == "mode" && target.is_none() && !other.starts_with('-');
                if positional {
                    target = Some(other.to_string());
                } else {
                    eprintln!("unknown argument: {other}");
                    eprintln!("{USAGE}");
                    return 2;
                }
            }
        }
        index += 1;
    }
    let path = match config_path {
        Some(path) => path,
        None => match default_config_path() {
            Ok(path) => path,
            Err(message) => {
                eprintln!("FAIL {message}");
                return 2;
            }
        },
    };
    let config = match DeployConfig::load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("FAIL {error}");
            note_old_shape(&path);
            return 2;
        }
    };
    let backend = match backend::detect(install_root().as_deref()) {
        Ok(backend) => backend,
        Err(error) => {
            eprintln!("FAIL {error}");
            return 2;
        }
    };
    let deployer = Deployer::new(
        Arc::new(SystemRunner),
        Arc::new(TcpHealth::new()),
        Platform::current(),
        backend,
        HealthRetry::default(),
    );
    if command == "apply" {
        match deployer.apply(&config, dry_run) {
            Ok(report) => {
                print_report(&report);
                0
            }
            Err(error) => {
                eprintln!("FAIL {error}");
                error.exit_code()
            }
        }
    } else if command == "mode" {
        run_mode(&deployer, &config, &path, dry_run, target.as_deref())
    } else {
        match status::gather(
            &SystemRunner,
            &TcpHealth::new(),
            Platform::current(),
            &config,
            backend,
        ) {
            Ok(report) => {
                let code = if report.ok { 0 } else { 3 };
                print_status(&report);
                code
            }
            Err(error) => {
                eprintln!("FAIL {error}");
                error.exit_code()
            }
        }
    }
}

/// `init`: write the first record from the two values that have no default.
/// The relay and the container are untouched. A file in the retired 0.7.4
/// shape is migrated once; a valid record is refused.
fn dispatch_init(args: &[String]) -> i32 {
    let mut mode_name: Option<String> = None;
    let mut base_url: Option<String> = None;
    let mut config_path: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--mode" => {
                index += 1;
                match args.get(index) {
                    Some(value) if !value.is_empty() => mode_name = Some(value.clone()),
                    _ => {
                        eprintln!("--mode needs tailscale, nord, or lan");
                        return 2;
                    }
                }
            }
            "--base-url" => {
                index += 1;
                match args.get(index) {
                    Some(value) if !value.is_empty() => base_url = Some(value.clone()),
                    _ => {
                        eprintln!("--base-url needs a URL");
                        return 2;
                    }
                }
            }
            "--config" => {
                index += 1;
                match args.get(index) {
                    Some(value) if !value.is_empty() => config_path = Some(PathBuf::from(value)),
                    _ => {
                        eprintln!("--config needs a path");
                        return 2;
                    }
                }
            }
            other => {
                eprintln!("unknown argument: {other}");
                eprintln!("{USAGE}");
                return 2;
            }
        }
        index += 1;
    }
    let Some(mode_name) = mode_name else {
        eprintln!("init needs --mode tailscale|nord|lan");
        return 2;
    };
    let Some(base_url) = base_url else {
        eprintln!("init needs --base-url <url>");
        return 2;
    };
    let path = match config_path {
        Some(path) => path,
        None => match default_config_path() {
            Ok(path) => path,
            Err(message) => {
                eprintln!("FAIL {message}");
                return 2;
            }
        },
    };
    let target = front_target();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            if DeployConfig::parse_text(&text).is_ok() {
                eprintln!("FAIL config: {} already exists", path.display());
                return 2;
            }
            let migrated = match mode::migrate_text(&text, &mode_name, &base_url, target) {
                Ok(config) => config,
                Err(error) => {
                    eprintln!("FAIL {error}");
                    return 2;
                }
            };
            if let Err(error) = mode::write_config(&path, &migrated) {
                eprintln!("FAIL {error}");
                return 2;
            }
            println!("config migrated: {}", path.display());
            println!("next: ntfy-deploy apply");
            0
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let config = match mode::initial(&mode_name, &base_url, target) {
                Ok(config) => config,
                Err(error) => {
                    eprintln!("FAIL {error}");
                    return 2;
                }
            };
            if let Err(error) = mode::write_new_config(&path, &config) {
                eprintln!("FAIL {error}");
                return 2;
            }
            println!("config written: {}", path.display());
            println!("next: ntfy-deploy apply");
            0
        }
        Err(error) => {
            eprintln!("FAIL config: cannot read {}: {error}", path.display());
            2
        }
    }
}

fn dispatch_profile(args: &[String]) -> i32 {
    let Some(action) = args.first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mut config_path: Option<PathBuf> = None;
    let mut id: Option<String> = None;
    let mut kind: Option<String> = None;
    let mut interface: Option<String> = None;
    let mut url: Option<String> = None;
    let mut port: Option<u16> = None;
    let mut target: Option<String> = None;
    let mut positional: Option<String> = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                match args.get(index) {
                    Some(value) if !value.is_empty() => config_path = Some(PathBuf::from(value)),
                    _ => {
                        eprintln!("--config needs a path");
                        return 2;
                    }
                }
            }
            "--id" => {
                index += 1;
                id = args.get(index).cloned();
            }
            "--kind" => {
                index += 1;
                kind = args.get(index).cloned();
            }
            "--interface" => {
                index += 1;
                interface = args.get(index).cloned();
            }
            "--url" => {
                index += 1;
                url = args.get(index).cloned();
            }
            "--port" => {
                index += 1;
                port = args.get(index).and_then(|value| value.parse().ok());
                if port.is_none() {
                    eprintln!("--port needs a number");
                    return 2;
                }
            }
            "--target" => {
                index += 1;
                target = args.get(index).cloned();
            }
            other if action == "remove" && positional.is_none() && !other.starts_with('-') => {
                positional = Some(other.to_string());
            }
            other => {
                eprintln!("unknown argument: {other}");
                eprintln!("{USAGE}");
                return 2;
            }
        }
        index += 1;
    }
    let path = match config_path {
        Some(path) => path,
        None => match default_config_path() {
            Ok(path) => path,
            Err(message) => {
                eprintln!("FAIL {message}");
                return 2;
            }
        },
    };
    let mut config = match DeployConfig::load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("FAIL {error}");
            note_old_shape(&path);
            return 2;
        }
    };
    let next = match action.as_str() {
        "list" => {
            for profile in &config.network.profiles {
                println!(
                    "{:<12} {:<7} {}",
                    profile.id(),
                    profile.kind(),
                    profile_detail(profile)
                );
            }
            return 0;
        }
        "add" => {
            let Some(id) = id.as_deref() else {
                eprintln!("profile add needs --id");
                return 2;
            };
            let Some(kind) = kind.as_deref() else {
                eprintln!("profile add needs --kind direct|proxy");
                return 2;
            };
            let mut target = match target.as_deref() {
                Some(value) => match value.parse() {
                    Ok(target) => Some(target),
                    Err(_) => {
                        eprintln!("--target needs an address with a port");
                        return 2;
                    }
                },
                None => None,
            };
            if kind == "proxy" && target.is_none() {
                target = Some(front_target());
            }
            match mode::add_profile(
                &config,
                id,
                kind,
                interface.as_deref(),
                url.as_deref(),
                port,
                target,
            ) {
                Ok(next) => next,
                Err(error) => {
                    eprintln!("FAIL {error}");
                    return 2;
                }
            }
        }
        "remove" => {
            let Some(id) = positional.as_deref().or(id.as_deref()) else {
                eprintln!("profile remove needs a profile id");
                return 2;
            };
            match mode::remove_profile(&config, id) {
                Ok(next) => next,
                Err(error) => {
                    eprintln!("FAIL {error}");
                    return 2;
                }
            }
        }
        other => {
            eprintln!("unknown profile action: {other}");
            eprintln!("{USAGE}");
            return 2;
        }
    };
    if let Err(error) = mode::write_config(&path, &next) {
        eprintln!("FAIL {error}");
        return 2;
    }
    config = next;
    println!("config written: {}", path.display());
    for profile in &config.network.profiles {
        println!(
            "{:<12} {:<7} {}",
            profile.id(),
            profile.kind(),
            profile_detail(profile)
        );
    }
    0
}

fn note_old_shape(path: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    if text.contains("\"mode\"") && text.contains("\"baseUrl\"") {
        eprintln!(
            "note: this is the 0.7.4 shape; run ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url> to migrate"
        );
    }
}

fn profile_detail(profile: &ntfy_relay_native::network::Profile) -> String {
    match profile {
        ntfy_relay_native::network::Profile::Direct {
            interface, port, ..
        } => format!("{interface}:{port}"),
        ntfy_relay_native::network::Profile::Proxy { url, target, .. } => {
            format!("{url} -> {target}")
        }
    }
}

/// The loopback address a proxy forwarder targets. A native root names it in
/// `ntfy-relay.json`; a container root defaults to the shipped port.
fn front_target() -> std::net::SocketAddr {
    backend::detect(install_root().as_deref())
        .ok()
        .and_then(|backend| backend.front())
        .unwrap_or_else(|| {
            let addr = if cfg!(windows) {
                format!("[::1]:{}", mode::DEFAULT_PORT)
            } else {
                format!("127.0.0.1:{}", mode::DEFAULT_PORT)
            };
            addr.parse().unwrap()
        })
}

/// `install` and `remove`: no deploy config is read or written.
fn dispatch_install(command: &str, args: &[String]) -> i32 {
    let mut dry_run = false;
    let mut managed = false;
    let mut migrate = false;
    for arg in args {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--no-autostart" if command == "install" => managed = true,
            "--migrate-native" if command == "install" => migrate = true,
            other => {
                eprintln!("unknown argument: {other}");
                eprintln!("{USAGE}");
                return 2;
            }
        }
    }
    let platform = Platform::current();
    let paths = match install_paths(platform) {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("FAIL {message}");
            return 2;
        }
    };
    let outcome = match command {
        "install" if migrate => {
            install::install_migrating(&SystemRunner, platform, &paths, managed, dry_run)
        }
        "install" if managed => install::install_managed(&SystemRunner, platform, &paths, dry_run),
        "install" => install::install(&SystemRunner, platform, &paths, dry_run),
        _ => install::remove(&SystemRunner, platform, &paths, dry_run),
    };
    match outcome {
        Ok(report) => {
            for line in report.lines {
                println!("{line}");
            }
            0
        }
        Err(error) => {
            eprintln!("FAIL {error}");
            error.exit_code()
        }
    }
}

/// The install root is the override or the platform default, never the folder
/// that happens to hold the installer: install copies a release into place.
fn install_paths(platform: Platform) -> Result<InstallPaths, String> {
    let root = install::default_root(
        platform,
        std::env::var_os("NTFY_RELAY_HOME").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
    .ok_or_else(|| "cannot determine the install root".to_string())?;
    let source = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .ok_or_else(|| "cannot determine the release folder".to_string())?;
    let unit_dir = if platform == Platform::Linux {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(|home| PathBuf::from(home).join(".config"))
            });
        config.map(|base| base.join("systemd").join("user"))
    } else {
        None
    };
    Ok(InstallPaths {
        root,
        source,
        unit_dir,
        user_base: install::per_user_base(platform),
    })
}

/// `NTFY_RELAY_HOME` for tests and staging, else the directory that holds the
/// running binary. No home-directory fallback.
fn install_root() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("NTFY_RELAY_HOME") {
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
}

fn default_config_path() -> Result<PathBuf, String> {
    install_root()
        .map(|root| root.join(CONFIG_FILE))
        .ok_or_else(|| "cannot determine the install root".to_string())
}

/// `mode`: select a profile, write `active`, and wait for the phone-facing
/// health answer. The relay edge rebinds within a second; no host state and no
/// elevation are involved.
fn run_mode(
    deployer: &Deployer,
    current: &DeployConfig,
    path: &std::path::Path,
    dry_run: bool,
    target: Option<&str>,
) -> i32 {
    let choices = mode::menu(current);
    if choices.is_empty() {
        eprintln!("FAIL no profile in the record; add one with ntfy-deploy profile add");
        return 2;
    }
    let choice = match target {
        Some(name) => match mode::resolve_name(current, name) {
            Some(profile) => Choice {
                id: profile.id().to_string(),
                kind: profile.kind(),
                detail: profile_detail(profile),
                state: String::new(),
            },
            None => {
                let names: Vec<&str> = choices.iter().map(|choice| choice.id.as_str()).collect();
                eprintln!(
                    "FAIL {name} is not a profile; profiles: {}",
                    names.join(", ")
                );
                return 2;
            }
        },
        None => match select(&choices) {
            Ok(Some(choice)) => choice,
            Ok(None) => {
                println!("cancelled");
                return 0;
            }
            Err(message) => {
                eprintln!("FAIL {message}");
                return 2;
            }
        },
    };

    let mut next = current.clone();
    next.network.active = choice.id.clone();
    if let Err(error) = next.validate() {
        eprintln!("FAIL {error}");
        return 2;
    }
    if dry_run {
        println!("config: {}", path.display());
        println!("{}", next.to_json().unwrap_or_default());
        match deployer.apply(&next, true) {
            Ok(report) => {
                print_report(&report);
                0
            }
            Err(error) => {
                eprintln!("FAIL {error}");
                error.exit_code()
            }
        }
    } else {
        if let Err(error) = mode::write_config(path, &next) {
            eprintln!("FAIL {error}");
            return 2;
        }
        println!("config written: {}", path.display());
        match deployer.apply(&next, false) {
            Ok(report) => {
                print_report(&report);
                match report.summary.url.as_deref() {
                    Some(url) => println!("phone server URL: {url}"),
                    None => println!(
                        "phone server URL: none; {} has no current address",
                        report.summary.interface.as_deref().unwrap_or("the profile")
                    ),
                }
                println!("set this URL in the app if it changed; the token stays the same.");
                0
            }
            Err(error) => {
                eprintln!("FAIL {error}");
                error.exit_code()
            }
        }
    }
}

fn select(choices: &[Choice]) -> Result<Option<Choice>, String> {
    println!("available profiles:");
    for (index, choice) in choices.iter().enumerate() {
        println!("{}", choice.line(index + 1));
    }
    println!();
    println!("select 1-{} or press Enter to cancel:", choices.len());
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return Ok(None);
    }
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    match line.parse::<usize>() {
        Ok(number) if (1..=choices.len()).contains(&number) => {
            Ok(Some(choices[number - 1].clone()))
        }
        _ => Err(format!("invalid selection: {line}")),
    }
}

fn print_report(report: &Report) {
    let summary = &report.summary;
    println!("profile: {} ({})", summary.profile, summary.kind);
    match summary.url.as_deref() {
        Some(url) => println!("url: {url}"),
        None => println!("url: none"),
    }
    println!("platform: {}", summary.platform.as_str());
    match summary.backend {
        Backend::Container => {
            println!("backend: container");
            println!("container: {} ({})", summary.container, summary.image);
            println!("publish: {}", summary.publish);
            println!("env: {} {}", summary.env[0], summary.env[1]);
        }
        Backend::Native { .. } => {
            println!("backend: native");
            if let Some(interface) = &summary.interface {
                println!("interface: {interface}");
                for address in &summary.addresses {
                    println!("address: {address}");
                }
            }
            if let Some(target) = summary.target {
                println!("forwarder: {target}");
            }
        }
    }
    if report.dry_run {
        println!("dry-run: no changes");
        for line in &report.commands {
            println!("{line}");
        }
        return;
    }
    match report.state {
        ApplyState::Routed => println!("route: applied"),
        ApplyState::Reused => println!("container state: reused"),
        ApplyState::Recreated => println!("container state: recreated"),
        ApplyState::Planned => println!("container state: planned"),
    }
    if let Some(code) = report.health {
        if report.asleep {
            println!("health: {code} (asleep)");
        } else {
            println!("health: {code}");
        }
    }
    for note in &report.notes {
        println!("note: {note}");
    }
    for warning in &report.warning {
        println!("warning: {warning}");
    }
    for command in &report.commands {
        println!("changed: {command}");
    }
    println!("result: applied");
}

fn print_status(report: &StatusReport) {
    let summary = &report.summary;
    println!("profile: {} ({})", summary.profile, summary.kind);
    match summary.url.as_deref() {
        Some(url) => println!("url: {url}"),
        None => println!("url: none"),
    }
    println!("platform: {}", summary.platform.as_str());
    match summary.backend {
        Backend::Container => {
            println!("backend: container");
            match report.container.as_ref() {
                Some(container) => match container.image() {
                    Some(image) => println!("container: {} ({image})", container.label()),
                    None => println!("container: {}", container.label()),
                },
                None => println!("container: absent"),
            }
            println!("publish: {}", summary.publish);
        }
        Backend::Native { .. } => {
            println!("backend: native");
            if let Some(interface) = &summary.interface {
                println!("interface: {interface}");
            }
        }
    }
    match report.health {
        Some(code) if report.asleep => println!("health: {code} (asleep)"),
        Some(code) => println!("health: {code}"),
        None => println!("health: unreachable"),
    }
    for line in &report.listeners {
        println!("listener: {line}");
    }
    if let Some(line) = report.forwarder.line() {
        println!("{line}");
    }
    for note in &report.notes {
        println!("note: {note}");
    }
    println!("status: {}", if report.ok { "ok" } else { "unhealthy" });
}
