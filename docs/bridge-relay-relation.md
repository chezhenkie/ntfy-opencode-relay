# Bridge and relay: relation

Revised 2026-12-04: ntfy is native and owned by the relay; the bridge starts the relay, not ntfy. The container and machine parts below are historical. See `relay-front-plan.md`.

The bridge is the process and administration layer above the relay. The relay stays a standalone project that owns ntfy semantics. Two deployment shapes are accepted: standalone, where the OS autostart starts the relay through `ensure` and the relay owns the container, and bridge-managed, where the bridge starts at boot and owns the machine, the ntfy container, OpenCode and the relay. Both stay supported.

## Target in the reference config

Planned, not built. The bridge project's `RELAY-SLEEPER.md` is the bridge-side decision record.

- In bridge mode the bridge is the only startup process. The OS task or service starts it directly; there is no separate sleeper above it. The relay is the sleeper front.
- In bridge mode the bridge owns start and stop for the Podman machine or Docker, the ntfy container, OpenCode and the relay. At boot it starts the relay first and leaves the services down; on idle it stops OpenCode, the container and the machine. The bridge and the relay stay up.
- The relay holds `[::1]:8810` permanently; the container publishes 8811; the relay proxies. The port never changes owner.
- In bridge mode the relay is hands-off for lifecycle: it never starts or stops a machine or container. It reports a phone request and follows the bridge's decision. In standalone mode the relay runs its power module for the chosen mode.
- In bridge mode the bridge owns the TTL and the wake policy. The TTL is minutes, 0 = never, default 35. Standalone, the relay owns the TTL through deploy config, a flag or the TUI.
- The relay carries a dedicated control topic outside `projectRoots`; the front serves it while asleep and the relay subscribes to it when awake. `/wake`, `/status` and `/sleep` are relay-level.
- A project publish wakes and is held; a relay-topic message is handled locally unless it is `/wake`; subscription, health and UI requests get 503 and never wake. The bridge may override the policy.
- Readiness has two signals: `front` (the listener answers) and `subscribed` (the control or a project topic). While asleep the front is up and the subscription absent by design; the heartbeat gate applies only while awake.
- The machine step is Podman on Windows only. Linux Podman is daemonless: in bridge mode the bridge starts and stops the container only; standalone, the relay's power module does. The Docker engine or Desktop is a host service, assumed running until its start/stop ownership is decided.
- Relay to bridge: phone message and activity events, OpenCode and ntfy stats. Bridge to relay: wake, hold, forward or stop decisions, and push or prompt tasks. The bridge never reads the token.
- Standalone installs choose a lifecycle mode: hands-off, container or full. Full checks for other running containers before a machine stop; the check is a snapshot, not a guarantee.

## Division of responsibility

The table describes bridge mode. Standalone, the relay is the startup task and owns the container; the chosen mode decides whether it also owns the machine.

| Concern | Bridge | Relay |
| --- | --- | --- |
| Process start, stop, restart (bridge mode) | owner: machine, container, OpenCode, relay | none |
| ntfy container lifecycle (bridge mode) | owner | never |
| ntfy front on 8810 | never | owner |
| ntfy token and publish | never | owner |
| ntfy subscription, filter, dedupe | never | owner |
| Inbound command verbs | never | owner |
| Outbound event mapping | never | owner |
| Stats to the bridge | receives | emits |
| Push and prompt tasks | sends | executes |
| TTL and wake policy | owner in a managed root | none |
| Administrative state | owner | none |
| MCP stdio server | not a child | spawned per directory by OpenCode |

## Contracts

- In bridge mode the OS starts the bridge; it is never a child of a service. Standalone, the OS autostart starts the relay and no bridge is present.
- Bridge mode boot order: the OS starts the bridge, the bridge starts the relay first and leaves the services down. Wake order: the Podman machine on Windows, container health, then OpenCode; the relay is already up. Stop order: relay, OpenCode, container, machine. The bridge owns that order.
- Standalone boot order: the autostart starts the relay; the relay starts the container, and in full mode the machine, per its mode.
- The bridge stops the relay with `ntfy-admin stop` and a 20 second grace. It reads the lock, state, log and config and never opens the endpoint token or the ntfy token.
- Readiness: child alive, lock `pid` and `exe` match, `started` within 30 seconds; the front answers; `phase=ready` means the control or a project topic is subscribed. The heartbeat gate applies only while awake; an asleep front is healthy by design. `ntfy-relay status` is a snapshot, not a gate.
- The relay's only HTTP control is a loopback endpoint for its own CLI. The bridge does not call it; it runs `ntfy-admin stop`.
- The relay front answers `/v1/health` on 8810. The container health and `/v1/health` on 8811 are the container's. `ntfy-deploy status` probes the front listener on a native root and the container target on a container root.
- OpenCode is a managed child in this shape. The bridge starts it on a wake and stops it on idle. The relay reads `service.json`; if OpenCode is absent it starts degraded, logs one warning and reloads when OpenCode appears.
- The bridge prepares the container: machine start, `podman info`, `ntfy-deploy apply`, `ntfy-deploy status`. Apply publishes 8811 and does not start the machine. A Linux Podman host has no machine; a Docker host has a host engine, assumed running, and no machine step.
- After the start the relay polls the container state, the health on 8811 and the OpenCode registration, caches the result and reports changes plus a heartbeat to the bridge. The bridge uses that report; it does not poll the runtime in bridge mode. `ntfy-deploy status` stays a one-shot gate in the start path.
- In bridge mode the relay never starts or stops the machine or the container; the bridge does. In standalone mode the relay's power module does, per its mode. The bridge never calls the ntfy API and never holds the token.
- The relay's internal supervisor and the bridge's process supervisor are separate layers. Separate projects: no shared code, repository or lifecycle.

## Front

In bridge mode a phone request that reaches 8810 starts the services. The relay checks the token, tells the bridge, and holds the request while the bridge starts the missing services in order: the Podman machine on Windows (none under Docker), the ntfy container through `ntfy-deploy apply`, then OpenCode. The relay is already up and is not restarted. It forwards the request when the container health on 8811 answers and, for a prompt, OpenCode is ready. Past the cap it returns 503 with `Retry-After: 30`; a refused wake and an unauthenticated request change no state. Subscription traffic while asleep gets the same 503; phone push is dead by design and the phone's reconnect backoff handles it. Held posts are not spooled.

Standalone, the relay's power module starts the container in container mode and the machine too in full mode; hands-off starts nothing and the front answers 503 while the container is down.

The relay control topic is served by the front itself while asleep and by the relay subscription when awake; `/wake` is the explicit wake call. A project publish is the normal wake call and is held.

The relay's own client uses `127.0.0.1:8811` directly, so its publishes and health probes do not count as phone activity. The MCP is an external publisher: it keeps its token, uses 8810, never 8811, and re-reads the token on a 401 or per call so a rotation needs no reload.

## Routing

In bridge mode, routing ownership is closed: the bridge decides, the relay executes. The relay emits events and executes push or prompt tasks; the bridge owns the decision and delivery policy. Standalone, the relay decides and executes locally. The data plane stays local: cached routes, and administrative traffic separate from message traffic.

## Current state

The managed shape is implemented and released in 0.6.14. The live root is standalone and native: the relay owns ntfy on 8811 and runs the front on 8810, so the container restart policy no longer carries the live path. The native route and mode commands are built: `ntfy-deploy apply`, `status` and `mode` read `ntfy.native` and `front.listen` and reconcile the portproxy to the front without touching the relay. The bridge controller, the OpenCode child start and the standalone power module are not built. The relation above is the target; the container shape remains supported. Source: `relay-front-plan.md`, the bridge decision record, relay specsheet 00 and 08, and open work 10.6.

## Open

Native TTL and modes; OpenCode start on every wake or prompts only; the relay control topic name and command set; the relay's poll interval and report thresholds. The phone backoff is measured at 5 to 120 seconds with `Retry-After` ignored. The detail is in `relay-front-plan.md`.
