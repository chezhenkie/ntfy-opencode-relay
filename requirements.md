# Requirements

The conditions a host, network and client must meet for the relay to run. Install steps are in [docs/index.md](docs/index.md); the design is in [docs/specsheet/00-overview.md](docs/specsheet/00-overview.md). A statement here is a requirement on the environment, not a description of behaviour.

## Server host

- A native root needs the pinned ntfy 2.38.2 binary. `install` places it from the release `native/` folder and checks it against `rust\crates\native\ntfy-pin.json`; the relay starts it on `127.0.0.1:8811` and serves the phone through its front on 8810.
- A container root needs Docker with a running daemon: Docker Desktop on Windows, Docker Engine on Linux. `ntfy-deploy` drives the `docker` CLI.
- A linux/amd64 host or emulation for the container image; the released image is amd64.
- A container root publishes host port 8810 to container 8080. On Linux the host binding is loopback; on Windows Docker Desktop publishes it and the host reaches it through loopback. The container runs read-only as uid 1000 with tmpfs `/tmp`, no added capabilities and no-new-privileges.
- A container root needs a cache volume for the message cache and attachments. Messages and attachments expire after 72 h; attachments are capped at 1 GiB total and 40 MiB per file. A native root uses `native/data` in the relay root with the same limits.
- A container root gets 10 MiB of log space per container. `ntfy-deploy` selects the `json-file` driver with a `max-size=10m` cap.
- A synchronized clock, because message and attachment expiry use wall time.

## Network and TLS

- A private path from the phone to the host: Tailscale, Nord Meshnet or the local network. No public exposure, no router forward and no inbound firewall rule; the private network ACL stays deny by default.
- A proxy profile forwards to a loopback listener: on a native root, the configured front listener (shipped defaults `[::1]:8810` on Windows, `127.0.0.1:8810` on Linux); on a container root, the Docker publish, reached at the platform loopback address on the profile port. There is no front on a container root. The tested Tailscale profile puts TLS on 443 in front of it; a generic proxy profile accepts an `http://` or `https://` URL and uses port 80 or 443 unless the URL names a port. For an https profile the certificate must chain to a public root, because the relay validates with the rustls public store; a private CA is unsupported.
- A base URL the phone can reach over the private network and, in proxy mode, a certificate that matches its host. ntfy builds message links and the WebSocket URL from that base.
- vpn and lan mode serve plain HTTP on 8810 with a private literal in the base URL and no certificate. These direct modes are native-root modes; `ntfy-deploy` refuses a direct profile on a container root with exit 2.

## Phone

- Android with the F-Droid build of the ntfy client and WebSockets. No Firebase key, no Play services and no Google push path; the PWA is not a background path.
- The `phone` principal and its token. The app, the relay and MCP share one token, kept under the relay root and `0600` on Unix.

## Relay host

- Windows 10 or 11, or Linux. On Windows `install` registers one logon task through `schtasks`. On Linux it writes one systemd user unit when a user session exists, and otherwise reports that no autostart was installed.
- Four executables from the release in one folder, with `NTFY_RELAY_HOME` naming the install root or `%LOCALAPPDATA%\ntfy-relay` on Windows and `~/.local/share/ntfy-relay` on Linux as the default.
- An install root under `%LOCALAPPDATA%` or the user's home. Config, token, state, asks, forms, journal and logs live there; `install` warns about any other location.
- Loopback HTTP to ntfy on the same host by default, and to the OpenCode API at its service registration; an `https://` OpenCode base URL to another host is accepted, plain HTTP only to a loopback host. Outbound HTTPS is otherwise only for a release download or an update.
- On Windows a container root needs a running Docker daemon before the relay starts; no task in this project starts it. A native root needs no container: the relay starts its ntfy child.

## OpenCode

- OpenCode 2.2.7 or newer, with its service registration present. The operator registers `mcp.servers.ntfy` in the OpenCode config as `<root>\ntfy-relay.exe mcp` on Windows or `<root>/ntfy-relay mcp` on Linux; the installer does not write it.
- An HTTPS origin in `opencode.baseUrl`; plain HTTP is accepted only for `127.0.0.1`, `::1` or `localhost`.
- The API routes the relay uses: `/api/event`, session create, prompt, message, permission and form routes.

## Build and tests

- Rust stable with rustfmt and clippy, as pinned in `rust\rust-toolchain.toml`; four binaries build from the thirteen workspace packages under `rust\`.
- An `x86_64-pc-windows-gnu` build needs `x86_64-w64-mingw32-windres`; an MSVC build needs `rc.exe` from the Windows SDK. The version comes from `package.json` and the workspace `Cargo.toml`.
- Node 20 or newer for the `pins`, `tlds`, `links`, `secrets` and `site` checks.
- The workspace tests run offline. The smoke suite needs a live stack, the configured token and `e2e-smoke-tests\`; cleanup needs `--cache-db` with a local cache file.
- A container engine, network access and the pinned ntfy release to build the image.

## Repository rules

- Tracked markdown is ASCII, and every relative link resolves.
- No token, tailnet name or real absolute path in a tracked file; `npm run secrets` enforces both.
- The release workflow bumps the patch by default unless a version is given, and every action is pinned to a commit SHA.
