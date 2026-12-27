# 00-overview.md - ntfy relay

## Header

- Title: ntfy relay - self-hosted ntfy transport for OpenCode, with phone continuation.
- Purpose: the reference for the system: the ntfy server, the Android client, the Rust relay in both directions, and the MCP file tool. The file and the code together describe the system.
- Stakeholders: the operator of the host, the phone user, and the upstream projects the system depends on: ntfy, OpenCode, and Docker.
- Status: running on the Rust path. The server is ntfy 2.38.2, native behind the relay front on the live root; the container backend remains supported. Deny-all auth, F-Droid-flavor Android client over WebSockets. The Rust merge is live in both directions: `core`, `ntfy`, `opencode`, `inbound`, `outbound`, `native`, `control`, `web`, `herdr`, and `app` build `ntfy-relay`; `deploy` builds `ntfy-deploy`; `auth` builds `ntfy-auth`; `admin` builds `ntfy-admin`, the control CLI; the daemon owns inbound and outbound and the native ntfy child; a reconnect or start backfills completed assistant text from the message API, so there is no event forwarder and no second feed; `ntfy_send_file` is an always-listed MCP tool, and `ask` and `result` are listed only while the web route is active; the patched publisher plugin is removed and its vendored copy was deleted in 0.7.0. The process and crate split is agreed in `06`; the deploy helper, profile record and container backend are in `10`; the auth bootstrap is in `11`; the control endpoint and its CLI are in `12`; the network switching standard is in `13`; the host firewall and security boundary is in `14`; the traffic-integrity hashing spec is in `15`; the relay-to-webstack route is in `16`; every relay file write is inventoried in `17`.
- Related documents: `README.md` (entry point), `CHANGELOG.md` (change list), `docs/index.md` (setup and operations manual), `LICENSE` (MIT).
- Evidence pin: live verification records live in `docs/operations.md`; the dated decision trail lives in git history. Cites here name files and functions, not commits.

## Short description

One host publishes OpenCode events to a private ntfy server over a private network and receives phone replies into the same session. The phone runs an F-Droid-flavor ntfy build, so no Google service is involved on either side. Both directions are the Rust relay: `rust\crates\outbound` subscribes to the native event stream, `rust\crates\app` owns the ntfy subscription, and `rust\crates\inbound` owns filtering and routing. The MCP tool `ntfy_send_file` sends files on request. The Node relay was deleted in 0.8.0. A native root runs the pinned ntfy binary as the relay's child behind its front; the edge binds the active direct interface address, or a proxy profile uses the VPN client's forwarder.
The container backend is still baked from `container\` and is proxy-only with no relay front or edge: the Docker publish is the host listener and a forwarder or terminator in front targets it (spec 10, Backend). The whole path is reachable only inside the private network.

## Table of contents

This file describes the system as a whole. The parts below are numbered in reading order and cover one subject each, so citations such as "section 6.4" keep resolving across the manual, the specs, and the code.

| part | covers |
|---|---|
| [01-phone-continuation.md](01-phone-continuation.md) | the phone continuation design: routing, commands, attachments, security rules, acceptance |
| [02-message-routes.md](02-message-routes.md) | both message routes explained without prior knowledge, with the path diagrams |
| [03-rust-relay-merge.md](03-rust-relay-merge.md) | the Rust merge plan, phase status, and cutover |
| [04-rust-relay-decisions.md](04-rust-relay-decisions.md) | the decision log for that merge, one row per open question |
| [05-js-to-rust-pitfalls.md](05-js-to-rust-pitfalls.md) | behavioral pitfalls the port must preserve, tied to the module that carries each one |
| [06-rust-crate-split.md](06-rust-crate-split.md) | the agreed process and crate split: entry points, internal crates, boundaries, MCP call path |
| [07-reconnect-backfill.md](07-reconnect-backfill.md) | Rust-only event gap recovery: message API backfill, dedupe, and gate |
| [08-comms-and-mcp.md](08-comms-and-mcp.md) | interfaces, the OpenAI rejection, MCP topology, shared crates, command layer, naming |
| [09-permission-reply-routing.md](09-permission-reply-routing.md) | permission replies bound to the pushed ask; registry, codes, restart, and tests |
| [10-deploy-mode.md](10-deploy-mode.md) | file ownership, the relay root, and VPN mode switching without an image rebuild |
| [11-auth-bootstrap.md](11-auth-bootstrap.md) | the one principal, the wildcard row, and the token file written by `ntfy-auth` |
| [12-control-path.md](12-control-path.md) | the loopback control endpoint, topic edits, stop, the CLI, and the Herdr executor route |
| [13-network-vpn-switching.md](13-network-vpn-switching.md) | the no-entanglement standard: profile record, direct and proxy exposure, VPN-generic switching, no host route or elevation |
| [14-security-firewall.md](14-security-firewall.md) | the host firewall standard: the Windows prompt, the optional tight rule, exposure, threat model and anti-patterns |
| [15-traffic-hashing.md](15-traffic-hashing.md) | traffic-integrity hashing: the BLAKE3 value, JSON `bodyHash` carriers on the control endpoint, pinned vectors, tests and open relay items |
| [16-webstack-io.md](16-webstack-io.md) | the relay-to-webstack route: gatehouse MCP peer, strict `bodyHash` head-field carrier, defence stages, config and repoint |
| [17-files-and-writes.md](17-files-and-writes.md) | every file the relay creates, rewrites, appends and stages as a temp file, the files it only reads, and the per-event write counts |

## Design rules

1. The agentic framework never talks to the ntfy server. It exchanges text and files with the phone only through the relay. Outbound, the relay subscribes to the framework event stream and publishes to ntfy. Inbound, the relay subscribes to ntfy and delivers prompts, permission replies, and files into the framework session API. The MCP server is part of the relay, so other programs reach the relay MCP server through stdio, and the framework through its HTTP API.
2. Three runtime entities: the ntfy phone app, the ntfy server, and the relay. The relay contains the MCP server; the framework installs no plugin.
3. The relay is the only host-side publisher for turn text, and `ntfy-relay mcp` is the one request-scoped exception: it reads the same token and publishes a file when the agent asks. A direct-publish plugin or any other second publisher is rejected; it would double every push.
4. The framework is reached only through its HTTP API and service registration. The relay owns its config, tokens, state, journal, and log in one install root; no relay file lives in the framework config directories.
   5. A network switch changes the active profile in `ntfy-deploy.json` and the relay process is not restarted; on a native root only the ntfy child restarts when the base URL changes, and on a container root apply recreates the container when the env values differ. It never edits the relay config, restarts the relay, changes the token, or writes host network state. It never writes a host firewall rule; the optional tight rule is user-owned and recorded in `14`. In both supported backends the relay reaches ntfy over loopback. On a native root its edge binds the active direct interface address, or a proxy profile leaves the public path to the VPN client's forwarder.
   On a container root there is no edge and no front; the Docker publish is the host listener and a direct profile is refused by deploy with exit 2.
6. Toward the bridge and any other program behind a `bridge:` suffix, the relay only carries, queues, delivers and publishes JSON objects and validates the JSON fields, resolves the delivery target, and refuses a target it cannot deliver to, and does nothing more. It never interprets the suffix, `action`, `args` or meaning of the JSON fields, and never decides allow, deny, gate or policy; the program behind the suffix interprets and decides. Field validation and target resolution are delivery work, not interpretation. The phone path to OpenCode is unchanged, and no phone path through ntfy to the bridge or another program behind a `bridge:` suffix exists today; open work 10.21 is deferred and not built.

## File ownership

Each product owns its files. The relay root holds the relay config, tokens, deploy data, state, asks registry, journal, and logs. OpenCode is a runtime dependency reached only through its service registration and HTTP API; no relay-owned file lives under `~/.config/opencode` or `~/.local/state/opencode`.

- One path only. The move to the relay root has no fallback read, no dual config, and no compatibility shim.
- The old paths are deleted in the same change that introduces the root.
- No new cross-product file dependency is allowed for convenience. A design that needs one is rejected before code.
- The deploy helper in `10` reads no OpenCode file and never edits an existing relay config outside `install`, which writes a default when the file is missing and migrates the native backend once.

## Process supervision

The relay is one process among several. Two install states are accepted. Standalone, the one logon task starts the relay through `ensure`, and the daemon supervises its own SSE and outbound tasks. Managed, an external manager runs `<root>\ntfy-relay.exe run` directly, stops it with `ntfy-admin stop`, and owns the container in the container backend; on a native root the relay owns the ntfy child and the manager starts only the relay. `install --no-autostart` removes the relay autostart and writes `ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, and plain `install` restores the one entry. Both install states keep one binary, root, config, lock, token path and status output. The managed install state is implemented; `AGENT-NOTES-NTFY.md` is the decision record.

- Start order in a managed root: on a container root, the Docker daemon, container health, OpenCode when available, then the relay. On a native root, the relay first; the relay starts its ntfy child, and OpenCode is a separate managed child. The manager is the only gate.
- The external manager's readiness gate is split: ownership from the lock `pid` and `exe` against the live child, `phase=ready` for dependents, and the heartbeat age for health, below the manager's `staleAfterMs` (660000 ms, the default and the floor). `starting` is a wait state. A dropped SSE belongs to the relay supervisor.
- The container gate is `ntfy-deploy status`: exit 0 requires the container running, a loopback health body of `"healthy":true`, and a reachable proxy forwarder; exit 2 means a missing or invalid record, 3 unhealthy, 4 a failed platform command. The manager waits for the Docker daemon (`docker info`), then runs `ntfy-deploy apply`. On a native root the same command accepts a 200 with `"healthy":true` or a 503 with `"healthy":false` from the asleep front, checks the active direct listener or proxy forwarder, and runs no docker command.
- `status` prints the config, lock, state and log tail, then twelve read-only rows with PASS, FAIL, or SKIP; it starts nothing and exits 0 when the config loads, regardless of the row verdicts; a missing or invalid config exits 1. Its own start tolerates a missing or stale OpenCode registration: one WARN, a degraded start, and a reload when OpenCode appears.
- Stop order: relay, then OpenCode, then the container. The manager runs `ntfy-admin stop` with a 15-second grace and then ends the group; the container is the manager's to stop in a managed container root, with `docker stop` last. Standalone, the relay project owns it through `ntfy-deploy` and the Docker restart policy. A native root stops ntfy with the relay; there is no separate container step.
- Boundary: the manager owns process lifecycle and cross-environment routing; the relay owns ntfy semantics, meaning the token, the subscription, the control verbs, and the outbound mapping.
- The division is fixed; the interface may grow. A manager reads `ntfy-relay status`, the lock file, the state file, the log, and the config. No manager definition files are written by this repository. OpenCode's `service.json` is read for the start order and belongs to OpenCode.

## Standalone project and the manager boundary

The relay is a standalone project. An external manager is a separate entity and a separate project: no shared code, no shared repository, no shared lifecycle, and no process owner inside the relay. The relay never imports, spawns, or assumes a manager. A manager starts the relay with `<root>\ntfy-relay.exe run`, stops it with `ntfy-admin stop`, and observes it through `ntfy-relay status`, the lock file, the state file, the log, and the config.

- Message exchange with clients beyond OpenCode is decided: no OpenAI-compatible endpoint. REST plus SSE is the control plane and MCP the action facade; `08` records the evaluation and what would reopen it.
- Any additional way for programs to exchange messages is additive: its own module behind a trait, with the inbound and outbound paths unchanged. `08` holds the MCP topology, the shared-crate rule, and the naming split.
- Every install state and backend obeys the standing rules: deny-all auth, one topic per project folder, link-safe text, one publisher, and no Google path.
- No manager-specific code ships in this repository; the manager design and its build plan stay in their own project.
