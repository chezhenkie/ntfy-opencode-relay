# Rust crate split

Status: agreed process and crate split, implemented and live. `core`, `ntfy`, `opencode`, `inbound`, `outbound`, `native`, `control`, `web`, `herdr`, and `app` build `ntfy-relay run|mcp|ensure|status`; `deploy` builds `ntfy-deploy`; `auth` builds `ntfy-auth`; `admin` builds `ntfy-admin`. `control` is the shared library for the relay and the CLI (`12`): types, root policy, runtime file, pid liveness, listener, and client. The daemon owns both directions and the MCP stdio server shares the build. The design context is in `03-rust-relay-merge.md`; open questions stay in `04-rust-relay-decisions.md`; the porting pitfalls are in `05-js-to-rust-pitfalls.md`; deployment modes are in `10`; the auth bootstrap is in `11`.

The implementation has two layers: shipped entry points and internal crates, with the traits between them.

## Shipped entry points

The relay is one binary with four subcommands. Three one-shot tools sit beside it: `ntfy-deploy` for install, the container and the network profile (`10`), `ntfy-auth` for the auth bootstrap (`11`), and `ntfy-admin` for the control endpoint (`12`). Only `ntfy-admin` talks to the running daemon; none shares its runtime state.

- `ntfy-relay run` is the daemon. It is the only long-running process and owns the lock, config, token, state, supervisor, and logging.
- `ntfy-relay mcp` is the stdio MCP server. OpenCode spawns it per directory with `mcp` as the argument; the process working directory is the project root. Short-lived, `send_file` always listed and `ask` and `result` listed only while the web route is active, no daemon dependency.
- `ntfy-relay ensure` is the one-shot start step. It prints `managed` in a managed root and `disabled` in a disabled config, stopping a live relay; otherwise it exits 0 when the lock names a live relay, printing `running pid=<n>` when the lock phase is `ready` and `starting pid=<n>` before that, or starts the daemon detached from itself and waits up to 60 s for the lock. A child that exits first is reported at once. It writes one line to `<root>\logs\relay-ensure.log` per start or failure and stays silent while the relay is alive. The scheduled task names it directly.
- `ntfy-relay status` is one-shot and read-only. It prints the config, lock, state, and log tail, then the platform rows: docker binary and daemon, container presence and health, the native backend and its front, the active network profile's edge listener or forwarder, legacy relay files, the health endpoint, the elevated flag, and the install root's ACL. Each row reads PASS, FAIL, or SKIP, and exit 0 is a report rather than a verdict. On a native root the container rows are SKIP, the native and front rows take their place, `edge` connects the active direct interface address, `forwarder` connects a proxy public name, and a front holding ntfy asleep passes the health row with `asleep`. `edge` and `forwarder` read the network record beside the relay config; a missing or invalid record reads SKIP. The installer's logon task is the step that starts things; `status` starts nothing.

One binary, because version skew between the daemon and the MCP tool must not occur. The MCP tool names, input JSON fields and behavior and the outbound policy must be the same build. If a separate `ntfy-mcp.exe` is ever wanted, it is a second `[[bin]]` target; the crates do not change.

No separate inbound and outbound executables. Two locks, two configs, two logs, and split state would be needed for isolation the supervisor already gives. This settles row 7 in favor of one process.

On Windows the binary ships as a windowless (GUI-subsystem) build. No console is allocated, so the logon task names `ntfy-relay.exe ensure` directly; there is no script layer and no periodic watchdog. The task starts no Docker process, and a native relay starts its own ntfy child. `mcp` stdio and redirected log output work unchanged. The cost is that a hand-started daemon receives no Ctrl+C, so it is stopped by pid: `Stop-Process -Id <pid>` on Windows, `kill <pid>` on Linux. The user manual states the stop path for each OS.

The liveness and startup scripts fold into the same binary: a short-lived `ensure` subcommand does the start check and detached start (live since 0.5.0), `status` absorbs the startup check's reporting (live since 0.5.1), and since 0.6.0 `ntfy-deploy install` writes and repairs the Windows task or the systemd user unit while its logon entry runs `ensure`. A native relay starts its own ntfy child; a container root relies on `unless-stopped`, restored by the Docker daemon. The start action belongs to the boot entry, never to `status`.

## Internal crates

```text
rust/
  Cargo.toml, Cargo.lock, rust-toolchain.toml
  crates/
    core/       lib: config, topic, link-safe, state store, clock, adapter trait, text budgets
    ntfy/       lib: HTTP client, publish text and file, SSE parser, attachment fetch, header encoding
    opencode/   lib: API client, event stream, event types, discovery, adapter impl
    inbound/    lib: filter, dedupe, queue, routing, control, prompting, inbox prune
    outbound/   lib: turn tracker, file scan, permission and question mapping, manual send, seen journal, backfill, event dedupe
    control/    lib: endpoint types, root policy, runtime file, pid liveness, blocking client
    web/        lib: gatehouse MCP peer client, transport seam, strict bodyHash carrier, defence stage hooks
    native/     lib: ntfy pin, archive verify and extract, server config, ntfy child, front listener, profile record
    herdr/      lib: Herdr method dispatch, capped subprocess runner, typed errors
    app/        bin: CLI, supervisor, lock, logging, signal handling, MCP stdio loop
    deploy/     bin: ntfy-deploy, deploy config, container apply or native route, network mode
    auth/       bin: ntfy-auth, auth config, user, wildcard row, and token bootstrap
    admin/      bin: ntfy-admin, control CLI: topics, add, remove, status, stop, mode
```

Dependency direction:

```text
app      -> inbound, outbound, opencode, ntfy, control, native, web, herdr, core
control  -> core
web      -> core, control
inbound  -> core
outbound -> core, ntfy, opencode
opencode -> core
admin    -> control
ntfy     -> core
native   -> none
herdr    -> none
core     -> none
deploy   -> native
auth     -> native
```

`auth` links `native` because a native root starts the pinned server once to create `auth.db`; the binary carries the archive and HTTP code for that one-shot start.

`inbound` does not depend on `opencode`. It calls the `core::adapter::SessionApi` trait; `app` injects the OpenCode implementation. That trait is the pi/omp boundary the spec already requires. `outbound` stays OpenCode-specific because turn text, permission asks, and the question tool are OpenCode event JSON fields; a generic event trait would leak immediately.

The `ntfy-forwarder` plugin and its loopback ingest were removed in 0.7.4. Outbound now has one feed, `/api/event`, and recovers completed text from `GET /api/session/{id}/message` after a gap or a start; one seen journal covers event ids and assistant message ids.

## What each boundary owns

- `core` is the only place link-safe and the TLD table live. The daemon, the MCP tool, and every ack call the same function. The generated Rust table is checked in; `npm run tlds` compares it to the text source.
- `ntfy` owns publish and fetch requests, not policy. No topic derivation, no link safety, no byte budgets set by the sending code. It takes bytes and headers, and keeps the plugin title and message caps because they are part of the serialized request. The three publish styles are explicit here.
- `opencode` owns the API and the event types, not the mapping. `outbound` maps events to pushes; the tests that parse recorded event fixtures are here.
- `inbound` owns the control table, confirm holds, and cooldowns. Modules, not crates.
- `herdr` owns the Herdr method table and the subprocess runner, not policy: it runs one method and returns typed errors or data. `app` exposes it on the control route in `12`. It depends on no workspace crate.
- `app` is the composition root: CLI, lock, supervisor, logging, signals, MCP protocol, the ntfy subscription and reconnect, the message loop, ack and error publishes, and the inbox budget.
- `control` owns the control endpoint routes and JSON field format, the root policy, and the runtime file. The config write and the discovery trigger stay in `app`.
  - `deploy` and `auth` are standalone binaries. `deploy` links `native` for the pinned ntfy binary it places and the shared network record types; otherwise both own their config in the relay root. `deploy` reads `ntfy-relay.json` for the backend (`ntfy.native` and `front.listen`) and no other key for that decision; `install` writes a default `ntfy-relay.json` when the file is missing and migrates the native backend once, and deploy never reads an OpenCode file. It owns `ntfy-deploy.json`, the profile record and the container block, and it creates or reconciles the container on a container root.
  On a native root it writes the active profile and `ntfy-deploy status` reports health; the relay edge binds the direct interface address. It writes no host network state (no route, portproxy row, firewall rule or DNS record, and no elevation; its own sockets and the Docker publish on a container root are the allowed binds) and never elevates; `auth` owns the principal, its row, and the token file; `admin` owns the command line over the control endpoint and links `control` only.

## The control crate and its CLI

The `control` crate carries the response body format and error codes, the project-root policy, the runtime file, pid liveness, the listener, and a blocking client. The daemon serves the listener; the config write and the discovery trigger are injected by `app`. The relay owns the config write and the discovery reload for the changes it can apply itself; `ntfy-admin` is a CLI that talks to the relay only. Dependencies: `app -> control`, `admin -> control`, `control -> core`. `control` adds no binary, and `deploy` stays the separate host helper (`10`); no command elevates. The transport, file, response body format, and topic policy are fixed in `12`.

## The MCP call path

`ntfy-relay mcp` publishes directly through `core` and `ntfy`, not through the daemon. Three reasons:

- A user-requested send must not be dropped by the outbound queue's overflow policy.
- No local IPC server, no discovery file, no second way to authenticate.
- The tool works when the daemon is down.

Cost: a second token read and a second publisher. Both use the same policy code, so there is no drift. Project confinement comes from the configured `projectRoots` entries, not from MCP scoping, so row 2 loses its scoping risk; rendering, tool naming and schema, and exit on stdin EOF are covered by the MCP integration tests.

`outbound::files::send_file` is the library function the MCP loop calls. It enforces canonical path, a 15 MiB (15,728,640-byte) cap, `oc-out,oc-manual`, and link-safe message. The protocol layer stays thin.

Live since 2026-11-11: `mcp.servers.ntfy` runs the binary with `mcp`, `cwd: "."`, and `codemode: false`; a permission allow matches `ntfy_send_file`. An agent call returned the plugin's `Sent ...` text and one `oc-out,oc-manual` push. One process per directory means a directory outside `projectRoots` gets refusals, not publishes.

## Modules

Control, state, link-safe, MCP protocol, prune, and the TLD generator stay modules. A `test-support` crate appears only when a second crate duplicates the fake clock or fake ntfy server, not before.

The split is settled. The direct MCP publish would change only if a user-requested send ever needs the daemon queue.
