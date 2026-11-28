# Bridge and relay: relation

The bridge is the process and administration layer above the relay. The relay stays a standalone project that owns ntfy semantics. Two deployment shapes are accepted: standalone, where the OS autostart starts the relay through `ensure`, and bridge-managed, where the bridge owns the relay process and the ntfy container. The shape is install state, and both stay supported. The managed shape is accepted and not implemented; `AGENT-NOTES-2026-11-28.md` at the repository root is the record.

Source: `fotonAPIbridge-v2-specsheet.md` and `docs/service-control-contract.md` in the bridge project, relay specsheet 00 and 08, open work 10.6, and the relay decision record.

## Division of responsibility

| Concern | Bridge | Relay |
| --- | --- | --- |
| Process start, stop, restart | owner in a managed root | none |
| ntfy container lifecycle | owner in a managed root | never |
| ntfy token and publish | never | owner |
| ntfy subscription, filter, dedupe | never | owner |
| Inbound command verbs | never | owner |
| Outbound event mapping | never | owner |
| Cross-environment routing | open, see Routing | emits events only |
| Administrative state | owner | none |
| MCP stdio server | not a child | spawned per directory by OpenCode |

## Contracts

- The OS starts the bridge; it is never a child of anything it supervises.
- Start order: the Podman machine on Windows, container health, OpenCode when available, then the relay. The bridge owns that order.
- Stop order: relay, then OpenCode, then the container. The bridge stops the relay with `ntfy-admin stop` and a 20-second grace, then terminates the group it owns. In a managed root the container is the bridge's to stop, with `podman stop` last on environment shutdown; standalone, the relay project owns it through `ntfy-deploy` and the Podman restart policy.
- Readiness has three signals. Ownership: the child is alive and the lock `pid` and `exe` match it, with `started` as a secondary check at a 30-second tolerance. Dependents: `phase=ready` in the lock, set on the first accepted subscription or immediately for an empty topic list, and not reset on a disconnect. Health: the heartbeat age stays below `staleAfterMs`, 660000 ms by default with a 10-minute floor, derived from `logging.heartbeatMinutes` when the config path is declared. `starting` is a wait state, used while the token is missing or no subscription exists yet. The bridge applies its ready timeout and does not restart early, and a dropped SSE stays the relay supervisor's concern.
- `ntfy-relay status` is a read-only snapshot and plays no part in the readiness verdict. It prints the config, lock, state and last log line, then ten rows: `podman-binary`, `podman-machine`, `container-present`, `container-health`, `tailscale-serve`, `loopback-portproxy`, `relay-root-clean`, `https-health`, `elevated`, and `acl`. It exits 0 regardless.
- The relay's only HTTP is a loopback control endpoint for its own CLI. The bridge does not call the endpoint directly; it runs `ntfy-admin stop`, which posts to it. The bridge reads `ntfy-relay status`, the lock file, the state file, the log, and the config, and never opens the endpoint token or the ntfy token.
- The heartbeat line is `heartbeat topics=<n> lastEventAge=<seconds> queue=<n>`, written every `logging.heartbeatMinutes` (default 5). The first line appears one interval after start, `lastEventAge=-1` means no event yet, and a relay waiting for its token writes none. Queue depth and event age describe health; readiness is the phase.
- The state file holds routing state; it has no message queue. `pending` is the one-shot target session id and `pendingAt` its time; `lastAt` is when the topic last accepted a prompt; `lastTime` is the ntfy time of the last processed message. A reader that takes `pending` for queue depth takes the wrong field.
- `/v1/health` on port 8810 is the ntfy container's endpoint. The container gate is `ntfy-deploy status`: exit 0 requires HTTP 200 with `"healthy":true` in the body, exit 2 means a missing or invalid deploy config, 3 unhealthy, and 4 a failed platform command. This body check is accepted and not implemented; the command checks the status code alone today.
- The bridge prepares the container in order: `podman machine start`, a wait for `podman info`, then `ntfy-deploy apply`. Apply reuses a healthy matching container and reports `container state: reused`; a stopped or unhealthy container is recreated and health is awaited for up to about 90 seconds. Apply does not start the Podman machine.
- OpenCode's `service.json` is read for the start order and belongs to OpenCode. The relay's own start reads it because its API client is built from it; a missing or stale registration logs one WARN, starts degraded on a placeholder client, and reloads when OpenCode appears.
- The bridge never calls the ntfy API, never holds the ntfy token, and takes no part in the routing-state lease. Start and stop need no token.
- The relay's internal supervisor (SSE and outbound tasks) and the bridge's process supervisor are separate layers. Neither reaches into the other.
- Separate projects: no shared code, repository, or lifecycle. No bridge logic in the relay and no relay logic in the bridge.

## Deployment shapes

Standalone is the live shape today. `ntfy-deploy install` places four binaries, writes missing configs, registers the logon task and the watchdog task, and starts the relay; `remove` stops it and deletes the entries. The container is started by `apply` and returns through `unless-stopped` and `podman-restart.service`.

Managed is accepted and not implemented. `ntfy-deploy install --no-autostart` removes both tasks and the VBS on Windows or the three units on Linux, writes `<root>\ntfy-relay-managed.json` as `{"version":1,"mode":"managed","by":"bridge"}`, stops a live relay and skips the start. Plain `install` deletes the marker and restores autostart. The bridge runs `<root>\ntfy-relay.exe run` directly with null handles and never calls `ensure`; `ensure` prints `managed` and starts nothing while the marker is present. A `run` that finds another relay holding the lock exits 4. A relay the bridge did not start is foreign: it is reported with its pid and left alone, with no adoption and no kill.

`ntfy-deploy install` writes `<root>/bridge/relay.json` and `<root>/bridge/ntfy-container.json` with absolute paths and the 30-second status timeout, and prints the directory. It never edits the bridge config. `foton-bridge definitions add <path>` registers the directory once the bridge command ships; until then the operator adds it to the `definitions` array by hand, and the bridge loads each file by `id`. The handoff is a planned stop, `install --no-autostart`, then the bridge start. The bridge record wins for ownership and the marker is the relay's local autostart state; if the two disagree, report the mismatch and run the install with the matching mode before starting. A managed install runs with the bridge stopped, because stopping the relay under a live bridge triggers its restart.

## Routing

Routing ownership is unresolved. Two models exist: the bridge tells the relay where to send output, or the relay decides an output has several consumers and emits accordingly. The invariant either way is one router per concern. The current leaning is relay emits, bridge delivers, but it is not accepted. The choice gates cross-environment work, which is step 3 of the bridge build order; local supervision and starting the relay in dependency order do not depend on it.

The data plane stays local: cached routes, and administrative traffic separate from message traffic, so an alpha election cannot interrupt a push or a prompt.

## Administrative state

- The bridge owns the child registry, desired state, routes, capability map, health summaries, and versions.
- Each bridge writes its own local records; one active alpha writes shared administrative records. The store is likely JSON over REST, with increasing record versions. Peer records reconcile when reachable, and verified local process state beats a stale replica.
- The alpha is fenced by a lease. Shared writes pause while the lease cannot be confirmed. Election and lease rules are open.
- Dormancy is distinct from death. Administrative state survives; buffers, sessions, and in-flight work do not. On wake, services start in dependency order.
- Secrets are not stored in plaintext. Token distribution is open; the relay and MCP read tokens from local files today.

## Current state

The managed shape is accepted, with no code yet. The live install is standalone: the logon task and the watchdog start the relay, and nothing above the relay owns the process. The managed shape replaces that pid-only reconcile and the reboot race. MCP stays with OpenCode: it is spawned per directory and is not a bridge child.

Open: routing ownership, alpha election and lease, dormancy semantics, the database shape, and the bridge config registration. The container owner and the stop route are decided.
