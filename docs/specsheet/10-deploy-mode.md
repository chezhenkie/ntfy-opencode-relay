# 10-deploy-mode.md - deployment ownership and the deploy helper

## Header

- Status: spec final. Network switching is the standard in `13-network-vpn-switching.md`; the 0.7.4 portproxy model is retired.
- Scope: one cross-platform helper, `ntfy-deploy`, that owns the profile record and the container block, creates the first record with `init`, switches the active profile with `mode`, edits profiles with `profile`, and places the binaries with `install`.
- Related: `00-overview.md` (file ownership), `06-rust-crate-split.md` (crate boundaries), `13-network-vpn-switching.md` (network standard), `docs\https.md` (proxy route), `docs\switching-networks-user-manual.md` (operator workflow).

## Ownership rule

Each product owns its files. The relay root holds the relay config, token files, deploy record, state, asks registry, journal, and logs. No relay-owned file lives under `~/.config/opencode` or `~/.local/state/opencode`. OpenCode is reached only through its service registration and HTTP API at runtime.

- One path only. No fallback reads, no dual config, no compatibility shim, no legacy path check.
- The deploy tool reads no OpenCode file and calls no OpenCode endpoint.
- `ntfy-deploy` writes no host network state: no route, portproxy row, firewall rule or DNS record. It never elevates. The installer writes the one startup entry and the root variable; those are install state, not network state.

## Install root

- Windows: the directory holding `ntfy-relay.exe`, by default `%LOCALAPPDATA%\ntfy-relay\` or the path in `NTFY_RELAY_HOME`.
- Linux: the install directory holding the binary.
- Override for staging and tests: `NTFY_RELAY_HOME`. A Windows install sets it to the install root; a Linux install leaves it unset, so the installer-to-runtime split in the next bullet applies unless the variable is set. Resolution is strict, and a missing root fails without a fallback.
- Root resolution by command: `install` and `remove` use `NTFY_RELAY_HOME`, else the platform default (`%LOCALAPPDATA%\ntfy-relay` on Windows, `~/.local/share/ntfy-relay` on Linux). `run`, `status`, `mode`, `profile`, `apply`, `auth` and `admin` use `NTFY_RELAY_HOME`, else the directory holding the running binary. A manager that starts `run` from a release folder must set `NTFY_RELAY_HOME` or run the installed binary.
- No file in this root is tracked in git. Tokens are `0600` on Unix. On Windows the token, configs, and runtime file rely on the root's inherited per-user ACLs, so the root must sit under `%LOCALAPPDATA%`; `install` warns when it does not, and the `ntfy-relay status` `acl` row names the root.

Contents:

| file | purpose |
|---|---|
| `ntfy-relay.json` | daemon config |
| `ntfy-deploy.json` | network profile record plus the container block |
| `ntfy-auth.json` | auth bootstrap config for spec 11 |
| `ntfy-token.txt` | the only token, read by the daemon and the MCP; the app keeps its copy |
| `ntfy-relay-state.json` | routing hints, state |
| `ntfy-relay-asks.json` | ask registry |
| `ntfy-relay-forms.json` | pushed question forms (tombstones stay in memory) |
| `ntfy-relay-endpoint.json` | control endpoint port and per-process token |
| `ntfy-relay-seen.jsonl` | journal |
| `ntfy-relay.log` | daemon log |

## Profile record

`ntfy-deploy.json` holds the network record from `13`:

```json
{
  "version": 1,
  "active": "vpn",
  "profiles": [
    { "id": "tailscale", "kind": "proxy", "url": "https://<name>.ts.net", "target": "127.0.0.1:8810" },
    { "id": "vpn", "kind": "direct", "interface": "<vpn-interface>", "port": 8810 },
    { "id": "lan", "kind": "direct", "interface": "<lan-interface>", "port": 8810 }
  ]
}
```

- `active` names one profile. A switch changes only this field.
- A `direct` profile stores the operating system's interface name and the port; never an address and never an IP.
- A `proxy` profile stores the public URL and the loopback target the VPN client forwards to. The target must be loopback; on a native root it must match the front listener, and on a container root it must be the platform loopback address (`[::1]` on Windows, `127.0.0.1` on Linux) on the target's own port.
- `profile add|remove|list` edits the list. The active profile and the last profile cannot be removed.
- On a native root the relay daemon selects the active profile at startup among the stored profiles in record order (spec 13): it writes `active` to the first available stored profile when that differs, logs `network: auto active <old> -> <new>`, and never adds or removes a profile.
- The record holds no secrets.

The same file may carry a `container` block. `init` and migration always write the default block, including on a native root; its presence does not select the backend. The backend comes only from `ntfy.native` in `ntfy-relay.json` (Backend section below):

```json
"container": {
  "name": "ntfy",
  "image": "localhost/ntfy:server",
  "cacheVolume": "ntfy-cache"
}
```

The network record is the source of the host port and the phone URL. The container block holds the container name, image reference, and cache volume. `name` and `cacheVolume` are 1 to 64 characters of letters, digits, dot, dash or underscore and start alphanumeric; `image` is a non-empty reference without whitespace and without a leading dash.

## Backend from the config file

The backend comes from `ntfy-relay.json` in the install root, read once per run:

- `ntfy.native` present means the relay owns the ntfy child and the loopback front. The relay edge binds the active direct profile's interface address; a proxy profile leaves the public path to the client forwarder. There is no container. Three front splits apply: deploy requires a parseable `front.listen` when `ntfy.native` is present but does not check that it is loopback; the relay loader requires a loopback `front.listen` when `front` is present and rejects `front` without `ntfy.native`; a native config without `front` runs no front and no edge, and deploy then exits 2.
- No `ntfy.native` keeps the container backend. A container root has no front and no edge: nothing in the relay binds a host listener, and the Docker publish is the host listener. It is proxy-only for that reason, not by preference: the container publishes `{port}:8080` on Windows (no host IP; the host reaches it at `[::1]:{port}`) and `127.0.0.1:{port}:8080` on Linux, and `apply` recreates it with the active proxy URL. A direct profile on a container root exits 2. Putting a TLS terminator or VPN forwarder in front of the container means pointing it at that published port; no front process is added.
- The file is never written by deploy. `install` writes it, `--migrate-native` rewrites it, and the relay reads it.

## Relay rules

The relay always talks to ntfy through loopback, in every profile:

- `ntfy.server`: `http://127.0.0.1:<port>`, which the config already permits on loopback.
- A switch never edits the relay config, never restarts the relay, and never changes the token.
- The relay's base URL follows the active profile: a proxy URL, or `http://<interface-address>:<port>` for a direct profile. On a native root ntfy reads it at start, so the relay rewrites `server.yml` and restarts only the child when it changes. On a container root the image bakes no `base-url`; `apply` recreates the container with `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY=true` at creation.
- The inbound attachment host list includes the active profile's public host or current interface addresses. The relay reads the record per attachment and never opens a connection to the deployment host.
- A switch does not stop or restart the relay process. On a native root the edge rebinds within a second, and only the ntfy child restarts when the base URL changes. On a container root there is no edge and no child: `mode` writes `active` then applies, and apply recreates the container when the env values differ.

## Control path

A manual switch is never started by the relay. The control `mode` action returns a validated plan with the profile name, the deploy path and the command vector; the operator runs `ntfy-deploy mode <name>` in the current console. The plan keeps the relay unprivileged. No switch needs Administrator or sudo, and no switch writes host state. The only relay-side write to `active` is the native startup auto-switch among stored profiles (spec 13), which runs once in the daemon process before the child base URL and the edge read the record.

## Container image contents

- `container\server.yml` drops `base-url` and `behind-proxy`. Every deployment supplies `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY` at container creation.
- The rest of the file stays baked: auth file, cache, attachments, deny-all default.
- A network switch recreates the container with the new proxy URL. It never rebuilds the image.
- A rebuild is needed for a new ntfy version or a change to the baked keys, and it never waits for a relay release.
- Build source: the tracked context holds the Dockerfile, `server.yml`, and `.dockerignore`. The Dockerfile is a standard one and `docker build` keeps its healthcheck. A build stage fetches the pinned ntfy release tarball and checks it against `NTFY_SHA256` before the binary enters a layer, so the tree holds no binary and no download step precedes the build. A version change updates `NTFY_VERSION` and `NTFY_SHA256` together.
- Engine: Docker only. The Dockerfile is standard, the saved archive is docker-archive, and `docker load` restores the `localhost/ntfy:server` tag. `ntfy-deploy`, `ntfy-auth`, `ntfy-relay status`, `tools\build-image.ps1` and `tools\rotate-token.ps1` drive the `docker` CLI. `NTFY_DOCKER_BIN` is honoured only by `ntfy-relay status` and `tools\build-image.ps1`; deploy, auth and rotate-token use the literal `docker` command.
- Reference: `localhost/ntfy:server`, plus `:latest` as an alias. When a rebuild keeps the tag, the image-ID rule in `apply` replaces the container on the next run.
- Distribution: no registry. A release ships one `docker save` archive per claimed architecture, named `ntfy-server-<ntfy version>-x86_64-docker.tar` and carrying the `server` tag and `latest`.
- Architecture: amd64 is claimed, and the pinned base digest and release checksum name it. Another architecture needs its own base digest and release checksum, and ships only after a live run on that architecture.

## Profiles

| | proxy | direct |
|---|---|---|
| record fields | `url`, `target` | `interface`, `port` |
| public listener | the VPN client's forwarder or TLS terminator | the relay edge on the interface address |
| loopback listener | native: the relay front; container: the Docker publish | native: the relay front |
| base URL | the profile `url` | `http://<address>:<port>` |
| phone network | the proxy network | the VPN or LAN |
| Windows container root | allowed; target `[::1]:<port>` | refused with exit 2 |
| Linux container root | allowed; target `127.0.0.1:<port>` | refused with exit 2 |

The tested examples are a Tailscale proxy, a Nord Meshnet direct interface, and a LAN direct interface. Any VPN with a forwarder uses `proxy`; any VPN that gives the host an interface address uses `direct`.

## Commands

`ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url> [--config <path>]`

- Writes the record once. `tailscale` writes a `proxy` profile with the HTTPS URL and the front's loopback target; `nord` and `lan` find the interface that owns the base URL address and write a `direct` profile with the interface name and port.
- Refuses with exit 2 when a valid record exists; creation uses an exclusive open.
- A file with the 0.7.4 fields (`mode`, `baseUrl`) is migrated once: the container block is kept, for `nord`/`lan` the direct interface is found from the current address (a `tailscale` migration builds the proxy profile), and the record replaces the old fields.
- Prints `config written: <path>` or `config migrated: <path>` and `next: ntfy-deploy apply`. It never touches the relay or the container.

`ntfy-deploy mode [<profile|tailscale|nord|lan>] [--config <path>] [--dry-run]`

- With no target it prints every profile in the record and its current state and reads one number; an empty line cancels and writes nothing.
- A target selects that profile. An unknown name exits 2 and lists the ids. `nord` selects the record's `vpn` profile.
- Writes `active` after proving the exact document parses, then applies, waits for the phone-facing health answer and prints the phone URL. The write comes first: a backend refusal in apply (a direct profile on a container root, exit 2) leaves `active` naming that profile, and later `apply` and `status` keep failing until a proxy profile is selected again.
- `--dry-run` prints the document and the health plan and writes nothing.
- The relay process and the front are not restarted; the ntfy child restarts when the base URL changes, and the edge follows the record. No elevation and no host command.

`ntfy-deploy apply [--config <path>] [--dry-run]`

- Validates the record and the backend.
- Native: waits for the active direct listener or the proxy loopback target to answer a health body. Apply reports a 503 with `"healthy":false` as the asleep front.
- Container: reuses a matching running container, otherwise recreates it with the proxy URL, the platform publish (Backend section) and hardening, then waits for `200` with `"healthy":true`.
- `--dry-run` prints the edge addresses or the container commands and changes nothing.

`ntfy-deploy status [--config <path>]`

- Prints the profile, kind, URL, platform, backend, interface and current addresses (direct) or target and forwarder (proxy), listener lines, health and `status: ok|unhealthy`.
- A direct profile is ok when the edge listener is present and the first answering address reports healthy or asleep; an earlier non-healthy answer keeps the profile unhealthy even if a later address answers healthy.
- A proxy profile is ok when the loopback target answers and the public name accepts a TCP connection.
- A container root is ok when the container runs, the loopback target answers HTTP 200 with `"healthy":true`, and the proxy forwarder is reachable.
- Exit codes: `0` ok, `2` invalid config, `3` unhealthy, `4` a platform command could not be run.

`ntfy-deploy profile list|add|remove [--config <path>]`

- `list` prints `id kind detail` for every profile.
- `add --id <id> --kind <direct|proxy>` takes `--interface` and `--port` (default 8810) for a direct profile, `--url` and `--target` for a proxy profile. The target defaults to the front's loopback listener.
- `remove <id>` refuses the active profile and the last profile.

## Installer

`ntfy-deploy install [--no-autostart] [--migrate-native] [--dry-run]` and `ntfy-deploy remove [--dry-run]`. No fifth binary: the installer is the deploy binary, run from the release folder that holds the four executables. It never creates a container, never runs the auth bootstrap, and never writes the deploy record; `init` is the only creation path. A root with no token is not an install failure: the relay waits for the token file, the installer discards the final `ensure` output and reports `relay: started` whether the relay was cold-started or already live. A native root needs `native/data/server.yml` before `ntfy-auth apply`; `install` writes the bootstrap file before it starts the relay, the relay rewrites it with the active base URL at start, and `ntfy-auth` answers `start the relay once` only when the file was removed or the root was not installed. Once the file exists, `ntfy-auth apply` attaches the token without a restart. Install and remove also delete the pre-0.7.4 `ntfy-relay-watchdog` task and the `ntfy-relay-watchdog.service` and `.timer` user units when their action or unit file names this root; an entry for another root is kept.

A fresh root gets the native backend: `ntfy.server` on `127.0.0.1:8811`, an `ntfy.native` block naming the pinned binary and `native/data`, a loopback `front` listener, and an `ntfy-auth.json` with the `native` block. A root whose config already exists keeps it; `--migrate-native` is the explicit move from the container backend.

`install --no-autostart` selects the managed install state: it removes the relay autostart, writes `ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, stops a live relay and skips the start, while plain `install` deletes the marker and restores the startup entry. The managed root is generic; any external process can own start and stop. No definition files are written by this repository.

Root: `NTFY_RELAY_HOME` when set, else `%LOCALAPPDATA%\ntfy-relay` on Windows and `~/.local/share/ntfy-relay` on Linux (the installer default; see Install root for the per-command split). Windows sets the user variable to the root with `setx` and skips it when `reg query HKCU\Environment` already holds the value. Linux leaves the variable unset; the relay finds its root beside the binary, so a Linux install must place the binaries in the installer root or set `NTFY_RELAY_HOME`.

Install:

1. Refuse when one of the four executables is missing beside the installer, before any change.
2. Copy an executable only when its bytes differ; keep the outgoing image as `<stem>.previous.exe` on Windows or `<name>.previous` on Linux, one generation. A failed copy restores the backup. A running MCP process can hold the canonical previous name as its own image, and that file cannot be deleted: the outgoing image then moves to the next free `<stem>.previous.N.exe` on Windows or `<name>.previous.N` on Linux, with N from 2 to 9, and the report names the file it used.
3. Place the pinned ntfy binary from the release's `native/` folder into `<root>/native/`. The archive and the extracted binary are checked against `rust/crates/native/ntfy-pin.json`; a matching binary is kept, and a mismatched archive or binary is refused with the current binary unchanged. A release without the archive prints `warning: native archive native/<file> is missing; ntfy is not installed` and places the four executables; a fresh native root then fails its relay start until a release with the archive is installed.
4. Write `ntfy-relay.json` and `ntfy-auth.json` only when absent; `--migrate-native` rewrites the existing configs instead. The relay config carries the native backend: server `http://127.0.0.1:8811`, `native` with the platform binary, `native/data` and `idleMinutes: 35`, `front.listen` as `[::1]:8810` on Windows and `127.0.0.1:8810` on Linux, outbound on and an empty root list. The auth config carries the same binary, `native/data/server.yml` and the `phone`/`*`/rw auth row. The installer never writes `ntfy-deploy.json`; `init` creates it once, `mode` and `profile` rewrite it, and the native relay startup auto-switch rewrites only `active` when the first available stored profile differs. After the configs and the native binary, write the bootstrap `<dataDir>/server.yml` before the relay start: `listen-http` from `ntfy.server`, the data folder from `ntfy.native.dataDir` or the defaults, deny-all auth, no signup, no `base-url` and no attachment keys. The file is staged as a sibling, synced and renamed into place; the relay replaces it at start. A relay config that cannot be parsed is reported as a warning and left to the relay. `--dry-run` reports `native: would write server.yml` and writes nothing.
5. Register the Windows startup task or the Linux unit for a standalone install. A managed install removes the startup entry for this root and writes the managed marker instead.
6. Stop the relay through the installed `ntfy-admin stop`; exit 0 stopped, 1 still running after the CLI's 15 s budget, and 3 no running relay are accepted. Then start a standalone relay with `ntfy-relay ensure`, with output discarded so a detached daemon cannot hold the installer's pipe open; a managed install starts nothing. A dry run does neither.

`--migrate-native` rewrites an existing root instead of keeping it: on a config without `ntfy.native`, `ntfy.server` moves to `127.0.0.1:8811`, the `native` block is added, and `front` is added only when absent; an already-native relay config is kept verbatim. `ntfy-auth.json` loses `container` and gains the native block. Every other key stays. A config that is not a JSON object stops the run with exit 2. The flag does not stop a container: stop the container that publishes the front port first, or the relay cannot bind it. After migration `apply`, `status` and `mode` read the native backend; the container code stays for a root that still has one.

Windows task: `ntfy-relay-startup`, a logon trigger bound to the current account, runs `<root>\ntfy-relay.exe ensure`. The release binary is GUI-subsystem, so no console window opens. The task uses the interactive token, least privilege, `IgnoreNew`, `StartWhenAvailable`, battery defaults and a ten minute limit. The installer generates the XML and registers the task with `schtasks /Create /TN <name> /XML <file> /F`, then removes the temp file. The file is UTF-16 LE with a BOM.

Linux unit in `~/.config/systemd/user/`: `ntfy-relay-startup.service` is a oneshot wanted by `default.target`; it runs `<root>/ntfy-relay ensure`. A native relay starts its own ntfy child; a container root relies on `unless-stopped`, restored by the Docker daemon, and `apply` stays a deploy step.

Two read-only probes decide it: `systemctl --version`, then `systemctl --user show-environment`. A host without systemd is not an install failure. When `systemctl --version` cannot run or exits non-zero, install writes no unit, runs no `systemctl`, reports `unit: skipped, no systemd (systemctl not found)` and `warning: no autostart, run ntfy-relay ensure after each boot`, places the binaries, starts the relay, and ends with `result: installed, without autostart`. When the binary answers but the user manager does not, install writes no unit, runs no enable or reload, reports `unit: skipped, no systemd user session (systemctl --user show-environment failed)` with the same warning, and ends the same way. Remove takes the same probes, skips the disable call and the reload, and deletes a unit file that is present.

Remove stops the relay through the installed admin, deletes the startup task or unit and the legacy watchdog entry when it names this root, deletes the unit file and reloads, deletes the four executables and their `.previous` copies, deletes `native/ntfy.exe` or `native/ntfy` with its `.previous` copy, and removes the Windows variable. It keeps every other file in the root: configs, token, state, asks, journal, log, `logs\`, and the native data folder with its auth database. A previous copy that a running MCP process still holds is reported as `kept` and does not fail the removal.

Exit codes: 0 ok, 2 refused or file failure, 4 platform command failed. `--dry-run` prints the plan and changes nothing.

## Platform behavior

Windows and Linux run the same edge:

- A direct profile: resolve the interface's current addresses, bind each on the profile port, forward to ntfy on loopback, close and rebind when the set changes.
- A proxy profile: no public listener; the front stays on loopback. Windows containers use `[::1]`; Linux containers use `127.0.0.1`.
- No `netsh`, no `iptables`, no `nft`, no `ufw`, no `firewall-cmd`, no route write, no DNS write and no firewall rule.
- A failure to bind (for example a retired portproxy row on the port) is logged by the relay and retried; the tool reports the profile unhealthy.

## Crate

- Internal crate `rust\crates\deploy`, package `ntfy-relay-deploy`, binary `ntfy-deploy`.
- Modules: `config` (record plus container block), `mode` (init, menu, switch, profile edit), `deploy` (plan, apply, health, container reconcile), `status` (profile health), `platform`, `backend`, `install`, `runner`.
- Workspace dependency: `native`, for the pin, the archive and the network record types. External dependencies: `serde` and `serde_json` only.
- `CommandRunner` trait with a real runner and a fake used by tests, so the crate tests run no Docker command. CI also has a container job that builds and runs the image.
- Platform code behind `#[cfg(windows)]` and `#[cfg(unix)]`; common code stays platform-neutral.

## Tests

- Record parse, required fields, unknown fields and kinds, duplicate ids, active selection, proxy URL rules, loopback target, direct port bounds.
- Interface selection: name match, Windows case-insensitivity, down interfaces, link-local and loopback removal, IPv4 before IPv6.
- Direct URL derivation and IPv6 bracketing.
- `init`: one write per path, refusal when a valid record exists, migration from the 0.7.4 fields, interface lookup by address.
- `profile add|remove|list`: unknown kind, duplicate id, active and last refusal.
- `mode`: menu, named switch, unknown name, dry run, document round-trip.
- Native apply: direct probe, absent interface exit 3, proxy target, asleep 503 accepted, no docker command.
- Native status: direct listener lines, proxy forwarder state, absent interface, no netsh.
- Container apply: loopback publish, proxy env, reuse, image drift, recreate, direct refusal.
- Installer: release-file refusal, byte-equal skip, backup and restore, missing-only config writes, the bootstrap server config, task and unit text, legacy watchdog task and unit cleanup, variable handling, remove list, dry-run.
- Grep test: no `\.config\opencode` or `.local/state/opencode` path anywhere in the deploy crate (the test walks the crate directory).

## Non-goals

- No host network write of any kind, and no elevation at switch or repair time.
- No relay lifecycle in `apply` or `mode`; `install` and `remove` stop and start the relay.
- No writes to OpenCode config or state.
- No TLS termination. HTTPS remains a client forwarder or terminator concern.
- No VPN client control.

## Migration

A 0.7.4 root has `mode`, `baseUrl`, `behindProxy`, `port` and `vpn.ip`. With the network connected, `ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url>` migrates the file once: it keeps the container block, resolves the direct address to an interface name for `nord`/`lan` (a `tailscale` migration writes the proxy profile), and writes the record. The old Windows portproxy rows are deleted once, elevated, before the new relay binds the interface address. The new tool never runs `netsh`.

## Acceptance

- A switch writes only the `active` field; the relay process and token are unchanged.
- A direct profile binds the interface address and rebinds after an address change; a proxy profile listens only on loopback.
- No switch, apply or status runs `netsh`, `iptables`, a firewall tool, a route tool, a scheduled task or an elevated command.
- `status` exits 0 for a healthy active profile and 3 for an absent interface, missing listener, unreachable forwarder or unhealthy app.
- A new VPN is added with `profile add` and selected with `mode`, with no code change.
- A 0.7.4 root migrates with one `init` and one manual portproxy delete.
