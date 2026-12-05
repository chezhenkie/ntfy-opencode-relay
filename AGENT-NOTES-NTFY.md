# Relay deployment shapes: standalone and bridge-managed

Status: accepted relay-side decision record, 2026-11-28; implemented and released as 0.6.14 on 2026-11-28. The bridge's normative spec and service control contract, and the web-container decision record, carry the other sides of the agreement; the bridge agent note remains raw input. The five relay changes and the docs landed in one patch, and `v0.6.14` carries three targets and the image. This record stays at the repository root as `AGENT-NOTES-NTFY.md` as the shared reference for the bridge, web-container and overall-project agents; no folding is planned. Revised 2026-12-05: the native backend, the front and the native route are built and live on this host; the bridge controller and the OpenCode child start are not. In bridge mode the relay is the sleeper front and the bridge is the only startup process; standalone, the relay remains the startup task and owns the ntfy child on a native root or the container in the container shape. See `relay-front-plan.md`, `docs/bridge-relay-relation.md` and the bridge `RELAY-SLEEPER.md`.

## Scope

The relay has one binary and one install root in two deployment shapes: standalone, under its own autostart and watchdog, and bridge-managed, as a direct child of the bridge. Both shapes are permanent. Standalone is not a migration step, and the managed shape does not retire the tasks or units. The bridge and the sleeper above it are not relay components. This document records the relay side, the interface the bridge uses, and the changes the relay must make to support the managed shape.

## Terms

- Standalone: the OS autostart starts the relay through `ensure`; the relay is the startup task and owns the container, with the mode selecting hands-off, container or full. The two Windows tasks or the three Linux user units are present.
- Managed: the bridge owns start and stop and runs `run` as a direct child; no relay autostart is present, and the root carries the managed marker.
- Bridge: the environment supervisor above the relay. It owns process start, stop, restart and the start order of the host services.
- Sleeper: the relay in its resident front role. It holds `[::1]:8810`, answers a phone request while the machine, container and OpenCode are down, and asks the bridge to start them. It does not start the bridge.
- Observe surface: `ntfy-relay status`, the lock, the state file, the log and the config. It excludes the token file and the loopback control endpoint.

## Accepted decisions

### D1. One binary, two shapes

`ntfy-relay` keeps `run|mcp|ensure|status`. The binary, root, config, lock, token path and status surface are identical in both shapes. The shape is install state, not a runtime mode. Both shapes stay supported in the code; only the install root selects one.

### D2. Hybrid relation: lifecycle to the bridge, state to the relay

In bridged mode, the bridge is the lifecycle owner of every host service and container. It starts `run` for the relay, starts the container, stops the relay through the declared CLI, and uses job or cgroup termination as the backstop. State flows from the relay to the bridge: `status`, the lock, the state file, the log and the config. The bridge never calls `/v1/*`, never opens the token file, and takes no part in the alpha lease. In bridge mode the relay daemon never starts or stops the ntfy container; the bridge does. Standalone, the relay's power module owns the container lifecycle per its mode. This is the hybrid: the bridge supervises, the relay reports.

### D3. Readiness has two signals

- Startup ownership: the child is alive and the lock `pid` and `exe` match the child. The lock `started` is a secondary check with a 30 second tolerance; it is written at lock acquisition, after process start. A pid alone is not evidence.
- Dependent readiness: `phase=ready`, set on the first accepted subscription or immediately for an empty topic list. It is not reset on a disconnect.
- Health: heartbeat age below `staleAfterMs`. The default is 660000 ms, with 10 minutes as the floor. Derive it from `logging.heartbeatMinutes` when the config path is declared; otherwise keep the default and require a definition update when the interval changes.
- `starting` is a wait state: missing token, or no subscription yet. The bridge reports it and applies its ready timeout. It does not restart before the timeout, and it does not treat the absent heartbeat as a failure.
- A dropped SSE is the relay supervisor's concern. The bridge does not judge subscription state from `lastEventAge`.

### D4. Stop goes through the CLI

`ntfy-admin stop` is the declared stop command; the relay binary has no stop subcommand. Admin posts `/v1/stop` and waits 15 seconds for the pid. The bridge uses a 20 second timeout, then terminates its job object or cgroup. Exit 0 is clean; exit 1 means still running after the budget, so the bridge terminates the group and records forced; exit 3 is no running relay (missing or stale endpoint), where the bridge does not kill a pid from the file, waits the grace, terminates the group it owns and records forced. The bridge may read the endpoint file's pid and presence, never its token, to distinguish a missing endpoint from a dead pid or an auth refusal; it never targets a pid from the file unless it is its own child. Admin never reads the ntfy token. A stop may lose the in-flight push or repeat one after restart; the relay does not drain the outbound queue on shutdown, and the lost or doubled push is accepted.

### D5. Install selects the shape

`ntfy-deploy install --no-autostart` places binaries and missing configs, removes both Windows tasks and the VBS, or the three Linux units, writes the marker, stops a live relay, skips the start, and reports `autostart: removed` and `relay: not started, managed`. Plain `install` deletes the marker, restores autostart, and keeps the current stop and start. `remove` is unchanged.

The marker is `<root>\ntfy-relay-managed.json`, version 1, `{"version":1,"mode":"managed","by":"bridge"}`, with no pid and no token. The marker is the relay's local autostart state; `ensure` reads it, and the bridge does not. The bridge reads its own definition and the shared observe surface (status, lock, state, log, config).

### D6. Ensure on a managed root

With the marker present, `ensure` prints `managed`, exits 0, and starts or stops nothing. Without it, the current values remain: `disabled`, `running`, `starting`, `started`.

### D7. A managed start is `run`

The bridge runs `<root>\ntfy-relay.exe run` directly with null handles and never `ensure`. The relay owns its log. Before 0.6.14, `run` exited 0 when another relay held the lock, after logging `relay already running with pid N`; exit 4 now makes the classification direct, and the bridge's foreign relay rule can still read the lock.

### D8. Handoff and orphans

No adoption. A live relay the bridge did not start is reported `foreign relay pid=N`; the bridge holds, does not retry and does not kill it. On Windows the job object dies with the bridge. On Linux the cgroup survives and the next bridge kills its own groups by recorded ownership. A standalone relay outside the cgroup is foreign and stays with the operator.

The handoff is a planned stop, `install --no-autostart`, then the bridge start. The bridge record wins for ownership; the marker is the relay's local autostart state. If the two disagree, report the mismatch and run the install with the matching mode before starting.

### D9. The ntfy container has one owner per shape

The ntfy container has one owner per shape. Standalone, the relay is the startup task and owns the container; the mode selects hands-off, container or full, and the relay's power module performs the start and stop (not yet built). In bridge mode, the bridge owns it: it starts the Podman machine, runs `ntfy-deploy apply` to create or reconcile the container, probes `ntfy-deploy status`, and stops it with `podman stop <name>` last on environment shutdown. The relay daemon never starts or stops the container in bridge mode; its status rows are observations, not the ownership signal. The definition and hardening stay in the relay project. The bridge contract records these commands; the earlier observed recommendation is superseded by this owner decision. Revised 2026-12-04: standalone ownership moves to the relay's power module; the absolute daemon rule now applies to bridge mode only.

### D10. OpenCode is a soft dependency

The relay reads `~/.local/state/opencode/service.json`; in that path it checks the parse and that the pid is alive. With `opencode.baseUrl` set, it reads the password from `~/.config/opencode/service.json`. A missing or stale registration logs one WARN, starts degraded, and reloads when OpenCode appears. The bridge gates the relay on the container only. It reports the relay state and, if it has its own probe, a separate dependency row. It does not hold the relay for the registration.

### D11. Status is a snapshot

`status` is a read-only report: `config`, `lock`, `state`, `log`, then twelve rows. Row failures leave the exit code at 0 and an unreadable config exits 1. It has no version. The command's own bounds are an 8 second health GET and 10 seconds per platform command, so the bridge's declared timeout must be larger than 8 seconds; 30 seconds covers a degraded host. The bridge does not use it in the supervisor loop; it reads the lock, phase and heartbeat for readiness, and runs `status` off the loop on a slower timer with the declared timeout, cached for display. The rows are observations and issue no dependency verdict.

### D12. MCP stays with OpenCode

`ntfy-relay mcp` remains a stdio server spawned per directory by OpenCode. It is not a bridge child, and no lifecycle changes.

### D13. A held lock exits 4

`run` exits 4 when another relay holds the lock, after logging `relay already running with pid N`. The bridge classifies the exit as a foreign relay and does not retry or kill. The distinct code makes the classification exact for any supervisor.

### D14. Deploy status checks the health body

`ntfy-deploy status` requires HTTP 200 and `"healthy":true` in the `/v1/health` body on a container root. ntfy's health contract counts a 200 with `healthy:false` as unhealthy; the container healthcheck and the relay status already require the body. This landed in 0.6.14. A native root also accepts the front's 503 with `"healthy":false`, which is the relay holding ntfy asleep. The bridge uses the exit code as its single container gate.

## Interface facts

- Lock: `<state stem>.lock`; with the default state file it is `<root>\ntfy-relay-state.lock`. JSON `pid`, `started`, `phase`, `exe`. `started` is `YYYY-MM-DDTHH:MM:SS.mmmZ` in UTC, millisecond precision, written at lock acquisition.
- Heartbeat: `heartbeat topics=<n> lastEventAge=<seconds> queue=<n>`, every `logging.heartbeatMinutes` (integer 1 to 1440, default 5). The first line appears one interval after start; `lastEventAge=-1` before the first event; a relay waiting for its token writes none.
- Status order: `config <path> ok`; `lock <path> pid=<n> alive|dead phase=<phase>`; `state targets=<n> pending=<n> topics=<n>`; `log <last non-empty line>`; then `podman-binary`, `podman-machine`, `container-present`, `container-health`, `native`, `front`, `tailscale-serve`, `loopback-portproxy`, `relay-root-clean`, `https-health`, `elevated`, `acl`. On a native root the container rows are SKIP, `native` names the pinned binary and idle window, `front` names the listener and upstream, the Tailscale and portproxy rows use the front port, and an asleep front passes the health row.
- Stop: `ntfy-admin stop`, internal wait 15 seconds, exit 0 stopped, 1 still running or failed, 2 usage, 3 no running relay. Exit 4 belongs to the mode path.
- Marker: `<root>\ntfy-relay-managed.json`, version 1, mode `managed`, by `bridge`; read by `ensure`, not by the bridge.
- Endpoint: `<root>\ntfy-relay-endpoint.json`, `pid`, `port`, `token`, bound at `127.0.0.1:0`; one request per connection, 8 KiB head, 16 KiB body.
- Config: `<root>\ntfy-relay.json`; `stateFile`, `logging.heartbeatMinutes`, and `ntfy.tokenFile` are relevant to observe. The token path is opaque to the bridge.

## Bridge operations

- Container stop: on environment shutdown the bridge runs `podman stop <name>`. The name is `container.name` in `ntfy-deploy.json`, default `ntfy`. No `ntfy-deploy stop` is added. The `ntfy-cache` volume persists, so cached messages survive the stop.
- Container health: `ntfy-deploy status` is the gate. Exit 0 when the container runs, `/v1/health` answers 200 with `"healthy":true`, and the rules the mode requires are present; exit 3 when unhealthy; exit 2 when the deploy config is missing or invalid; exit 4 when a platform command fails. The output is plain text ending in `status: ok` or `status: unhealthy`; there is no JSON. The body check is D14 and landed in 0.6.14.
- Container start: `ntfy-deploy apply` is safe on a healthy matching container. It reports `container state: reused` and recreates nothing. A stopped or unhealthy container is stopped, removed and run again, then health is awaited for up to about 90 seconds; a health failure exits 3. The `ntfy-cache` volume persists across the recreate. Apply does not start the Podman machine, so the bridge runs `podman machine start` and waits for `podman info` first. A missing Windows portproxy rule needs elevation; an existing rule does not. The binary is `<root>\ntfy-deploy.exe` on Windows and `<root>/ntfy-deploy` on Linux; pass `--config <root>\ntfy-deploy.json` when the bridge does not set `NTFY_RELAY_HOME`.
- Contract name: the bridge contract is `docs/service-control-contract.md`, renamed from `docs/proxy-control-contract.md`. The ntfy project has no file references to the old name; relay docs and this record use the new name.
- Definitions: `ntfy-deploy install` writes `<root>/bridge/relay.json` and `<root>/bridge/ntfy-container.json` with absolute paths and prints the directory. It never edits the bridge config. The bridge loads each file by `id`; `foton-bridge definitions add <path>` registers a directory once the command ships, and the operator edits the `definitions` array by hand until then.

## Bridge responsibilities accepted

- Start order in the container shape: Podman machine on Windows, container health, OpenCode when available, relay last. A native root starts the relay first; the relay starts its ntfy child, and OpenCode is a separate managed child.
- `run` as a direct child with null handles, no capture, never `ensure`.
- Readiness split: ownership and `phase=ready` for dependents; heartbeat age for health; restart budget after a health loss.
- Stop: `ntfy-admin stop`, 20 second grace, group termination, forced stops recorded.
- No adoption; a foreign relay is reported and left alone.
- Observe-only; no endpoint, no token, no lease, and no marker read; the marker stays relay-local, read by `ensure`.
- One owner per signal; the bridge polls each service once. Status runs off the supervisor loop.
- Container lifecycle: the bridge in bridged mode, the relay project standalone. The bridge starts and stops it; the relay reports only its own state.

## Relay changes when scheduled

1. `install --no-autostart` and the marker, with deploy tests for task and unit removal, marker write, skipped start, and plain install restoring the shape.
2. `ntfy-deploy install` writes `<root>/bridge/relay.json` and `<root>/bridge/ntfy-container.json` on every install, with absolute paths, the 30 second status timeout, and the container start, stop and probe commands. Tests cover both files, the ids, the paths and a second install.
3. `ensure` reporting `managed` and starting nothing, with an app test.
4. `run` exit 4 on a held lock, with an app test.
5. `ntfy-deploy status` requires `"healthy":true` in the body, with deploy tests for 200 with true, 200 with false, and a non-200 answer.
6. Docs: `docs\bridge-relay-relation.md`, spec 00, `docs\startup.md` and open-work 10.6. Correct the container-probe sentence, replace the endpoint and token clauses with observe-only, remove line-number citations, state the container lifecycle, the service control contract name and the bridge definitions. Rebuild the site.
7. No change to the binary set, token path, MCP registration, endpoint routes or status rows. The standalone task and unit code stays; `--no-autostart` removes the entries only in a managed root.

Order: install, definitions, ensure, exit code, status body, docs. One patch; version 0.6.14 if a release is cut. No live change without a planned stop and an install run with the bridge stopped.

Implemented 2026-11-28: items 1 to 6 landed; item 7 holds. `v0.6.14` was cut at `f8db7ad`. The live root holds working-tree Windows builds; no release carries the native session.

## Open items

- Relay bridge registration: resolved 2026-11-28 with the bridge project. `foton-bridge definitions add <path>` takes one directory argument, and `foton-bridge definitions list` takes none. Adding a registered directory is a no-op, a duplicate id is refused, the config is written atomically, a running bridge reloads without restarting services and prints the loaded ids, and a failed reload removes the path again and reports the error. The command is not implemented yet; the current CLI has `run`, `status`, `start`, `run-once` and `stop`. The bridge has no config or definition loader yet, so the installed files stay unread and a hand-edited `definitions` array has no effect until both ship.
- Bridge docs aligned 2026-11-28: every `ntfy-deploy install` writes both definition files, not only `--no-autostart`; `run` exit 4 and the lock are the same foreign-relay signal; `ntfy-deploy status` exit 0 requires `"healthy":true`; exit 3 waits the grace, terminates the owned group and records forced; and the marker shape plus the bridge-stopped install rule match. The live `relay.json` and `ntfy-container.json` match the contract blocks field for field, including both ids, paths, timeouts and policy values. The marker is not an observe source in the contract or the definition.
- Relay status format: the relay `status` is plain text with no version; the deploy `status` has exit 0, 2, 3 and 4 and a final `status: ok` or `status: unhealthy` line. A versioned JSON status for the relay is not required by the accepted bridge contract; if that changes, it is a new relay change.
- Marker and bridge record mismatch: the bridge record wins, but the relay's autostart may still exist. Report the mismatch and run the install with the matching mode before starting. Both documents must say the same.
- Sleeper: the relay front; the bridge project no longer has a separate sleeper above it. See the 2026-12-04 revision.
- Release timing and record handling: decided 2026-11-28 and closed the same day. The five code items and their tests landed, and `v0.6.14` is released. The record stays at the repository root as `AGENT-NOTES-NTFY.md` as the shared reference for the bridge, web-container and overall-project agents; no folding is planned.

## Sibling project: web-container

The web stack uses the same two host-service shapes: direct child with `--bridge-endpoint <state>/endpoint`, or standalone `ensure`. Its container is one delegated definition, executed by the bridge in bridged mode and by the owning host service standalone; it has no `ensure`, no autostart and no marker. The active supervisor owns start and stop: the bridge in bridged mode, the host service for its container standalone. Readiness is the lock plus the status command for display, with `staleAfterMs` 5000; there is no HTTP health check and no JSON status file, and the egress listener is not a health endpoint. Stop is SIGTERM, release the container, close the listener, with a 10 second grace; exit 0 clean, non-zero failed, 4 lock held. The container gets an end marker, exits within 10 seconds, and 137 or 143 is recorded as forced. The bridge starts the Podman machine in bridged mode; standalone `ensure` or the unit pre-start does it, and Linux has no machine step. The web stack is an independent sibling: no relay dependency, no ntfy token, no topic. The deploy owns its config; the bridge receives the config path and no secrets. One owner per signal: in bridged mode the bridge polls each service and the container health, and the host service reads the container phase from the bridge; standalone, the host service polls the container. The bridge polls each service once.

## Corrections to the earlier notes

- The bridge does not post to the relay endpoint. It runs `ntfy-admin stop`, which does.
- `status` probes podman, the container, the route and `/v1/health`; it issues no dependency verdict. The earlier "does not probe" sentence is wrong.
- `status` success is not a readiness gate. Row failures leave the exit code at 0; an unreadable config exits 1.
- Duplicate starts are already serialised by the lock. The hazard is ownership: a watchdog that restarts the relay while the bridge is down.
- A `starting` phase is a wait, not a stale heartbeat.
- The earlier note called the launcher and watchdog retirement targets. They remain the standalone path; only a managed root removes them.
- The earlier deploy status check accepted HTTP 200 alone. That is below ntfy's health contract, where a 200 with `healthy:false` is unhealthy; D14 changes it.
- The earlier open item treated container ownership as observed versus delegated. The owner decision is bridge-owned in bridged mode and project-owned standalone; the start and stop commands are recorded under Bridge operations.
- The earlier line-number citations to the bridge spec and service control contract are dropped; each rule is stated here and the bridge contract is updated in its own project.

## Revision 2026-12-04: sleeper front

Status at that revision: planned; the native build followed on 2026-12-04 and the front route on 2026-12-05. `relay-front-plan.md` and `docs/bridge-relay-relation.md` carry the design; the bridge side is `RELAY-SLEEPER.md`.

- The relay keeps `[::1]:8810` permanently; the container publishes 8811. The port never changes owner.
- The relay is the sleeper and the sensor: it polls the container, the 8811 health and OpenCode, caches the result and reports changes plus a heartbeat. The bridge does not poll the runtime.
- In bridge mode the bridge is the only startup process: it starts and stops the Podman machine on Windows, the container, OpenCode and the relay. Linux Podman is daemonless; the Docker engine is assumed running until its ownership is decided.
- In bridge mode the relay is hands-off for lifecycle and tells the bridge about a phone request, then follows its decision. Standalone, the relay is the startup task and owns the container; the mode selects hands-off, container or full.
- The relay carries a dedicated control topic; the front serves it while the services are down. A project publish wakes and is held; a subscription reconnect gets 503 and never wakes. `/wake` on the control topic is the explicit call.
- Readiness adds `front` and `asleep`; the heartbeat gate applies only while awake.
- TTL is a setting, default 35 minutes, 0 = never; the bridge owns it in bridge mode. The modes hands-off, container and full and the separate TUI are for standalone installs.
- The MCP keeps its token and publishes through 8810, never 8811; it re-reads the token on 401.
- Open: OpenCode start policy, relay topic name and commands, poll interval, Docker engine ownership. The phone backoff is measured: 5 to 120 seconds, with `Retry-After` ignored.

## Revision 2026-12-04b: native ntfy

Status at that revision: decided, not built. `relay-front-plan.md` is the record. The container and Podman machine are out; ntfy runs native behind the relay. The relay owns the ntfy child and the front; the bridge starts only the relay and sees it as the single ntfy service. No extra logon tasks: bridge on this host, relay standalone; ntfy is always a child. OpenCode stays a bridge child. The phone URL 8810 and the 8811 backend split stay. D9's container ownership is superseded on this host; the token boundary is accepted on the private mesh.

Built 2026-12-04: `rust/crates/native` with the pin file `ntfy-pin.json`, the checksum and extraction path, the child supervisor, the server-config renderer and the front listener with its idle clock; the release bundles the upstream archive under `native/` and `ntfy-deploy install` verifies and places the binary; `ntfy-relay` owns the child and runs the front when the config names them, wakes on a publish and sleeps after the idle window. `node tools/update-ntfy-pin.mjs <version>` rewrites the pin. Native auth and the native install template were not built at that point.

Built 2026-12-05: `ntfy-auth` accepts a `native` block (`binary`, `config`) and runs the pinned binary with `NTFY_CONFIG_FILE` instead of `podman exec`. ntfy creates `auth.db` on its first start and its CLI refuses every command until the file exists, so `apply` starts the server once when the file is missing and stops it after the writes; `status` and `--dry-run` start nothing. Proven on Windows against ntfy 2.38.2: apply created the principal, row and token, the token published and read, and an anonymous read returned 403. `tools\rotate-token.ps1` follows the same backend: it reads `container` or `native` from `ntfy-auth.json`, runs the pinned binary with `NTFY_CONFIG_FILE` on a native root, and probes the front after a restart.

Built 2026-12-05b: `ntfy-deploy install` writes the native relay and auth configs on a fresh root, and `install --migrate-native` rewrites a container root while keeping every other key. The live root at `%LOCALAPPDATA%\ntfy-relay` was migrated: native ntfy on 8811, the front on `[::1]:8810`, a new auth database and token. The app docs were corrected against the Android fork: the custom header dialog has three fields, the header matches the exact base URL, an existing `Authorization` entry is edited in place, and the add dialog's login page means `GET /<topic>/auth` failed with no stored user.

Built 2026-12-05c: `ntfy-deploy apply`, `status` and `mode` read the runtime shape from `ntfy-relay.json` in the install root. With `ntfy.native` present there is no podman step: the tool reconciles the Windows portproxy to `front.listen`, probes the front, and treats a 503 with `"healthy":false` as the relay holding ntfy asleep. `front.listen` must use the deploy port and be loopback, and `[::1]` on Windows because the rule is v4tov6. A root without the native block keeps the container path.

Built 2026-12-05d: native attachments are enabled. The native server config writes `base-url` from `ntfy-deploy.json` and an `attachment-cache-dir` under `native/data/attachments`; ntfy refuses the directory without a base URL, so a root with no deploy config starts without attachments. A deploy base URL change restarts only the ntfy child, not the relay. The relay resolves a relative `/file/<id>` URL against the server base. `e2e-smoke-tests/front.mjs` proves the front with a WebSocket upgrade, a 16 MiB attachment round trip, and a second request answered during a wake; the live run measured the concurrent health answer at 109 ms while the first publish took 1656 ms.

## Done when

- The bridge contract and the relay docs state the same observe surface, stop path, readiness split and marker rule.
- A managed root has no relay autostart, `ensure` reports `managed`, and the bridge starts `run` directly.
- A standalone root still installs, starts and stops with the tasks and units; both shapes remain supported.
- `run` exits 4 on a held lock; `ntfy-deploy status` rejects a 200 with `healthy:false`.
- `ntfy-deploy install` writes `bridge/relay.json` and `bridge/ntfy-container.json` and prints the directory; a managed bridge loads them once its config lists the directory.
- The deploy, app and docs tests listed above pass; the site builds; no token, MCP or endpoint change.
