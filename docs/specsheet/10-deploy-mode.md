# 10-deploy-mode.md - deployment ownership and network switching

## Header

- Status: spec final; migration executed 2026-11-14, the crate is implemented.
- Scope: one cross-platform helper, `ntfy-deploy`, that creates the first deploy config with `init`, switches the ntfy server between proxy, VPN, and LAN modes by recreating the container with environment variables or, on a native root, by reconciling the route to the relay front, and maintains the Windows portproxy. `install` and `remove` place the binaries, register the startup entries, and stop or start the relay; `apply`, `mode`, and `init` never touch the daemon.
- Supersedes: the baked `base-url` rebuild path in `container\server.yml` and `tools\build-image.ps1`.
- Related: `00-overview.md` (file ownership), `06-rust-crate-split.md` (crate boundaries), `docs\https.md` (current proxy route), `docs\switching-networks-user-manual.md` (operator workflow).

## Ownership rule

Each product owns its files. The relay root holds the relay config, token files, deploy JSON, state, asks registry, journal, and logs. No relay-owned file lives under `~/.config/opencode` or `~/.local/state/opencode`. OpenCode is reached only through its service registration and HTTP API at runtime.

- One path only. No fallback reads, no dual config, no compatibility shim, no legacy path check.
- The old OpenCode paths are deleted in the same change that introduces the relay root.
- No cross-product file dependency is allowed for convenience. A design that needs one is rejected before code.
- The deploy tool reads no OpenCode file and calls no OpenCode endpoint.

## Install root

- Windows: the directory holding `ntfy-relay.exe`, by default `%LOCALAPPDATA%\ntfy-relay\` or the path in `NTFY_RELAY_HOME`.
- Linux: the install directory holding the binary, for example `/opt/ntfy-relay`.
- Override for staging and tests: `NTFY_RELAY_HOME`. A Windows install sets it to the install root; a Linux install leaves it unset and resolves the root as the binary's directory. Resolution is strict, and a missing root fails without a fallback.
- No file in this root is tracked in git. Tokens are `0600` on Unix. On Windows there is no owner-only mode: the token, configs, and runtime file rely on the root's inherited per-user ACLs, so the root must sit under `%LOCALAPPDATA%`; `install` warns when it does not, and the `status` `acl` row names the root.

Contents:

| file | purpose |
|---|---|
| `ntfy-relay.json` | daemon config |
| `ntfy-deploy.json` | deployment config for this spec |
| `ntfy-auth.json` | auth bootstrap config for spec 11 |
| `ntfy-token.txt` | the only token, read by the daemon and the MCP; the app keeps its copy |
| `ntfy-relay-state.json` | routing hints, state |
| `ntfy-relay-asks.json` | ask registry |
| `ntfy-relay-forms.json` | pushed question forms and tombstones |
| `ntfy-relay-endpoint.json` | control endpoint port and per-process token |
| `ntfy-relay-seen.jsonl` | journal |
| `ntfy-relay.log` | daemon log |

## Deploy config

```json
{
  "version": 1,
  "mode": "vpn",
  "baseUrl": "http://100.64.0.10:8810",
  "behindProxy": false,
  "port": 8810,
  "container": {
    "name": "ntfy",
    "image": "localhost/ntfy:server",
    "cacheVolume": "ntfy-cache"
  },
  "vpn": {
    "ip": "100.64.0.10"
  }
}
```

- `mode`: `proxy`, `vpn`, or `lan`. Unknown values fail validation.
- `baseUrl`: no path, no trailing slash. `https` for `proxy`; `http` allowed only for `vpn` and `lan`.
- `behindProxy`: true only for `proxy`, where a TLS terminator sits in front of ntfy.
- `vpn.ip`: required in `vpn` mode; the Windows portproxy listens on it.
- `baseUrl` in `lan` mode names the LAN listener on Windows when its host is a private IPv4 address. A host name or IPv6 host adds no row; only the loopback bridge remains.
- Credentials are never copied into this JSON.

## Runtime shape

The deploy config names the network path and the phone port; the runtime shape comes from `ntfy-relay.json` in the install root, read once per run:

- `ntfy.native` present means the relay owns the ntfy child and publishes `front.listen`. There is no container: `apply` reconciles the Windows portproxy to the front and probes it, and `status` reports the front. `front.listen` must be `[::1]:<port>` on Windows, because the portproxy rule is `v4tov6` and the IPv4 loopback listener name is taken by that rule. On Linux it must be loopback, normally `127.0.0.1`.
- `front.listen` must use the deploy `port`; a mismatch fails with exit `2`, because the portproxy and the health probe would name different services.
- No file, or a valid file without `ntfy.native`, keeps the container shape. A root installed before the native backend is such a root. A file that is not JSON, or a native block whose front is missing or unparseable, fails the run with exit `2` and the path in the message.
- The file is never written by deploy. `install` writes it, `--migrate-native` rewrites it, and the relay reads it.
- On a native root the phone port is the front: the relay's `ntfy.server` stays on the backend port and no mode switch restarts the relay.

The deploy tool reads `ntfy-relay.json` only for `ntfy.native` and `front.listen`. It reads no other product config, and it writes neither config on `apply` or `status`.

## Relay contract

The relay always talks to ntfy through loopback, in every mode:

- `ntfy.server`: `http://127.0.0.1:<port>`, which the config already permits on loopback.
- A mode switch never edits the relay config, never restarts the relay, and never changes the token.
- The proxy, VPN, and LAN paths only change how the phone and other clients reach the server. The daemon path stays local.
- This keeps the MCP processes and the outbound publisher alive through a switch.
- The inbound attachment host rule accepts the deployment `baseUrl` host, because the server emits attachment URLs with that host. The relay reads only `baseUrl` from `ntfy-deploy.json` in its own root at each attachment fetch, adds that host to the `ntfy.server` host, and then fetches the hop through the configured server base. It never opens a connection to the deployment host. A missing or invalid deploy file leaves the server host only, and a mode switch needs no relay restart.

## Mode switch from the control path

A mode switch is never started by the relay. The relay validates the request and returns a plan with the resolved mode, the deploy path and the command vector; deploy prints the phone URL after it applies. The elevated CLI runs `ntfy-deploy mode` itself, and deploy alone writes `ntfy-deploy.json` (`init` creates it, `mode` rewrites it). A daemon that spawned an elevated child would raise a UAC prompt from a background process, where no one can answer it, and on Linux would need a sudo terminal; the plan keeps the relay unprivileged and puts the failure in the shell the user is watching. The relay never runs elevated, and a switch still leaves its config and token untouched.

## Image contract

- `container\server.yml` drops `base-url` and `behind-proxy`. Every deployment supplies `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY` at container creation.
- The rest of the file stays baked: auth file, cache, attachments, deny-all default.
- A mode switch recreates the container. It never rebuilds the image.
- A rebuild is needed for a new ntfy version or a change to the baked keys, and it never waits for a relay release.
- Build source: the tracked context holds the Dockerfile, `server.yml`, and `.dockerignore`. The Dockerfile is a standard one; Podman builds it directly, so there is no second builder file, and `--format docker` selects the image format that keeps the healthcheck. A build stage fetches the pinned ntfy release tarball and checks it against `NTFY_SHA256` before the binary enters a layer, so the tree holds no binary and no download step precedes the build. A version change updates `NTFY_VERSION` and `NTFY_SHA256` together.
- Engine: the artifact is engine-neutral. The Dockerfile is standard, the saved archive is docker-archive, and either `podman load` or `docker load` restores the same `localhost/ntfy:server` tag. `ntfy-deploy` currently runs `podman`; `ntfy-relay status` and `tools\build-image.ps1` honor `NTFY_PODMAN_BIN`, and deploy does not. Docker is a manual route until engine detection and installation are designed (open-work 10.10).
- Reference: `localhost/ntfy:server`, plus `:latest` as an alias. The tag is stable across ntfy versions; `tools\build-image.ps1` reads the version pin only to report it. When a rebuild keeps the tag, the image-ID rule in `apply` replaces the container on the next run, so a server bump is a rebuild and an apply, never a relay release.
- Distribution: no registry. A release ships one `docker save` archive per claimed architecture, named `ntfy-server-<ntfy version>-<arch>-docker-podman.tar` and carrying the `server` tag and `latest`; `podman load` restores both without a build, account, or network, and the docker-archive format also loads in Docker.
- Architecture: amd64 is claimed, and the pinned base digest and release checksum name it. Another architecture needs its own base digest and release checksum, and ships only after a live run on that architecture.

## Modes

| | proxy | vpn | lan |
|---|---|---|---|
| `baseUrl` | `https://<name>` | `http://<vpn-ip>:8810` | `http://<lan-ip>:8810` |
| `behindProxy` | true | false | false |
| container publish | Windows VM `8810:8080`, Linux loopback | all interfaces | all interfaces |
| native front | `[::1]:8810` on Windows, `127.0.0.1:8810` on Linux, in every mode | same | same |
| Windows portproxy | loopback only | loopback plus VPN IP | loopback plus the LAN IP |
| ingress | TLS terminator on 443 | VPN client | LAN |
| phone URL | https name | http VPN IP | http host |

The portproxy rows are the same in both shapes; only the connect target differs. A container root forwards to the VM's `::1:<port>`, a native root to `front.listen`. The LAN row listens on the base URL host when it is a private IPv4 address; a host name or IPv6 host adds no row.

Operator steps, not performed by the tool:

- Start or stop the TLS terminator or the VPN client.
- Update the phone server URL after a mode switch.
- Keep the token and topic unchanged.

## Commands

`ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url> [--config <path>]`

- Writes `ntfy-deploy.json` once, with version 1, port 8810, container `ntfy`, image `localhost/ntfy:server`, cache volume `ntfy-cache`, `behindProxy` true only for `tailscale`, and `vpn.ip` from the base URL host in `nord` mode.
- Refuses with exit 2 when the file exists; creation uses an exclusive open, so a racing second call loses.
- The base URL is validated before the write: a proxy mode needs HTTPS, a plain HTTP URL needs a loopback or private IPv4 or IPv6 host and the configured port, and `nord` needs an IPv4 host.
- Prints `config written: <path>` and `next: ntfy-deploy apply`. It never touches the relay or the container.

`ntfy-deploy apply [--config <path>] [--dry-run]`

1. Read and validate the config. Refuse unknown fields and unknown modes.
2. Read the runtime shape from `ntfy-relay.json` in the install root.
3. Container shape: compute the environment and the portproxy set for the mode, stop and remove the container, then run it with the image, cache volume, publish rule, hardening, a 10 MiB log cap, and the env pair. Native shape: no container step; the relay already owns ntfy and the front.
4. Ensure the Windows loopback bridge, then wait for `/v1/health`. The container needs 200 with `"healthy":true`. The native front answers 200 with `"healthy":true` while ntfy is up and 503 with `"healthy":false` while it is asleep; both settle the wait, and apply reports the asleep state. A plain 503 has no health body and does not settle it.
5. Apply the remaining portproxy changes last: add or remove the VPN or LAN entry. On a Windows native root, probe the sockets listening on the deploy port after the reconcile; a managed row whose address is on the host but has no listener is deleted and added again and reported as `portproxy: re-added <row>`. A listener still missing after the re-add is exit 3.
6. Print the resulting state. A native run prints `backend: native`, the front, `route: applied`, and the health line; a container run prints the container state as before.

`--dry-run` prints every command and makes no change. A native dry run lists the health target, the portproxy rows, and the listener repair.

The portproxy target is the container's `::1:<port>` or the native `front.listen`. A front on another port, a non-loopback front, or an IPv4 front on Windows is refused with exit `2`: the Windows rule cannot reach it.

`ntfy-deploy status`

- Print mode, base URL, platform, backend, and health, plus the container or the front and the active portproxy or listener.
- A container root is ok only when the container runs, loopback health is 200 with `"healthy":true`, and the rules the mode requires are present.
- A native root is ok when the front answers with a health body of either state and the rules are present; it prints `health: 503 (asleep)` while the relay holds ntfy down. No podman command runs.
- On Windows the required rows are the loopback bridge plus the VPN address in `vpn` mode or the base URL host in `lan` mode. A row for an address outside the mode is not required; `mode` deletes the previous mode's row when it applies the new config.
- On a Windows native root, status also probes the sockets listening on the deploy port and the IPv4 addresses on the host. A row with no listener prints `portproxy: <row> rule only, no listener`; an expected address the host does not have prints `portproxy: <row> address absent`; a row missing from the table prints `portproxy: <row> rule missing`. Any of the three makes the route unhealthy with exit 3.
- Exit codes: `0` ok, `2` invalid config or shape, `3` unhealthy, `4` platform command failed.

`ntfy-deploy mode [tailscale|nord|lan] [--config <path>] [--dry-run]`

- With no target it prints the detected paths as a numbered menu and reads one number; an empty line cancels and writes nothing.
- A target chooses that path directly. An unavailable target names what was detected and exits `2`.
- Detection reads interface addresses from `netsh interface ipv4 show addresses` on Windows, from `ip -4 -o addr show` plus the default route on Linux, and the node name and IPv4 from `tailscale status --json`. A stopped VPN or a missing tool removes its entry; it is not an error.
- The choices are `tailscale` (proxy, `https://<MagicDNS name>`), `nord` (vpn, `http://<address>:<port>`, preferring a `100.64/10` Meshnet address and noting a tunnel-only address), and `lan` (lan, `http://<LAN interface address>:<port>`; VPN and virtual interfaces are skipped, so a connected VPN does not hide the LAN path).
- A path that cannot be reached from both ends is still offered when its address exists, with a note: Tailscale and Meshnet share `100.64/10`, so only one should be active.
- The tool writes `ntfy-deploy.json` with the chosen mode, base URL, `behindProxy`, and `vpn.ip`, proves the exact text parses and validates, then runs the same apply path. `--dry-run` prints the document and the plan and writes nothing. On a native root the apply path keeps the relay and its child untouched and reconciles the route to the front.
- The apply covers the switch: addresses the previous config owned and the new one does not are deleted, so `mode` removes the mesh or LAN row before it adds the row the new mode needs.
- It prints the resulting phone server URL. On Windows the portproxy step needs an elevated shell; a platform failure is exit `4` and the tool says so.
- The relay is not a party: no relay config is written, nothing is restarted, the token is unchanged.

Idempotency: a second apply with the same config produces the same state and does not recreate a healthy container with matching arguments. Argument matching includes the image content and the hardening set: the container's image ID from `podman inspect` must equal the local image ID for the configured reference, the container must run with `cap-drop=ALL`, `no-new-privileges` and the `/tmp` tmpfs, and its log driver must be `k8s-file` or `json-file`. A rebuild that keeps the tag is rolled out by the next `apply`. When either ID is unavailable the reference comparison alone decides. `apply` and `status` never write the config; `init` creates it once and `mode` rewrites it.

## Installer

`ntfy-deploy install [--no-autostart] [--migrate-native] [--dry-run]` and `ntfy-deploy remove [--dry-run]`. No fifth binary: the installer is the deploy binary, run from the release folder that holds the four executables. It never creates a container, never runs the auth bootstrap, and never writes the deploy config; `init` is the only creation path. A root with no token is not an install failure: the relay waits for the token file and answers `running pid=<n>` to the final `ensure`, and `ntfy-auth apply` attaches the token without a restart.

A fresh root gets the native backend: `ntfy.server` on `127.0.0.1:8811`, an `ntfy.native` block naming the pinned binary and `native/data`, a `front` listener on the published port, and an `ntfy-auth.json` with the `native` block. A root whose config already exists keeps it; `--migrate-native` is the explicit move from the container shape.

`install --no-autostart` selects the managed shape: it removes the relay autostart, writes `ntfy-relay-managed.json`, stops a live relay and skips the start, while plain `install` deletes the marker and restores the tasks and units. Every install also writes `<root>/bridge/relay.json` and `<root>/bridge/ntfy-container.json`; see `00-overview.md` and `AGENT-NOTES-NTFY.md`.

Root: `NTFY_RELAY_HOME` when set, else `%LOCALAPPDATA%\ntfy-relay` on Windows and `~/.local/share/ntfy-relay` on Linux. Windows sets the user variable to the root with `setx` and skips it when `reg query HKCU\Environment` already holds the value. Linux leaves the variable unset; the relay finds its root beside the binary.

Install:

1. Refuse when one of the four executables is missing beside the installer, before any change.
2. Copy an executable only when its bytes differ; keep the outgoing image as `<stem>.previous.exe`, one generation. A failed copy restores the backup. The running relay keeps its image, so the file can be replaced while it runs. A running MCP process can hold the canonical previous name as its own image, and that file cannot be deleted: the outgoing image then moves to the next free `<stem>.previous.N.exe` from 2 to 9, and the report names the file it used.
3. Place the pinned ntfy binary from the release's `native/` folder into `<root>/native/`. The archive and the extracted binary are checked against `rust/crates/native/ntfy-pin.json`; a matching binary is kept, and a mismatched archive or binary is refused with the current binary unchanged. The bytes are extracted to a temporary sibling and verified before the start path is touched; the outgoing binary is then kept as `native/<binary>.previous`, one generation. `native/LICENSE-ntfy` is copied beside it. A release without the archive prints `warning: native archive native/<file> is missing; ntfy is not installed` and places the four executables; a fresh native root then fails its relay start until a release with the archive is installed. A container root is unaffected.
4. Stop the relay through the installed `ntfy-admin stop`; exit 0 stopped, 1 still running after the CLI's 15 s budget, and 3 no running relay are accepted. On exit 1 only, the installer force-kills the pid named in the endpoint file when that pid still runs a relay image under the install root; a stale endpoint or a foreign pid records `stop: not killed, endpoint stale` and is left alone. Then it starts the relay with `ntfy-relay ensure`, with output discarded so a detached daemon cannot hold the installer's pipe open. A dry run does neither.
5. Write `ntfy-relay.json` and `ntfy-auth.json` only when absent. The relay config carries the native backend: server `http://127.0.0.1:8811`, `native` with the platform binary, `native/data` and `idleMinutes: 35`, `front.listen` as `[::1]:8810` on Windows and `127.0.0.1:8810` on Linux, outbound on and an empty root list. The auth config carries the same binary, `native/data/server.yml` and the `phone`/`*`/rw shape. `ntfy-deploy.json` is never written; `init` creates it once and `mode` rewrites it.
6. Write the Windows startup script `<root>\ntfy-relay-startup.vbs` and register the Windows tasks below, or install the Linux units below.
7. Delete the installed script folder (`relay-windows-scripts` or `relay-linux-scripts`) and the legacy startup shortcut `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ntfy startup check.lnk` when present.

`--migrate-native` rewrites an existing root instead of keeping it: `ntfy.server` moves to `127.0.0.1:8811`, `ntfy.native` and `front` are added when absent, and `ntfy-auth.json` loses `container` and gains the native block. Every other key stays, including `projectRoots`, `opencode`, the token file and the stream limits. A second run reports `config: kept` for both files. A config that is not a JSON object stops the run with exit 2 and is left as written. The flag does not stop a container: stop the container that publishes the front port first, or the relay cannot bind it. After migration `apply`, `status` and `mode` read the native shape and manage the route to the front; the container code stays for a root that still has one.

Windows tasks, both with the current user's interactive token, least privilege, `IgnoreNew`, `StartWhenAvailable`, allowed on battery, hidden, a 10 minute execution limit, and the root as working directory:

- `ntfy-relay-watchdog`, a time trigger with a `PT5M` repetition and no end date, runs `<root>\ntfy-relay.exe ensure`.
- `ntfy-relay-startup`, a logon trigger bound to the current account, runs `<system>\wscript.exe //B //NoLogo "<root>\ntfy-relay-startup.vbs"`. The script runs `<root>\ntfy-relay.exe ensure` with `WshShell.Run(..., 0, True)`, so the console is created hidden and an ensure failure becomes the task result. It starts no Podman process and no ntfy process directly; a native relay starts its own child.

The installer generates the XML and the script and registers the task with `schtasks /Create /TN <name> /XML <file> /F`, then removes the temp file. The file is UTF-16 LE with a BOM; `schtasks` rejects the declaration without it. A re-run is the repair step and rewrites the script.

Linux units in `~/.config/systemd/user/`:

- `ntfy-relay-watchdog.service` is a oneshot that runs `<root>/ntfy-relay ensure`; `ntfy-relay-watchdog.timer` starts it at `OnBootSec=1min` and repeats at `OnUnitActiveSec=5min`, wanted by `timers.target`.
- `ntfy-relay-startup.service` is a oneshot wanted by `default.target`; it runs `<root>/ntfy-relay ensure`. A native relay starts its own ntfy child; a container root relies on `unless-stopped` and `podman-restart.service`, and `apply` stays a deploy step.

Install runs `systemctl --user daemon-reload`, then `enable --now ntfy-relay-watchdog.timer` and `enable ntfy-relay-startup.service`.

Two read-only probes decide it: `systemctl --version`, then `systemctl --user show-environment`. A host without systemd is not an install failure. When `systemctl --version` cannot run or exits non-zero, install writes no unit, runs no `systemctl`, reports `unit: skipped, no systemd (systemctl not found)` and `warning: no autostart and no watchdog, run ntfy-relay ensure after each boot`, places the binaries, starts the relay, and ends with `result: installed, without autostart`. When the binary answers but the user manager does not, install writes no unit, runs no enable or reload, reports `unit: skipped, no systemd user session (systemctl --user show-environment failed)` with the same warning, and ends the same way. Remove takes the same probes, skips the disable calls and the reload, and deletes a unit file that is present. The relay on such a host runs until the next reboot and must be started by hand after it. `ntfy-auth` on a container root drives `podman exec` on the host that runs the ntfy container, so there the token file is copied to the relay host instead; on a native root it runs the pinned binary locally and writes the token on the relay host.

Remove stops the relay through the installed admin (the same 0, 1, and 3 rules), deletes both tasks or disables the timer and the startup unit, deletes the unit files and reloads, deletes the startup script, the legacy shortcut and the installed script folder, deletes the four executables and their `.previous` copies, deletes `native/ntfy.exe` or `native/ntfy` with its `.previous` copy, and removes the Windows variable. It keeps every other file in the root: configs, token, state, asks, journal, log, `logs\`, and the native data folder with its auth database. A previous copy that a running MCP process still holds is reported as `kept` and does not fail the removal.

Exit codes: 0 ok, 2 refused or file failure, 4 platform command failed. `--dry-run` prints the plan and changes nothing.

## Platform behavior

Windows:

- Keep the loopback bridge `127.0.0.1:8810 -> [::1]:8810` in every mode.
- `vpn`: add `<vpn.ip>:8810 -> [::1]:8810`.
- `proxy`: remove the VPN or LAN entry.
- `lan`: add `<base URL host>:8810 -> [::1]:8810` when the host is a private IPv4 address; otherwise the loopback bridge is the only row.
- The connect target is the VM's `::1` for a container and `front.listen` for a native root; both are IPv6 loopback in the shipped config.
- `netsh` requires elevation. A failure is reported as exit `4`; the tool does not silently skip the rule.
- A VPN reconnect or an `iphlpsvc` restart can leave a portproxy row without its listener. `status` probes the socket on a native root and `apply` deletes and adds the stale row.
- Firewall: rely on the private network inbound allow. Add a scoped rule only when the listener is confirmed and the phone still fails.

Linux:

- No portproxy and no WSL bridge.
- `proxy`: publish on loopback, with the TLS terminator in front.
- `vpn` and `lan`: publish `8810:8080` on all interfaces. The relay contract keeps `ntfy.server` on loopback in every mode, so the published port has to include loopback; deny-all auth and the private-interface firewall bound the exposure.
- A native root binds the front on `127.0.0.1:<port>`; the mode changes the base URL and any firewall step, not the listener.
- Firewall: allow TCP 8810 on the private interface only when the distro firewall is enabled.

## Crate

- New internal crate `rust\crates\deploy`, package `ntfy-relay-deploy`, binary `ntfy-deploy`.
- Local modules for config, validation, backend shape, platform, and command execution. The only workspace dependency is `native`, for the pin and the bundled archive; the shape reader parses the two relay keys locally.
- External dependencies: `serde` and `serde_json` only.
- `CommandRunner` trait with a real runner and a fake used by tests. CI does not run Podman or netsh.
- Platform code behind `#[cfg(windows)]` and `#[cfg(unix)]`; common code stays platform-neutral.

## Tests

- Config parse, required fields, unknown mode, unknown field.
- URL rules: https any host, http only on a loopback, VPN, or LAN IP literal, no path, no trailing slash, and an HTTP port equal to `port`.
- Portproxy mapping: proxy removes the VPN entry, VPN adds it, LAN adds the base URL host and removes a stale VPN entry, and a LAN host name or IPv6 host adds no row.
- Mode switching: the apply of the new config deletes a LAN row the previous config owned, so `mode` does not leave a listener behind.
- Container argument construction: image, name, volume, publish, hardening, log cap, env pair per mode.
- `init`: one write per path, refusal when the file exists, validation before the write.
- Dry-run emits commands and changes nothing.
- Status output for each mode.
- Idempotent apply.
- Image drift: a matching reference with a different image ID is recreated, a matching ID is reused, and a missing ID falls back to the reference.
- Detection parsing: `netsh` interface blocks, `ip -4 -o addr` rows, the default route device, and the Tailscale status JSON.
- Choice building: a stopped Tailscale is not offered, a Nord tunnel address carries a Meshnet note, and LAN uses the first non-VPN interface with a gateway, even when a VPN interface has one.
- Mode writing: every choice round-trips through parse and validate, and the document keeps the example shape.
- Installer: release-file refusal, byte-equal skip, backup and restore, missing-only config writes, task and unit text, shortcut and variable handling, remove list, dry-run, `whoami` SID parsing, `reg query` matching, and admin exit 3.
- Native shape: `ntfy.native` with a parseable `front.listen` selects the front; a missing block keeps the container; a native claim without a front fails; a front on another port, a non-loopback front, and an IPv4 front on Windows fail with exit 2.
- Native apply: no podman command, portproxy reconciled to the front, 200 healthy and 503 `"healthy":false` both settle the wait, a plain 503 does not, and the report names the sleep.
- Native status: no podman command, a missing mesh rule fails, an awake front is ok, an asleep front is ok, and Linux lists the front address.
- Native route listeners: a present socket passes, a row without one fails with `rule only, no listener`, an expected address absent from the host fails with `address absent`, a missing row fails with `rule missing`, a wildcard socket covers the address, and Linux probes nothing.
- Native apply repair: a stale row is deleted and added and reported, a live route issues no portproxy command, a dry run probes nothing, and a row for an address the host does not have is left alone.
- Relay attachment host: the server host plus the deploy file host, deduplicated, and a missing or invalid file leaves the server host only.
- Grep test: no `\.config\opencode` or `.local/state/opencode` path in the crate or deploy config.

## Non-goals

- No relay lifecycle in `apply` or `mode`; `install` and `remove` stop and start the relay. Supervision belongs to the OS autostart in a standalone root and to the bridge in a managed root.
- No writes to OpenCode config or state.
- No edit of the relay config at runtime.
- No auth, cache, or attachment changes.
- No writes to `ntfy-deploy.json` outside `init` and `mode`.
- No container image build.
- No TLS termination. HTTPS remains a proxy or terminator concern.
- No VPN client control.

## Migration

First next session, before the crate. One shot, no fallback. Executed 2026-11-14; the steps below record the sequence.

1. Stop the relay and every MCP process.
2. Create the relay root. Move `ntfy-relay.json`, `ntfy-token.txt`, state, asks, journal, and log into it. Remove the stale lock and the corrupt state backup.
3. Delete `~/.config/opencode\notification-ntfy-with-questions.json`. It belongs to the removed plugin.
4. Update the daemon default token path, config path, launcher, watchdog, MCP registration, `rotate-token`, `startup-check`, docs, and specs.
5. Confirm that no relay-owned file lives under `~/.config/opencode` or `~/.local/state/opencode`; the relay reads the OpenCode `service.json` in each tree.
6. No fallback read, no legacy path warning, no dual write.

## Acceptance

- `apply` switches proxy to VPN and back, changing only the container env and the Windows VPN portproxy.
- LAN mode on Windows adds a listener row on the base URL host, and a switch away from LAN deletes it.
- `mode tailscale|nord|lan` writes the config, reaches health 200, and prints the phone URL in one command; an unavailable target exits 2 and writes nothing.
- The relay pid is unchanged through both switches.
- Health is 200 on the loopback and on the mode URL from the phone.
- `status` matches the applied config.
- On a native root, `apply` and `mode` change only the portproxy rules and the deploy config, no relay process restarts, and `status` reports the front, including an asleep one.
- No relay file remains under the OpenCode config or state directories.
- No code path reads an old location.
