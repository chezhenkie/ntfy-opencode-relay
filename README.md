# ntfy-opencode-relay

A self-hosted ntfy relay for OpenCode. Two-way push over one topic per project folder: the host sends output and permission asks, the phone sends prompts, files, commands and replies back into the session. The relay holds the only ntfy token and is the only publisher: it reads the OpenCode event stream over the local API and drives sessions in the other direction, so OpenCode itself has no token and no connection to the server. The same binary serves MCP: OpenCode spawns `ntfy-relay mcp` in each project root, and the agent calls `send_file` to push a file on request.

[![The published index page](docs/assets/front-page.png)](https://chezhenkie.github.io/ntfy-opencode-relay/)

- Push out: every assistant turn, and any file the agent sends, arrives as a notification.
- Push back: phone text and files become a prompt in the target session.
- MCP: the relay is also an MCP server; OpenCode spawns `ntfy-relay mcp` in each project root and the agent calls `send_file` to push a file on request.
- Commands: `/new`, `/to`, `/sessions`, `/status`, `/auto`, `/help`, `/steer` and `/compact` run on the host from the phone.
- Permission asks: a `lock` push carries a short code, four characters unless a collision extends it; `/allow`, `/always` or `/deny` decides it.
- Questions: a `question` push shows the agent's question; `/answer` followed by any text closes the newest form, and the assistant reads that text.
- Tags: the relay stamps each push (`oc-out`, `oc-attach`, `oc-manual`, `lock`, `question`, `warning`, `hourglass_done`, `partial`). A phone message carries no `oc-out`, so it becomes a prompt; the relay ignores the pushes it wrote itself. The tag decides the direction, which is how command and control stays inside the relay.
- Boundary: the relay holds the only ntfy token and is the only publisher; OpenCode has no token and opens no connection to the server. The relay also drives OpenCode through the local API: create a session, target one, prompt it and reply to a permission.
- Footprint: the daemon and the MCP server are one Rust binary, so nothing needs Python, Node, JavaScript or TypeScript. There is no Google telemetry: the phone app is the F-Droid client, with no Firebase and no Play services, and the whole stack stays on the private network.



## *what it is*

#### Always running

| element | how many | what it does |
|---|---|---|
| ntfy server | one | stores messages for 72 h and pushes them to the phone; the relay owns it as a native child, or it runs as a container |
| relay | one daemon, plus one `mcp` process per open project | the only publisher and the only token holder; reads the phone topic, prompts OpenCode, sends each turn |
| phone | one Android app | the F-Droid ntfy client; reads pushes, sends text, files and commands |
| OpenCode | one host | runs the sessions; holds no ntfy token |

One topic per project folder carries the messages. The MCP server is part of `ntfy-relay`, so the install has one service binary.

#### One-shot tools

Four binaries ship for each platform. Only `ntfy-relay` stays running; the other three run on demand:

| binary | what it does |
|---|---|
| `ntfy-deploy` | installs the stack into its root, places the pinned ntfy binary, writes the configs, owns the network profile record, and switches the active profile; it creates or updates a container, or on a native root the relay edge binds the active direct interface |
| `ntfy-auth` | creates the `phone` user, the wildcard row and the token file |
| `ntfy-admin` | lists and changes project roots, reports the running relay, stops it, and runs a profile switch through the deploy path |


## *isolation*

The relay sits between two systems that never meet and is the only process that holds the ntfy token. OpenCode has no token and no connection to the server. The relay reads the OpenCode event stream over the local API, builds each turn, and is the only process that publishes. It also drives OpenCode in the other direction: it creates a session, targets one, sends the prompt and answers a permission. OpenCode starts `ntfy-relay.exe mcp` for a project, and the file tool publishes through the same code path. There is no plugin and no second publisher.


## *bridge mode*

The relay is the command and control for the phone and the bridge mode, and it can run under the user's own management software. The manager starts and stops the relay and reads its status, lock, state, log and config. The relay already holds an OpenCode API client and the only host-side ntfy token, so the manager needs no ntfy token, no OpenCode API client, no MCP server, no extra listener and no second channel. The design adds a local JSON/REST control line through the relay: the manager sends a request, the relay executes it on OpenCode and returns the result. OpenCode is the server; the relay is one of its clients, and the desktop app is another. The control endpoint carries topics, status, stop and mode, and the OpenCode actions (`sessions`, `prompt`, `reply`, `stats` and `wake`) are implemented on the relay side, with `frontAsleep` on `stats` and the /v1/bridge routes implemented (bridge-to-agent delivery on `POST /v1/bridge`, agent-to-bridge queueing on `POST /v1/bridge/reply`, inbox poll and ack); the relay control client module that calls them is built in its own project and passed its live carrier check on 0.7.11. The operator commands and the marker are in [managed root](docs/managed-root.md).


## *how a message travels*

Host to phone: the relay publishes each assistant turn to the topic. The server stores it and pushes it over the phone's own WebSocket.

Phone to host: the phone posts to the same topic. The relay holds one SSE connection, reads the message and posts it to the session as a prompt. Attachments land in `<project>\.ntfy-inbox\`.

Reconnect and restart recover missed assistant text. Message-id dedupe prevents duplicate pushes, and inbound delivery is at-most-once.


## *diagrams*

The [manual index](https://chezhenkie.github.io/ntfy-opencode-relay/) opens the setup chapters and six diagrams: [inbound and outbound](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/inbound-outbound-message-flow.html),
[commands and tags](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/commands-and-tags-flow.html), [ask and permission](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/ask-and-permission-flow.html),
[bridge mode](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/bridge-relay-flow.html), [hashing and keying](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/hashing-flow.html),
and [relay crates](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/relay-crates-map.html). The same pages are in `docs\github-page-html-files\`.


## *requirements*

- A host for the ntfy server: the pinned native binary (the install default) or a container under Docker. `ntfy-deploy install` places the native binary and starts the relay; the container backend keeps its own compose or `apply` step
- A private VPN from phone to host; a peer-to-peer mesh is not required. A direct profile gives the host an interface address; the tested Tailscale proxy profile adds TLS on 443 through the VPN client's forwarder, and a generic proxy profile accepts an http or https URL on its named or default port. A direct profile serves plain HTTP on 8810 on an interface address inside the private network; direct profiles are native-root profiles, and deploy refuses a direct profile on a container root with exit 2. A certificate must chain to a public root, because the relay uses the rustls public store; a private CA is not supported
- The default network setup is VPN-only: the relay binds the active VPN profile and the local network is dropped for hardening. A LAN direct profile is off by default.
- The F-Droid ntfy client on Android, with no Firebase and no Play services
- OpenCode 2.2.7 or newer


## *install*

Start at https://chezhenkie.github.io/ntfy-opencode-relay/, the published manual, or read [docs/index.md](docs/index.md) in the repository: binaries and checksums, the native install default, the Windows Docker path, the Ubuntu routes, the private network and the HTTPS switch. The phone side is [docs/phone-app-user-manual.md](docs/phone-app-user-manual.md); network profiles are in [docs/switching-networks-user-manual.md](docs/switching-networks-user-manual.md). The network switching standard is [specsheet 13](docs/specsheet/13-network-vpn-switching.md).

After the install, check the path:

```powershell
curl.exe -sS https://ntfy.example.ts.net/v1/health
```

The live install sits outside the checkout in `%LOCALAPPDATA%\ntfy-relay\`, named by `NTFY_RELAY_HOME`. A release folder is installed with one command, which places the four binaries, writes the missing configs, and registers the logon entry: one scheduled task on Windows, one systemd user unit on Linux, or a reported skip when there is no systemd. On Windows, `install` sets `NTFY_RELAY_HOME` with `setx`, which does not update the current shell; open a new shell, or use the full path, before the next command uses the variable.

```powershell
& .\ntfy-deploy.exe install
& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" status
& "$env:NTFY_RELAY_HOME\ntfy-admin.exe" topics
```


## *phone commands*

Plain text goes to the chat last typed in on the desktop. `/new <title>` creates a session and targets it. `/to` lists five numbered sessions; `/to 2` or a title fragment targets one message. `/auto` drops a pending target. `/sessions` prints numbers and titles. `/status` prints topics, queue, target, asks and uptime. `/steer <text>` injects text into the running turn instead of queueing a prompt. `/compact` compacts the routed session before its next model call. `/help` lists the commands. A held command confirms with `/yes` or cancels with `/no` within 60 seconds.

Permission replies are `/allow [code]`, `/always [code]` and `/deny [code]`. A permission ask carries a short code, four characters unless a collision extends it, and stays answerable until it is answered or evicted. A question form arrives on the phone as a `question` push; answer it with `/answer` followed by any text. The relay closes the desktop form with that text and the assistant asks again when the answer is not enough.


## *everyday operations*

`ntfy-deploy.exe mode` selects a profile: a TLS proxy, a direct VPN interface, or a direct LAN interface. The default and live record is VPN-only; the LAN profile is opt-in. The relay keeps running with the same pid and token. On a native root a direct profile binds the interface address; a proxy profile leaves the public name to the VPN client's forwarder and keeps the front on loopback. On a container root there is no front or edge: the Docker publish is the host listener, the profile is proxy-only, and a terminator or forwarder in front targets the published port. No switch writes a portproxy row, firewall rule or route, and no switch needs elevation.
The record and the two kinds are defined in [specsheet 13](docs/specsheet/13-network-vpn-switching.md). `tools\rotate-token.ps1 -User phone` issues a token, writes `ntfy-token.txt`, and optionally restarts the relay; revocation is a second run with `-RevokeOld <prefix>`.

The one-page check, start and stop guide for the relay, its native child and the container is [docs/startup.md](docs/startup.md).

Config, token, state, asks, forms, journal and log live in one relay folder. Only `/v1/health` is anonymous, signup is off, and the server is reachable only from the private network.


## *firewall*

The default deployment is VPN-only: the active VPN profile is the only inbound path, and the local network is dropped for hardening; a LAN direct profile is off by default. Any private VPN that gives the host an address or a forwarder works; a mesh is not required. The host firewall and its rule are the administrator's; the project writes, requests and depends on none. Windows raises its firewall prompt when the relay's edge binds a private interface address and no inbound rule names the exe. Allow writes a per-program allow for every source on the checked profiles; Cancel or close writes a Block rule that overrides the VPN client's peer allowance and cuts the phone path. The project writes neither, and a switch does not. Leave the prompt unanswered, or delete either set with `netsh advfirewall firewall delete rule name="ntfy-relay.exe"` in an elevated shell; the listener does not move, and the next direct bind after a delete asks again. The tightest rule, if one is used, is program, TCP 8810, the phone's exact address and the VPN adapter on Windows or Linux; a LAN direct profile admits LAN peers to the token-gated port, and a proxy profile opens no interface listener and never prompts. The full behaviour, the Windows and Linux commands, and the hardware and third-party firewall notes are in [docs/firewall.md](docs/firewall.md). The standard is [specsheet 14](docs/specsheet/14-security-firewall.md).


## *development*

The source is a Rust workspace under `rust\`; the Linux suite passes 985 tests and ignores 1 at the `825d486` gate. Crates (13): `core`, `inbound`, `ntfy`, `opencode`, `outbound`, `control`, `native`, `web`, `herdr`, `app`, `deploy`, `auth` and `admin`. Crate boundaries are in [specsheet 06](docs/specsheet/06-rust-crate-split.md); the build, smoke test and cutover are in [operations 7.9](docs/operations.md#79-rust-daemon-build-smoke-cutover).

Build and test from `rust\`:

```bash
cargo test --workspace
cargo build --release -p ntfy-relay-app -p ntfy-relay-deploy -p ntfy-relay-auth -p ntfy-relay-admin
```

The checks:

```powershell
npm run tlds      # link-safety TLD table matches the IANA source
npm run links     # every relative doc link resolves
npm run secrets   # no tokens, private host names, or real absolute paths
npm run site      # regenerates the published pages and checks their links
```

CI runs the Node checks on Windows and the Rust tests on Ubuntu and Windows.

Protocols:

| interface | where | direction |
|---|---|---|
| REST | ntfy server: `POST /<topic>` to publish, `PUT` for files, `GET /v1/health` | relay to ntfy |
| REST | OpenCode server: `/api/session/<id>/prompt`, `/api/session/<id>/message`, `/api/session/<id>/permission`, `/api/session/<id>/compact`, `/api/skill` | relay to OpenCode |
| SSE | ntfy `GET /<topics>/sse?since=`, and the OpenCode `GET /api/event` stream | long-lived read inside REST |
| MCP | `ntfy-relay mcp` on stdio, `send_file` always, plus `ask` and `result` only while the web route is active | OpenCode calls the relay |

REST plus SSE is the data and control plane; MCP is the file-send interface over the same publish path, plus the web route tools while that route is active. The OpenCode side is that server's own local HTTP API, not the plugin or the TUI: the relay subscribes to `GET /api/event` and posts prompts and permission replies to `/api/session/...`, using the URL and password from the shared registration at `~/.local/state/opencode/service.json`; with `opencode.baseUrl` set, the URL comes from the config and the password from `~/.config/opencode/service.json`. See [specsheet 00](docs/specsheet/00-overview.md), [specsheet 02](docs/specsheet/02-message-routes.md) and [specsheet 08](docs/specsheet/08-comms-and-mcp.md).

Repository layout:

```text
rust\                             Rust workspace and the four binaries
container\                        ntfy image: Dockerfile, server.yml, compose.yml, env.example, .dockerignore
tools\                            image build, token rotation, doc and secret scans, docs site build
docs\                             manual chapters, specsheet\, generated pages in github-page-html-files\
.github\workflows\                ci.yml, release.yml, release-check.yml: checks, release, archive verification
resources\, logs\, temp\          local only, gitignored
```


## *license*

MIT, see `LICENSE`. ntfy itself is Apache-2.0 and is not vendored: the image downloads the published binary and verifies a checksum pinned in the Dockerfile.
