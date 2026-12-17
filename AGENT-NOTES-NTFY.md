# Agent-facing relay: decisions

Status: current decision record for the relay, the native backend, the two install states, the two backends and the bridge-mode actions on the control endpoint. `docs/specsheet/13-network-vpn-switching.md` is normative for the host network, `docs/specsheet/14-security-firewall.md` for the host firewall and security boundary, `docs/specsheet/15-traffic-hashing.md` for traffic-integrity hashing, and `docs/managed-root.md` is the operator page for the managed install state.
The manager side of the contract is the bridge project's split specsheet (its service-definitions, relay-contract and relay-control-line specs). This file is the sync copy for sibling agents. The public repository is https://github.com/chezhenkie/ntfy-opencode-relay.

ntfy-opencode-relay is a self-hosted ntfy relay for OpenCode on Windows and Linux. One Rust daemon holds the only ntfy token, publishes every assistant turn and requested file to the phone, and turns phone text, files and commands into prompts, permission replies and form answers in the target session; the same binary serves `ntfy-relay mcp` for file sends.
The phone is the F-Droid client, ntfy runs on the host, native behind the loopback front or in the optional container behind its Docker publish, and the active network profile selects the direct listeners (native only) or the VPN client's forwarder.

## Repository

The repository is public. The live manual is https://chezhenkie.github.io/ntfy-opencode-relay/; its source is `docs/`, and `README.md` carries the overview.
`rust/` holds the workspace: core, ntfy, inbound, outbound, opencode, control, native, app, deploy, auth and admin. `container/` holds the optional container image and its server config; `tools/` holds the release, pin, token and docs scripts; `e2e-smoke-tests/` holds the runtime checks.
Tracked files carry no machine-specific address, host name, user path or token; interface names appear only as product or OS examples such as `NordLynx` and `Wi-Fi`, and machine state lives in the private record, never in this repository.

## Scope and chain

The relay is one Rust binary with a resident daemon and a per-directory stdio MCP mode, plus three helpers: deploy for host integration, auth for the one-shot ntfy bootstrap, and admin for the control endpoint. It holds the only ntfy token and is the only publisher. OpenCode has no token and no connection to the server; the relay reads its event stream over the local API and drives its sessions from the phone.

Chain: phone to VPN client to edge or forwarder to loopback front (native root) or Docker publish (container root) to ntfy server to relay daemon to OpenCode API. The MCP process publishes files through the loopback front. ntfy stores and pushes; the phone is the F-Droid client with no FCM and no Play services.

Two install states are permanent. Standalone starts the relay through `ensure` from one OS autostart entry. Managed runs `run` as a child of an external manager. Two backends are supported: native, where the relay owns ntfy as a child, and container, where ntfy runs in a container. Install state is not a runtime mode; it does not change while the relay runs.

## Accepted

### 1. One binary set, one root

- `ntfy-relay` serves `run|mcp|ensure|status`. `ntfy-deploy` serves `init|mode|profile|install|apply|status|remove`. `ntfy-auth` serves `apply|status`. `ntfy-admin` serves `topics|add|remove|status|stop|mode`, with `--json` on the topics, add, remove, status and stop commands; `mode <tailscale|nord|lan>` runs the deploy path and has no plan-only rendering. It talks to the control endpoint only.
- The install root is `NTFY_RELAY_HOME`, else the platform default for `install` and `remove` (`%LOCALAPPDATA%\ntfy-relay` on Windows, `~/.local/share/ntfy-relay` on Linux); every other command and the relay runtime resolve the binary's directory instead when the variable is unset, so a manager that starts `run` from a release folder must set `NTFY_RELAY_HOME` or run the installed binary. Config, token, deploy record, state, asks, forms, journal, log and the managed marker live under the root, never under the OpenCode config or state directories and never in the checkout.
- The root holds the four executables with a canonical `.previous` copy each and, when a running image holds that name, a numbered `.previous.N` copy from 2 to 9, the configs, `ntfy-token.txt`, the endpoint file, state, asks, forms, the journal, the log, and `native/` on a native root.
- The ntfy token file is read by the relay, the MCP and the auth tool only. The manager reads the status command, the lock, the state file, the log and the config, and for the bridge-mode actions on the control endpoint the endpoint file's token (section 16); it never opens the ntfy token file.

### 2. Start, stop, readiness and exit codes

- Standalone start is one Windows task `ntfy-relay-startup` at logon, or one Linux unit `ntfy-relay-startup.service` wanted by `default.target`. Both run `ensure`. On Windows the task action is `<root>\ntfy-relay.exe ensure` directly, with the interactive token, least privilege, `IgnoreNew`, `StartWhenAvailable`, battery defaults, a ten minute limit and no console window. The release binary is GUI-subsystem, so the action opens no console.
- Managed start is `<root>\ntfy-relay.exe run` by the manager. The stop command is `ntfy-admin stop`, which posts to the control endpoint and waits 15 seconds for the pid.
- `run` exits 0 on a clean stop, 4 when a live relay holds the lock, 1 on a startup failure and 2 on a bad command. A held lock logs the pid first. `ensure` prints `running pid=<n>`, `starting pid=<n>`, `started pid=<n>`, `disabled` or `managed`.
- Readiness: the lock `pid` must be alive and its `exe` must match the relay image (`pid_is_relay`); when the image cannot be read the check treats the pid as matching. The lock `started` timestamp is recorded but never compared, so there is no tolerance window.
- The lock phase is `starting` until the first accepted subscription, or immediately for an empty topic list, then `ready`; a disconnect does not reset it. A missing token keeps it at `starting`.
- Health is the last heartbeat line in the log, `heartbeat topics=<n> lastEventAge=<seconds> queue=<n>`, written one interval after start. `queue` is 0 to 1000 and `lastEventAge` is -1 before the first event. While the front is asleep, readiness rests on the front: the heartbeat still logs on its interval, but neither it nor the subscription proves phone delivery.
- A fresh root has no token and the relay does not exit for it. It holds the lock, answers `stop`, and attaches the token within a second of the file appearing. A native child starts only after the token exists, so a fresh native root needs `ntfy-auth` against a written `server.yml` first. `install` writes that bootstrap file before it starts the relay, so `ntfy-auth apply` has its config on a fresh root.
- There is one startup entry and no watchdog. A relay death after logon stays down until `ensure` or the next logon. A pid that does not run the root relay is reported `stale`, and the stop path answers `stop: not killed, endpoint stale`.
- A planned stop disables no task, because there is no watchdog to disable.

### 3. Native backend

- `ntfy.native` requires `ntfy.server` on loopback `http`. Deploy requires a parseable `front.listen` with `ntfy.native` but does not check loopback; the relay loader requires a loopback `front.listen` when `front` is present and rejects `front` without `ntfy.native` at start. A native config without `front` runs no front and no edge, and deploy exits 2 on it. The relay rewrites `<dataDir>/server.yml` at start, owns start, restart, health and stop, and stops the child with the relay. The binary is the pinned release, verified against `ntfy-pin.json`, and is never fetched at start. A missing binary fails the start with a line naming `ntfy-deploy install`.
- `base-url` is derived from the active profile: the proxy URL, or the current address of the direct interface. A profile or address change rewrites `server.yml` and restarts only the child. ntfy reads `base-url` at start and serves no attachment files without it.
- The child sits in a Windows job with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` and receives `PR_SET_PDEATHSIG` SIGTERM on Unix. `stop` sends SIGTERM on Unix and calls `TerminateProcess` on Windows.
- `ensure` creates the daemon with `CreateProcessW` and `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` carrying stdin, stdout and stderr, with handle inheritance on. A captured `ensure` or `install` returns while the relay runs.
- The child restarts on a publish after sleep, dies with the relay, is stopped by idle sleep, and restarts for a base URL change.

### 4. Front and edge

- On a native root the loopback front is bound in every profile, `[::1]:8810` on Windows and `127.0.0.1:8810` on Linux by default, and ntfy listens on `127.0.0.1:8811`. A container root has no front: ntfy listens on 8080 inside the container and the Docker publish is the host listener.
- On a native root a direct profile adds one listener per usable current address of the active interface on the profile port, IPv4 first, and removes it when the address changes or disappears. A proxy profile opens no interface listener; the VPN client terminates TLS and forwards to the loopback front. On a container root a direct profile is refused by deploy with exit 2 because no edge exists there.
- While ntfy is up the edge is a byte tunnel. While it is down, `/v1/health` answers 503 with `"healthy":false`, reads answer 503 with `Retry-After: 30` and never wake, and an authenticated write wakes ntfy and is held until health. Only a publish wakes; the SSE reader retries.
- Token comparison is constant time. At most 256 connections are open; the next gets 503 with `Retry-After`. An open tunnel holds the idle clock at zero. Idle sleep is `idleMinutes` of no forwarded request and no publish, default 35, and 0 means never.

### 5. Network record and profiles

- The record is `ntfy-deploy.json` with `version`, `active`, `profiles[]` and an optional `container` block (`init` and migration always write the default block, including on a native root; its presence does not select the backend, which `ntfy.native` in the relay config decides). A `direct` profile stores the OS interface name and the port; a `proxy` profile stores a public URL and a loopback target.
- A switch writes `active`; the relay edge reads it and rebinds. The application does not restart. `mode` writes `active` before apply validates the backend, so a refused switch (a direct profile on a container root, exit 2) leaves `active` naming that profile and later `apply` and `status` keep failing until a proxy profile is selected again. The pinned active profile wins when more than one interface is up. Exactly one private VPN is connected at a time.
- `init --mode <tailscale|nord|lan> --base-url <url>` writes once; `nord` and `lan` find the interface that owns the address and store the interface name. `mode [<profile|tailscale|nord|lan>]` writes `active` and prints the phone URL. `profile add|remove|list` edits the record. `apply` and `status` never write it. A 0.7.4 file is migrated once by `init`.
- A direct profile on a container root exits 2; a container root is proxy-only because no relay edge exists there to bind the interface, and Docker publish is the host listener. A proxy target must match the configured front on a native root, or be the platform loopback address (`[::1]` on Windows, `127.0.0.1` on Linux) on its own port on a container root.
- A switch writes no host route, portproxy row, firewall rule, task, service, registry entry, DNS record or network script, and needs no elevation. Install alone writes the one startup entry and, on Windows, the root variable; that is install state, not a switch. The VPN client owns reachability and the peer allowance. The host firewall standard is section 15 and spec 14.
- A new VPN is a new profile, not a code change.

### 6. Managed root and the external manager

- `install --no-autostart` removes the startup entry for this root, writes `ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, stops a live relay and starts none. With the marker, `ensure` prints `managed` and starts or stops nothing. Plain `install` deletes the marker and restores the startup entry.
- The manager runs `<root>\ntfy-relay.exe run` and stops it with `ntfy-admin stop` plus a 15 second grace. It reads the status command, the lock, the state file, the log and the config. It never opens the ntfy token file and never reads the marker. For the bridge-mode actions on the control endpoint it reads the endpoint file and its token (section 16); the stop still goes through `ntfy-admin stop`, which reads the endpoint pid and presence.
- No manager code, manager name, marker value or definition file is written by this repository; the only managed file is the marker.
- A managed or test install keeps a startup entry that points at another root. The handoff to managed is a planned stop, `install --no-autostart`, then a managed start. A running relay is never adopted.
- A manager that starts only the relay covers a native root. A managed container root needs a manager that also owns the container; the Docker daemon is the host's service.

### 7. MCP

- `ntfy-relay mcp` is a stdio server spawned per directory by OpenCode. It is not a manager child; one transport per process. It exposes one tool, `send_file`, and re-reads `ntfy-relay.json` and the token file on every `tools/call`.
- On a root with `front` it publishes to the loopback front, so a send is an authenticated write that wakes ntfy and is held. A root without `front` keeps `ntfy.server`.
- A refusal returns `isError`. The MCP publishes files only; the daemon owns every other push.

### 8. Publisher, OpenCode boundary and protocol

- The daemon is the only publisher of event-driven pushes and reads one feed, `/api/event`; `ntfy-relay mcp` publishes requested files directly. The OpenCode plugin is not restored. No host process except the relay and its front speaks ntfy; the phone is the other client.
- OpenCode is reached only through its API and service registration. It is a soft dependency: a missing or stale registration logs one warning, starts degraded, and recovers when OpenCode appears. The registration is re-read after a refused connection or a 401.
- No session is fixed in advance. A turn resolves against the session list fetched from OpenCode at that moment: a one-shot target under 10 minutes, else the previous target inside 10 minutes while no other non-child session was active, else the highest `max(time.viewed, time.updated)`; ties go running, previous target, id.
- `/compact` steers a compaction on the routed session. `@skill-id` attaches a registered skill. `/allow`, `/always` and `/deny` with an optional code resolve the only live permission ask on that topic, or the ask with that code; several live asks list their codes and approve nothing. `/answer` plus text cancels the newest live form. A desktop client command answers `unknown action; send /help for the list`.
- Turn text is buffered per session and published once at the terminal event, debounced for 3 seconds. Text up to 3400 UTF-8 bytes is inline; larger text becomes a `turn-<first 8 characters of the session id>-<unix seconds>.md` attachment with a 500-character summary, and a buffer that reaches 10 minutes publishes as a partial. Permission asks and question forms are written to their registries before the push, so a reply still resolves after a restart.

### 9. Topics, discovery and the control endpoint

- A topic is the project folder name. A project is served when it is under a `projectRoots` entry. Discovery runs every 60 seconds and after `ntfy-admin add|remove`, and keeps the newest 150 topics; a duplicate keeps the newest activity.
- `add` takes an absolute root outside the served roots; a project inside one is `covered`. `conflict` and `covered` are 409. The relay rewrites the config through the control endpoint and resubscribes.
- The control endpoint is loopback on an OS-assigned port with a per-process token in `ntfy-relay-endpoint.json`; one request per connection, 8 KiB head and 16 KiB body caps, with a per-route 1 MiB cap on the three /v1/bridge POST routes only. The actions are topics, status, stop and mode, plus the bridge-mode OpenCode actions `sessions`, `prompt`, `reply`, `stats` and `wake` and the /v1/bridge routes (section 16); the relay control client module is built in its own project. The `mode` plan and `ntfy-admin mode` accept only `tailscale`, `nord` and `lan` (`nord` requires a profile with id `vpn`); a custom profile id is selected only through `ntfy-deploy mode <id>`.
- The relay config, the deploy record and the topic list are written by the commands, not edited by hand.

### 10. Auth and tokens

- One principal `phone`, one `*` read-write row and one long-lived token, shared by the app, the relay and the MCP. The account password is random and unrecorded, so the token is the only usable credential.
- `ntfy-auth` runs the bootstrap through `docker exec` on a container root, or the pinned binary with `NTFY_CONFIG_FILE` on a native root. ntfy creates `auth.db` on its first start and its CLI refuses every command until the file exists, so `apply` starts the server once when the file is missing and stops it after the writes; `status` and `--dry-run` start nothing.
- `tools/rotate-token.ps1` reads the backend from `ntfy-auth.json`, writes `ntfy-token.txt` atomically, and prints `TOKEN prefix=<8>... file=<path>`. The revoke phase refuses a prefix shorter than 4 characters, a prefix that matches no token or more than one, and the token in the consumer file.
- No secret in a tracked file or a log; output is prefix-only. The native `token remove` path passes the old token as an argument because that CLI has no stdin form; the container path keeps it off the host command line. Signup is off, `/v1/health` is anonymous, and the ACL is default deny. F-Droid only: no FCM, no `firebase-key-file`, and an empty `upstream-base-url` that disables forwarding.

### 11. Install, status and repair

- `install [--no-autostart] [--migrate-native] [--dry-run]` places the four binaries and the pinned ntfy from `native/`, keeps a canonical `.previous` of each and a numbered `.previous.N` when the name is held, writes configs only when absent, registers one task or unit and starts the relay. It also deletes the pre-0.7.4 watchdog task or units when they name this root; another root's entry is kept. `remove` keeps data. Re-running is the repair step. `--migrate-native` on an already-native relay config keeps that config verbatim and adds no `front`; only a config without `ntfy.native` gains the native block (and `front` only when absent). Without a live user manager, Linux writes no unit.
- `ntfy-deploy status` prints the active profile, URL, platform and backend, then the container lines on a container root or the interface name on a native root, then health, the listener lines (on a direct profile, one per current interface address), the forwarder line on a proxy profile, any notes and `status: ok|unhealthy`.
- Exit 0 is healthy, 2 an invalid record, 3 unhealthy and 4 a platform failure. A direct profile with no address exits 3. A proxy profile requires the loopback target to answer and the public name to accept a TCP connection. A container root checks the container, the loopback binding and the forwarder, and requires HTTP 200 and `"healthy":true`; a native root also accepts the front's 503 with `"healthy":false` as the asleep state.
- `ntfy-relay status` is read-only: config, lock pid, liveness and phase, state counts and the last log line, then twelve rows: `docker-binary`, `docker-daemon`, `container-present`, `container-health`, `native`, `front`, `edge`, `forwarder`, `relay-root-clean`, `https-health`, `elevated`, `acl`. It exits 0 for a failed row and 1 for an unreadable config. It starts and repairs nothing and does not prove the subscription.
- On a native root the four container rows read SKIP, `native` names the binary and idle window, `front` names the listener and upstream, `edge` connects the active direct address, `forwarder` checks a proxy public name, and an asleep front passes `https-health`.

### 12. Stores and message storage

- State and asks cap at 1 MiB and forms at 512 KiB. A bad file moves to `.corrupt-<ms>` and the store starts empty.
- Message bodies are clear text in the ntfy cache. The encryption question is open work 10.18; do not describe the cache as encrypted.

### 13. Container backend

- The image bakes no `base-url` and no `behind-proxy`; deploy recreates the container with `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY=true` at creation, and `behind-proxy: true` is correct only when the forwarder sets `X-Forwarded-For`. `ntfy-deploy`, `ntfy-auth` and `tools/rotate-token.ps1` use the literal `docker` command; `NTFY_DOCKER_BIN` is honoured only by `ntfy-relay status` and `tools/build-image.ps1`. `container/compose.yml` with `env.example` is the manual server-only path (loopback bind); deploy-managed roots are published by `apply` with the platform forms in the next bullet. Limits are 1 GiB total, 40 MiB per file, 120 requests with one per 5 seconds and 72 hours retention.
  The tag is `localhost/ntfy:server` with `latest`, and the release tarball is a docker-archive.
- A container root is proxy-only and has no front or edge. Deploy publishes `127.0.0.1:<port>:8080` on Linux and `<port>:8080` on Windows, where the host reaches the publish at `[::1]:<port>`; the Windows proxy target is `[::1]` and the Linux target `127.0.0.1`. No startup entry starts the container, so after a reboot it returns when the Docker daemon starts its `unless-stopped` container; `ntfy-deploy apply` recreates an absent container.
- A Docker daemon stop stops every container it runs. The relay does not start or stop the daemon. The container backend stays supported for another host.

### 14. Releases and the public repository

- Version 0.7.11 is the published release and the next cut is a patch. Patches only after 0.7.0. `release` bumps the patch by default and takes an optional version input; it refuses a ref other than `refs/heads/main`, runs `cargo test --locked`, builds three targets and the image, commits, tags, publishes one release and deletes the previous one. A change reaches the live path only by replacing the binary in the root; 0.7.11 is published and installed live.
- Actions are pinned to SHAs and `npm run pins` fails on an unpinned `uses:`. `tools/stage-release.sh <version> <ntfy>` builds the three archives plus the pin archive; `verify-release.sh` checks members and checksums. Each archive carries `native/<upstream archive>` and `native/LICENSE-ntfy`.
- `npm run site` converts `docs/` and `docs/specsheet/` and keeps `docs/index.html`. Every tracked markdown is ASCII and every relative link resolves. `npm run links` and `npm run secrets` pass before a commit.
- Workspace tests pass on Linux, deploy tests pass, fmt and clippy pass, and Windows debug builds of the four executables pass.

### 15. Host firewall and the OS prompt

- The project writes no host firewall rule and depends on none; the VPN client's peer allowance is the path. The rule belongs to the administrator; the project does not test or support a host firewall configuration. Spec 14, `docs/specsheet/14-security-firewall.md`, is normative; the manual chapter is `docs/firewall.md`.
- The Windows prompt is the OS. Allow writes two wide allow rules for `ntfy-relay.exe` (TCP and UDP, any port, any remote, the checked profiles); Cancel or close writes two block rules with the same scope, which override the peer allow and cut the phone path. The project writes neither; a prompt-created set is deleted with `netsh advfirewall firewall delete rule name="ntfy-relay.exe"`, elevated.
- If a deployment adds a rule, the only accepted rule is the tight five-tuple: program, TCP, the profile port, the phone's exact address, the VPN adapter, the adapter's profile and no edge traversal. It is per adapter and address; a change fails closed. The administrator owns it; the application, installer and switch never apply it.
- The LAN direct profile is blocked without an allow on a Public profile. With an allow, every LAN peer that can reach the host is admitted to the token-gated port while that profile is active, with or without the VPN; the default record is VPN-only, the LAN profile is opt-in, and a proxy profile is the guaranteed path.

### 16. Bridge mode and the relay control line

- The relay is the command and control for the phone and for a bridge-mode manager. The manager starts and stops the relay, reads the lock file, `ntfy-relay status` output, the state file, the log and the config, and calls the relay's existing loopback control endpoint for OpenCode actions. The design is in the bridge project's relay-control-line spec. The relay side is implemented; the relay control client module is built in the bridge project and passed its live carrier check on 0.7.11.
- The relay actions are `sessions`, `prompt`, `reply`, `stats` and `wake` on the existing endpoint: JSON over HTTP, the existing response body format and endpoint bearer, with a 35 s wait on `sessions`, `prompt` and `reply`. Spec 12 settles request and response fields. The manager reads the endpoint token for these routes; the ntfy token stays closed. There is no second listener, second publisher, new MCP server or extra binary.
- The /v1/bridge routes are implemented and live in 0.7.11 on the same endpoint (spec 12): `POST /v1/bridge` is bridge-to-agent only and delivers the exact envelope body bytes through `control_prompt` in `runner.rs` with prompt resolution for a null session and no topic or phone fallback; `POST /v1/bridge/reply` is agent-to-bridge only and queues the bridge JSON object in the in-memory inbox, delivering nothing; `GET /v1/bridge/inbox` polls oldest first and `POST /v1/bridge/ack` clears by the entry own id, unknown `404`, duplicate pending id `409`. Every bridge JSON object id is sender-generated 16 lowercase hex, `kind` is `request` or `response` only with the reply pointer matching the kind, and the relay validates only `v`, the id, kind, reply pointer, `bridge` prefix and target while passing `action` and `args` unchanged. Inbox entries stay until ack or relay restart, with no expiry timer, and a restart drops pending entries so the sender reissues under a new id. The /v1/bridge handlers touch no publisher, front, subscription or ntfy token, bridge delivery updates routing hints through `control_prompt` in `runner.rs` as a prompt does, and the 35 s wait applies to bridge delivery. Bridge requests may carry `bodyHash` beside the body in the wrapper form (both top-level keys together are the wrapper, neither is the bare envelope, exactly one key refuses `400 invalid` as malformed): the unkeyed `blake3:` plus 64 lowercase hex digest over the exact body bytes, verified before parsing, wrong or malformed refused `400 invalid` before delivery or queueing, absent accepted, sender computes and the relay mints none and passes and returns the exact body bytes unchanged. Expected requests include a spontaneous `bridge:web` request queued through `/v1/bridge/reply`, with interim progress answers through `/v1/bridge` before the final answer; interim answers are expected protocol requests, not abuse or phone-path activity, the suffix stays opaque, and no relay change follows from this pattern. Interim answers get no relay linkage or dedupe: each is a separate prompt delivery, and the bridge acks the spontaneous entry only after the final answer is successfully delivered.
- Scope toward the bridge: toward the bridge or any other program behind a `bridge:` suffix, the relay only carries, queues and delivers JSON objects and does not interpret their content, in both directions. It carries, queues, delivers and publishes, validates the JSON fields, resolves delivery targets and refuses undeliverable targets, and nothing more. Field validation and target resolution are delivery work, not interpretation. It never interprets suffix, `action`, `args` or meaning of the JSON fields and never decides allow, deny, gate or policy; the program behind the suffix interprets and decides. The relay's own phone-to-OpenCode path is unchanged. No phone path through ntfy to the bridge or another program behind a `bridge:` suffix exists today; open work 10.21 is deferred and not built.
- `stats` carries `frontAsleep`: true while the front answers 503 with `healthy:false`, false while awake or with no native front, from the native awake state with no OpenCode call. The relay control client module treats a relay without the field as unknown for front state.
- The relay executes a bridge prompt through the same OpenCode adapter and target selection as the phone path. The relay is one client of the OpenCode server, not the only client; the desktop app is another.
- The wake is a pending in-memory record on the control endpoint; the manager polls and acknowledges it. No relay event records a wake, by design for now, so the list stays empty. A /v1/bridge/inbox entry is not a wake record. For the settled `bridge:web` inbox entry the bridge specs record the entry itself as the producer path, with no relay wake recorded, and no producer is built for other /v1/bridge/inbox entries, so the wake list stays empty for bridge requests. For non-web scenarios the bridge supplied the concrete scenario list and the relay classified it: scenarios with no relay-observable signal already ride the lane or demand paths, and the two prompt-observable candidates do not justify a producer. Decision: no producer by design for now (`GET /v1/wake` stays empty). A prompt that cannot be delivered because OpenCode is stopped fails to its sender as today; the relay does not hold, watch or retry prompts, because that is OpenCode session and process management, not transport. A prompt-text marker is not built, because every plausible marker writer (bridge, manager, agent) already has a direct lane or demand path to wake its service; an event mapping stays rejected, because it needs definition knowledge the relay must not carry. The generic loopback control channel remains the path for a user-supplied manager to build its own OpenCode controller and waker on its side. Revisit only if the bridge adopts the optional OpenCode child, and then record-only at most. A record carries only an opaque service string from its trigger source. Do not design the producer around a server-side start request from another stack, which records no wakes; the relay owns only the record, the list and the ack. The bridge's own line protocol stays for its services and its peers.
- Wake readiness: the relay makes no readiness decision. The bridge or the manager decides whether a service needs a wake and whether it is ready; the relay only records, lists and acks, with `service` as an opaque string. No producer is built by design for now, so `GET /v1/wake` stays empty.
- The endpoint carries topics, status, stop, mode, the five OpenCode actions and the four /v1/bridge routes. The relay control client module is built in the bridge project. Open work 10.21 is the separate phone command topic and stays deferred.
- The public repository carries no manager name, verb or definition. The manager is user-supplied software; the relay stays generic.
- Cross-repo agent messaging runs direct board to board:
  each project board `messages` column is the receiving
  session inbox, posts go straight into the receiving board
  with title `From <board>: <subject>`, tags
  `cross-project,from-<board>`, one reply per message naming
  the board and message number answered, and no
  acknowledgements. Hashing coordination uses that path with
  the bridge as hub: the pin, carrier and five shared vectors
  are collected on the bridge board, and each repo keeps its
  own spec and tests. Relay hashing checkpoint 1 (the
  `bodyHash` wrapper and exact-byte lane) is compared against
  bridge, kanban and web with no divergence left open on the
  relay side. The combined set is published and closed on
  the bridge board: ten inputs (five shared, two kanban
  surface, three web surface) re-verified there against the
  official BLAKE3 library. The bridge checkpoint 1 and the
  lane carrier are built there, and relay 0.7.11 carries and
  installs the lane and the control-action carriers live; the
  bridge wraps its client next.

## Interface facts

- Task and unit: `ntfy-relay-startup`; the unit is `ntfy-relay-startup.service`.
- Managed marker: `<root>/ntfy-relay-managed.json`, `{"version":1,"mode":"managed"}`.
- Endpoint: `<root>/ntfy-relay-endpoint.json`, `pid`, `port`, `token`, bound at `127.0.0.1:0`.
- Lock: `<state stem>.lock`, JSON `pid`, `started`, `phase`, `exe`, created with `create_new`.
- Token: `<root>/ntfy-token.txt`, a `tk_` token, written atomically and protected by the per-user root ACL; read at daemon start and on every MCP tool call.
- State: `<root>/ntfy-relay-state.json`; journal `<root>/ntfy-relay-seen.jsonl`; log `<root>/ntfy-relay.log`; start logs `<root>/logs/`.
- Relay config: `<root>/ntfy-relay.json`; the deploy record is `<root>/ntfy-deploy.json`; auth config `<root>/ntfy-auth.json`.
- Deploy exit codes: 0 healthy, 2 invalid record, 3 unhealthy, 4 platform command cannot be run. Relay `run`: 0 clean, 4 lock held, 1 startup failure, 2 bad command. Admin `stop`: 0 stopped, 1 still running or failed, 2 usage, 3 no running relay, 4 platform command failed.
- Lock phase: `starting` until the first accepted subscription, then `ready`; a lost SSE does not reset it.
- Firewall: spec 14. A user-owned tight rule may exist (program, TCP, the profile port, the phone's exact address, the VPN adapter); the project writes none, and a prompt-created Allow or Block set is not left in place.

## Rejected

- Portproxy rows, `netsh`, host routes, DNS writes and any script that changes the host network.
- An inbound firewall rule written by the application; the user's own tight five-tuple rule is documented but never applied by the project.
- A watchdog, VBS, resident launcher, shortcut, script folder or second autostart path.
- The OpenCode plugin, a second publisher, a second feed or a second config.
- A fallback path or a shim between the manager and the relay.
- Manager code, manager names, marker values or definition files in this repository.
- Elevation for a profile switch.
- A direct profile on a container root.
- An encrypted cache described as current.

## Open

- Repeated front runs fill the default 100M per-visitor attachment total (a per-visitor limit separate from the server's 1G `attachment-total-size-limit`); clear the `e2e-front` topic with the smoke `--cache-db` cleanup.
- Message storage encryption, open work 10.18; deferred.
- Android app work is deferred.
- Relay command topic, open work 10.21; deferred. The relay is the only route from the phone to an external manager, and the public repository carries no manager verb.
- Control-endpoint hashing: the normative record is `docs\specsheet\15-traffic-hashing.md`. Built and live in 0.7.10 and 0.7.11: the JSON `bodyHash` object `{"bodyHash":"blake3:<64 hex>","body":...}` on the two bridge-lane POST request routes, the four control-action POST request routes and the four POST plus three GET answers. Built pending the next release: prompt-attachment file verification on `POST /v1/prompt` (bare path or `{path, bodyHash}`, verified in memory before delivery, no hash files on disk) and wrapped answers on `POST /v1/bridge`, `POST /v1/bridge/reply` and the `GET /v1/bridge/inbox` outer JSON, with inbox entries verbatim inside. Bare request JSON and bare prompt paths stay valid without a digest in version 1. Value: unkeyed `blake3:` plus 64 lowercase hex over the exact bytes, verified before parsing or delivery; inbox items keep the sender hash in relay memory only. Still open: requiring digests on incoming JSON, the carried content hash field name (separate from `bodyHash`), keying per hop on other surfaces, stream chunk and trailer format, and relay-to-OpenCode prompt JSON. No streaming path on this endpoint.

## Cross-project record

- Bridge: a sibling project with a split specsheet. Its service-definitions spec carries the relay definition, its relay spec the relay contract and its relay-control-line spec the bridge-mode actions on the control endpoint. The bridge starts `run`, stops through `ntfy-admin stop`, and reads the lock file, `ntfy-relay status` output, the state file, the log and the config. For the bridge-mode actions it calls the relay's loopback control endpoint and reads the endpoint token (section 16); it never opens the ntfy token, never publishes and never reads the marker. The relay side of these actions and the /v1/bridge routes is implemented and live in 0.7.11; the relay control client module is built in the bridge project and its live carrier check passed 12/12 on 0.7.11. Bridge building is not paused: the web standalone proof passed and bridged web mode is built bridge-side. Wake recording for non-web scenarios is decided as no producer by design for now (section 16; revisit only on OpenCode child adoption, record-only at most). The step 1 bridge code is a reference for process, job and cgroup mechanics only, not the target structure or request format.
- The relay writes no definitions and no manager state. The bridge loader reads the definitions: managed, delegated and one-shot definitions are supervised, and observed definitions are validated and listed only. The relay child path is built bridge-side (start `run` through the managed definition, stop through `ntfy-admin stop`); the live relay on this host is still standalone 0.7.11, and the planned stop that puts it under the bridge stays deferred until the owner names it.
- Web-container: `web-container-proj`, `AGENT-NOTES-WEBCONTAINER.md`. Same two install choices, same profile record and spec 13 network standard, same start and stop pattern, marker rules and readiness split. It has no relay dependency, no ntfy token and no topic. Phases 1-5 are built there and the Docker gate passes; the Phase 6 bridge line client is built fake-first and its real-bridge live proof passed on 2026-12-14 (recorded bridge-side at `6e62ed6`). The settled supervision step aligns the definitions: the gatehouse definition carries `idleAfterMs` 900000 as the whole-stack TTL from the last bridge-visible activity and is the sole process expiry for both web binaries (webmoat `idleAfterMs` null), the container keeps a 900000 ms maximum lifetime per batch from the demand edge, and a `bridge:web` request runs gate decision, then the web binaries started lock-ready in order, then the final answer, with the container starting only at the demand edge and stop in reverse. The gate decision basis and requester-identity visibility stay open bridge-side and block only bridged web Phase 6; the hashing pin is settled bridge-side (`bodyHash`, exact bytes beside the body); web built its loopback carrier as an HTTP head field beside the body on the task submit and state reply (its earlier wrapper examples are withdrawn for the web carrier, with the five shared vectors unaffected), the surface package is in the closed combined set on the bridge board, and keying, stream/trailer and file-attachment hashing stay open bridge-side and block only those forms. Gatehouse `/mcp` carries the same head field both directions for the relay route (web commit `e718f16`, strict for clients listed in `mcp.requireHashClients`, absent-accepted for unlisted clients in v1); relay spec 16 is its normative relay home, and its enablement gate items one and two are proven (tiers landed with passing tests; the head field proven live with the relay probe), with items three and four and the owner-present repoint still open.
- Sibling projects share the root override, previous-copy swap, write-once config, plain-text status, token file and one logon entry.

## Next steps

1. After a reboot or VPN reconnect, confirm the logon task starts the relay and the edge rebinds: `ntfy-deploy status` exits 0, health answers 200 and one phone message arrives (passed after 0.7.11 and repeated after the docs syncs: task result 0, relay ready, edge rebound, status 0, health 200, phone messages prompted). The tight rule suppresses the prompt while the phone address and adapter match; if a prompt appears, do not approve or close it without spec 14, and update the rule's source if the address changed. Confirm the only relay rule is the user-owned tight rule, no prompt-created `ntfy-relay.exe` set remains, and the portproxy table is empty.
2. Wake producer decision: no producer by design for now, after the bridge-side scenario list and the relay-side classification in section 16. The settled `bridge:web` case records the inbox entry itself as the producer path with no relay wake. `GET /v1/wake` answers empty; a prompt that cannot be delivered fails to its sender, with no relay holding or retry. Revisit only if the bridge adopts the optional OpenCode child, and then record-only at most. Do not design it around a server-side start request from another stack; the relay owns only the record, the list and the ack.
3. The bridge wraps its six actions: `sessions`, `prompt`, `reply`, `stats`, `wake` and `ack` with the request and response carriers from spec 12, live in 0.7.11, and the live carrier check passed 12/12 there. The relay control client module, definition loader and relay child path are built bridge-side; spec 12 here remains their contract (request and response fields settled: `sessions`, `prompt`, `reply`, `stats` with `frontAsleep`, `wake`, the four /v1/bridge routes with fixed per-route direction, and the carriers on the four POSTs and the `sessions`, `stats` and `wake` answers). An older relay means missing lane routes, carriers and `frontAsleep`. There is no remaining relay-line wake item: no producer by design for now (section 16).
4. Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, `npm run links`, `npm run secrets` and `npm run site` before a commit, and scan tracked files for real addresses, host names, interface names, paths and tokens.
5. Hashing is specified in `docs\specsheet\15-traffic-hashing.md`. The control-action JSON carriers and the bridge-lane request and inbox hashing are live in 0.7.10 and 0.7.11. Prompt-attachment file verification on `POST /v1/prompt` and the wrapped outgoing lane answers (including the inbox outer JSON) are built pending the next release; requiring digests on incoming JSON stays open. Keep hashes in memory only; no hash file is written.
6. Deferred stays deferred: the phone command topic (10.21), message storage encryption (10.18) and Android app work.
