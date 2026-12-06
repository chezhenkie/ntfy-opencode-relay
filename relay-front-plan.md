# Relay front plan

Status: 2026-12-05. This replaces the front parts of the deleted `edge-crate-plan.md`. The backend is native ntfy; the container, Podman machine, Docker backend, deploy and milestone sections are gone.

Built so far: `rust/crates/native` holds the pin (`ntfy-pin.json`), the archive and binary verification, the install-from-release path, the child supervisor, the server-config renderer, the front listener and the idle clock. Each release archive carries the upstream archive under `native/`; `ntfy-deploy install` places the binary. `ntfy-relay` starts the child when `ntfy.native` is present, proxies through the front when `front` is present, wakes on a publish, and stops the child after `idleMinutes`. `ntfy-auth` takes a `native` backend that runs the pinned binary with `NTFY_CONFIG_FILE`, starts the server once when `auth.db` is missing, and writes the token on the relay host. The install template that enables native is built for 0.6.15: `install.rs:60-73` writes the native relay and auth configs, `:254-267` is the `--migrate-native` entry, and `:317-330` keeps an existing config or writes the default.

## Shape

- The relay is the front and sleeper. It holds `[::1]:8810`; native ntfy binds `127.0.0.1:8811`; the relay owns the ntfy child and proxies to it.
- The phone and MCP use 8810. The relay's own client uses 8811 directly. The Manager sees the relay as the single ntfy service and starts only the relay.
- The front is a library inside `ntfy-relay.exe`; no new binary.

## Native backend

- ntfy runs from the pinned upstream Go binary. No container, image, volume, Podman machine or Docker backend.
- The relay owns the ntfy child: start, stop, restart and health. The Manager starts only the relay; the separate ntfy definition, start order and apply/status gate are gone.
- No extra logon tasks: the Manager is the startup task on this host, the relay standalone; ntfy is always a child.
- OpenCode stays a Manager child for now.
- Security: ntfy runs as the user; accepted on the private mesh. The container credential boundary is given up; a lost phone means rotating the phone-related tokens.
- Migration from the live container: stop it, install native ntfy, recreate auth, update the token, remove the image, volume and machine. Built for 0.6.15 as `install --migrate-native` (`install.rs:254-267` and `:317-330`); the live root moved on 2026-12-05 and the old image, volume and machine are removed.

## Transport

The front is a byte proxy while ntfy is up. It streams request and response bodies without buffering, forwards the WebSocket upgrade in both directions unchanged, keeps SSE responses unbuffered, and passes attachment bodies of at least the ntfy defaults. It rewrites nothing ntfy reads: method, path, headers, body and status pass through, with only hop-by-hop headers handled as HTTP requires.

## State and readiness

Three states: asleep, waking, awake. Asleep means ntfy is down and nothing is upstream. Waking means one caller holds the wake lock and the start is in progress; other callers wait on the same wake. Awake means the health on 8811 answers 200.

Readiness has two signals: `front` means the listener is bound and answers; `subscribed` means the control topic or a project topic accepted. While asleep the front is up and the subscription absent by design, so the relay reports no subscription fault. The Manager applies the heartbeat gate only while awake.

Activity resets the idle clock: any phone request that reaches the front, and any publish the relay performs. A health probe or keepalive is not activity. While asleep the front answers `/v1/health` with 503 and `"healthy":false`. Subscription traffic while asleep gets 503 with `Retry-After: 30` and never wakes.

## Phone posts while asleep

The first real request on 8810 triggers the wake path. The front authenticates it, tells the Manager, and holds it while the Manager starts the missing services in order: ntfy, then OpenCode when the request is a prompt. The relay is already up. It forwards when the 8811 health answers and, for a prompt, OpenCode is ready, and returns ntfy's response unchanged.

Past the cap the answer is 503 with `Retry-After: 30`. The cap is set below the phone's own POST timeout where the client allows it. The Manager may refuse the wake or instruct the relay to hold, forward or reject; the relay follows. The spool is not used for held posts; spooling would duplicate ntfy's delivery path and hide failures. It stays a fallback only if the phone is shown to ignore 503.

## Control topic

The relay carries a dedicated control topic outside `projectRoots`. The front handles it locally while ntfy is down; when ntfy is up the relay subscribes to it. `/wake`, `/status` and `/sleep` are relay-level. A project publish wakes and is held; a relay-topic message is handled locally unless it is `/wake`.

## Auth and exposure

A request that can start ntfy presents the relay token. Unauthenticated requests get 401 and change no state, so a peer on the mesh cannot use the port as a wake amplifier. Token comparison is constant time. A wake rate limit applies per client, with a small allowance for retries.

## TTL

TTL is a setting: minutes, 0 = never, default 35. The Manager owns it in managed mode; standalone, the relay owns it through deploy config, a flag or the TUI. A wake starts a process, not a machine. The native replacement for the old hands-off, container and full modes is open.

## Tests

Unit tests cover routing, token checks, hop-by-hop headers, the idle clock, the wake lock and the mode rules. Transport tests run a fake upstream that streams SSE, upgrades a WebSocket and echoes a large body, and assert byte equality and no buffering delay. Control tests run a fake Manager: event up, decision down, hold, forward, 503 past the cap, and a refused wake. Integration tests run the native ntfy on 8811 with the front on 8810. Fault tests cover a wake that fails, an upstream that dies mid-stream, a phone that disconnects during the hold, and a second request during a wake.

## Open

- The phone WebSocket retries at 5, 10, 15, 20, 30, 45, 60 and 120 seconds, then every 120, reset by a successful open; it ignores `Retry-After`. Publish-only stays the first version.
- Relay control topic name and command set.
- Poll interval and change thresholds for the ntfy and OpenCode report.
- Native TTL and the standalone modes.
- OpenCode start on every wake or prompts only.
- Control verbs and whether the Manager sees content or metadata.
