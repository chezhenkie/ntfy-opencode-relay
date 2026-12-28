# 7. Operations

## 7.1 Docker daemon lifecycle and restarts

The Docker daemon owns the containers. Killing the `docker` CLI does nothing to running containers; stopping the daemon stops every container it runs.

Auto-start after a daemon start needs a restart policy on the container:

```powershell
docker inspect ntfy --format '{{.HostConfig.RestartPolicy.Name}}'
```

Expected: `unless-stopped`. The daemon itself is a host service: Docker Desktop on Windows, started at login when configured, and the `docker` service on Linux (`systemctl is-enabled docker`).

With the policy in place, a daemon stop/start cycle restores the container:

```powershell
docker ps --format '{{.Names}} {{.Status}} {{.Ports}}'
```

```
ntfy Up 11 seconds (healthy) 0.0.0.0:8810->8080/tcp
```

`ntfy-deploy` drives the `docker` CLI for a container root (`docker stop`, `docker logs`, `docker exec` below); the tarball is a docker-archive. The `Ports` column shows the platform publish form (spec 10, Backend): the Windows form above, and `127.0.0.1:8810->8080` on Linux.

The private network client starts automatically and reconnects without a tray. A tray UI is optional and does not carry connectivity.

Windows:

```powershell
docker stop ntfy
docker start ntfy
docker logs -f ntfy
docker exec -it ntfy sh
```

Ubuntu native:

```bash
~/.local/share/ntfy-relay/ntfy-relay status
tail -f ~/.local/share/ntfy-relay/native/data/ntfy.log
```

The relay starts the ntfy child when the relay starts, and stops it after 35 idle minutes with no forwarded request and no publish; there is no separate server unit to restart. A later authenticated write wakes the child: the front starts it and holds the write until health. A wake is not a relay start; the relay, front, lock and token stay up, and a read never wakes the child. A host resume is a separate event: the relay is down in host sleep, so only the logon task or `ensure` starts it again.

Ubuntu Docker:

```bash
docker restart ntfy
docker logs -f ntfy
docker exec -it ntfy sh
```

Rebuild after changing `Dockerfile` or a baked key in `server.yml`:

```powershell
.\tools\build-image.ps1
ntfy-deploy apply
ntfy-deploy status
```

The build fetches the pinned ntfy release and checks it against `NTFY_SHA256`, so it needs outbound HTTPS to GitHub. A version change updates `NTFY_VERSION` and `NTFY_SHA256` in the Dockerfile together; the build tags `localhost/ntfy:server` regardless of version.

A network switch changes the active profile in `ntfy-deploy.json`; it no longer writes host state. A relay root with no record gets one from `ntfy-deploy init --mode tailscale --base-url https://<name>` (or `nord`/`lan`): it writes the record once with that one profile, finds the interface for a direct address, refuses when a valid record exists, and prints `next: ntfy-deploy apply`. `ntfy-deploy mode` selects a profile: with no argument it lists every profile in the record and its current state, applies the choice, and prints the phone URL; `mode tailscale`, `mode nord`, and `mode lan` do the same without the menu; `mode <profile-id>` selects a profile added with `profile add`. `mode ... --dry-run` shows the document and plan first. On a native root the relay also auto-switches at startup: it writes `active` to the first available stored profile in record order (direct: interface has a usable current address; proxy: public URL accepts a TCP connection) and logs `network: auto active <old> -> <new>`; it never adds or removes a profile and leaves the record unchanged when none is available. See [switching networks manual](switching-networks-user-manual.md).

The record holds a `direct` profile (interface name and port) or a `proxy` profile (public URL and loopback target). The relay edge binds a direct interface address and rebinds when it changes; a proxy profile leaves the public path to the VPN client's forwarder. No switch writes a portproxy row, firewall rule, route or task, and no switch needs elevation. `ntfy-deploy apply --dry-run` prints the plan; `ntfy-deploy status` reports the profile, URL, interface and listener or forwarder, and health. Exit codes: 0 ok, 2 invalid config, 3 unhealthy, 4 platform command failed.
The relay keeps `ntfy.server` on loopback in every profile, so the relay process never restarts; the ntfy child restarts when the phone-facing URL changes. On a native root `apply` and `status` read `ntfy.native` and `front.listen` from `ntfy-relay.json` and run no docker command; an answer of 503 with `"healthy":false` is the asleep front and counts as a healthy route. A container root is proxy-only and has no front or edge: the Docker publish is the host listener (Linux `127.0.0.1:<port>:8080`; Windows `<port>:8080`, reached at `[::1]:<port>`) and the forwarder reaches it there; a direct profile on a container root exits 2 because no edge exists there to bind the interface.

The image runs as uid 1000. A volume created by the earlier root image needs a one-time chown after the stop, see [windows-docker.md](windows-docker.md#23-build-context).

Publish from the host with `curl.exe`:

```powershell
$token = (Get-Content "$env:NTFY_RELAY_HOME\ntfy-token.txt" -Raw).Trim()
curl.exe -sS -H "Authorization: Bearer $token" -d "message" https://ntfy.example.ts.net/ntfy-proj
```

A rebuild-free config change goes through `ntfy-deploy apply` with the active proxy profile in `ntfy-deploy.json`; `ntfy-deploy mode` writes the `active` field for the network step. A manual `docker run` is supported only as the manual equivalent with `apply`'s exact values: the baked `server.yml` sets `attachment-cache-dir` and no `base-url`, so push and attachment links are wrong unless `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY` are passed, with the platform publish form from spec 10. Without those it is not a shortcut.

## 7.2 Auth and tokens

`server.yml` sets:

```yaml
auth-file: /var/cache/ntfy/auth.db
auth-default-access: deny-all
```

`auth.db` lives on the `ntfy-cache` volume in a container root, and in `<root>/native/data` on a native root; either way users and tokens survive a binary or container replacement. Anonymous read and write are denied. `/v1/health` stays anonymous for the healthcheck and for uptime checks.

An ACL row is one entry in `auth.db`: a user, a topic pattern, and a permission. `rw` allows publish and subscribe, `read` subscribes only, `write` publishes only, `deny` blocks both; `*` or `everyone` is the anonymous principal, left with nothing under `deny-all`.

The bootstrap is `ntfy-auth`, which runs the server CLI through `docker exec`, or the pinned native binary directly on a native root. Place `ntfy-auth.json` in the relay root, then:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" apply
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" apply --dry-run
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" status
```

`apply` creates the user, the `*` row, and the token file only where they are absent; a second run issues no write. A wiped token file is restored by one run. `status` reports the user, the access pair, and the token state without changing anything. Exit codes: 0 ok, 2 invalid config, 3 incomplete, 4 platform command or file failure. Spec 11 carries the config fields and the rules. The equivalent manual commands are `ntfy user add --role=user phone`, `ntfy access phone "*" rw`, and `ntfy token add --label=owner phone` inside the container; a non-interactive `user add` takes `NTFY_PASSWORD` from the environment. Tokens never expire unless `--expires` is set and carry the full rights of their user.

A native root replaces `container` with `native`, naming the pinned binary and the `server.yml` the relay writes (`native/ntfy.exe` under the root and `native/data/server.yml` in the data folder). Each CLI command runs that binary with `NTFY_CONFIG_FILE` set to the server config. ntfy creates `auth.db` on its first start and its CLI refuses every command until the file exists, so `apply` starts the server once when the file is missing, waits for it, and stops the child after the writes; an existing file starts nothing. `status` and `--dry-run` never start the server. The manual commands are the same without `docker exec`, with `NTFY_CONFIG_FILE` set.

A token can also authenticate with HTTP basic auth as an empty username plus the token as the password (`-u ":tk_..."`). A non-empty username with the token as the password returns `401`.

Show state and change a password:

```powershell
docker exec ntfy ntfy user list
docker exec ntfy ntfy access phone
docker exec -e "NTFY_PASSWORD=<new>" ntfy ntfy user change-pass phone
```

The `phone` user is the only principal, with one row, `*` read-write, since 2026-11-18. Any topic works with no host step; a new project that the relay should serve needs its folder to sit under a root in `projectRoots`, not an ACL row. The token is the only credential: the app carries it as a custom `Authorization: Bearer` header, and the relay and the MCP read `%LOCALAPPDATA%\ntfy-relay\ntfy-token.txt`. No password is used and the web UI has no login. The `system` and `admin` users and the per-topic rows are removed; the token is not duplicated on disk.

A user entry with the token in the password field returns `401`; the header is the only app credential.

Verified 2026-11-18: `phone` publishes and polls a topic that was never granted with `200`, and anonymous publish returns `403`.

Test enforcement over HTTPS:

```powershell
curl.exe -sS -o NUL -w "anon publish=%{http_code}`n" -d test https://ntfy.example.ts.net/ntfy-proj
curl.exe -sS -o NUL -w "token publish=%{http_code}`n" -H "Authorization: Bearer <token>" -d test https://ntfy.example.ts.net/ntfy-proj
```

Expected: `403` and `200`.

### Token rotation

`tools\rotate-token.ps1` rotates one token in two phases. The old token stays valid until the revoke phase, so a failed paste or restart cannot lock anything out.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tools\rotate-token.ps1 -User phone -RestartRelay
# copy the token from ntfy-token.txt into the app before revoking the old value
Get-Content "$env:NTFY_RELAY_HOME\ntfy-token.txt"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tools\rotate-token.ps1 -User phone -RevokeOld tk_old5678
```

The script reads the backend and the default user from `ntfy-auth.json` in the relay root; `-User` only overrides the user. A `container` backend runs the CLI through `docker exec`, a `native` backend runs the pinned binary with `NTFY_CONFIG_FILE` set to the relay's `server.yml`, and the native root must have started once so that file and `auth.db` exist. The issue phase creates the token, writes `ntfy-token.txt` atomically, and prints `TOKEN prefix=<8 chars>... file=<path>`: the full token appears only in the file, never in the terminal, so a transcript or a screen share holds no usable credential. With `-RestartRelay` it stops the relay, starts it with `ntfy-relay ensure`, and requires a `200` publish to `ntfy-probe` with the new token before it reports PASS; the probe targets the front on a native root and reads the bearer from a temporary curl config that is deleted in a `finally`. The relay holds the token it read at start until it restarts; each MCP process re-reads the token file on every tool call, so a rotation reaches it without a reload. The revoke phase refuses a prefix shorter than 4 characters, a prefix matching no token or more than one, and the token in the consumer file. The container path passes the old token to `ntfy token remove` on standard input rather than the command line; the native CLI has no stdin form, so that backend passes it as an argument. `-DryRun` in the issue phase prints the planned calls and the prefixes currently held; a revoke `-DryRun` prints only the planned remove call.

A temporary token carries an expiry and is the only kind that may. It serves a test device, a demo, or a one-off client, never the relay or the phone; the issue phase writes no consumer file and refuses `-RestartRelay`, `-RevokeOld`, or the live consumer path.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tools\rotate-token.ps1 -User phone -Expires 7d -Label demo
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tools\rotate-token.ps1 -User phone -RevokeOld tk_temp12
```

`-Expires` takes one unit, `Nm`, `Nh`, `Nd`, or `Nw`, with N from 1 to 9999. The issue phase reads `ntfy token list` back, fails when the server did not apply the expiry, and prints `TOKEN prefix=<8 chars>...` plus the computed UTC end; the full token is not printed. A plain issue asserts `never expires` the same way, so a live token cannot silently acquire an expiry. An expired token stays listed until it is removed and returns `401` like any other invalid token.

The relay holds the token it read at start until it restarts; the MCP re-reads the file on every tool call. A reload of the shared OpenCode service is shared with other sessions and runs only with approval. Rotation targets the auth config's user (`phone` in the shipped config); `-User` overrides it.

Rehearsed on `system` before that user was removed in 0.14.0 (2026-11-18): the new token was written, the relay restarted with it, the probe publish returned `200`, the revoked token returned `401`, and `send_file` delivered after `opencode reload`. Rehearsed on `phone`: the app carries the token as an `Authorization: Bearer` custom header with no user entry, `ntfy token list` showed a fresh access from the phone, and the revoked token returned `401`.

## 7.3 Startup and repair

`ntfy-deploy install` is the startup and repair step. It places the four binaries and, from the release's `native/` folder, verifies and places the pinned ntfy binary in `<root>\native`, sets `NTFY_RELAY_HOME` on Windows, writes `ntfy-relay.json` and `ntfy-auth.json` when they are missing, and registers one scheduled task from generated XML: `ntfy-relay-startup` at logon runs `<root>\ntfy-relay.exe ensure` directly; it starts no Docker process. A fresh root is native: the relay config names the ntfy child on `127.0.0.1:8811` and the front on `[::1]:8810` on Windows or `127.0.0.1:8810` on Linux, and the auth config names the same binary with `native/data/server.yml`. `install` writes the bootstrap `native\data\server.yml` before it starts the relay, so `ntfy-auth apply` has a config on a fresh root; the relay replaces the file at start with the active base URL. The relay starts its own child, so no container is involved; a container root keeps its files and returns through `unless-stopped` when the Docker daemon starts. It never writes `ntfy-deploy.json`; `init` creates that file once, `mode` rewrites it, and the native relay startup auto-switch rewrites only `active` when the first available stored profile differs. `apply` stays a deploy step. A re-run is the upgrade and repair step; it keeps the token, state, log, and any existing config. The install root must sit under `%LOCALAPPDATA%` on Windows or the user's home on Unix: the token, configs, and runtime file rely on inherited per-user ACLs, because Windows has no owner-only mode, and `install` prints a warning when the root is elsewhere. Exit codes: 0 ok, 2 refused or a file failure, 4 a platform command failed.

An existing container root moves to native with `ntfy-deploy install --migrate-native`. The flag moves `ntfy.server` to `127.0.0.1:8811`, adds the `native` and `front` blocks, and rewrites the auth config to the native block, keeping every other key. Stop the `ntfy` container first, because it publishes the front port; then run the migration, then `ntfy-auth apply`. The native auth database is new, so `apply` creates the principal and a new token, and the app needs that token. A second install reports the configs as kept. After the migration `ntfy-deploy apply`, `status` and `mode` read the record and run no docker command.

A 0.7.4 root migrates its deploy file once with `ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url>` while the network is connected. `init` keeps the container block, finds the interface for a direct address, and writes the record. The old portproxy rows are retired; delete them once, elevated, before the new relay binds the interface address. The new tool never runs `netsh`.

The native server config is rewritten at each native start: `base-url` is the active proxy URL or the direct interface's current address, and attachments live under `native\data\attachments` with the 72 h, 1 GiB total and 40 MiB per-file limits. ntfy serves no attachments without a base URL, so a root with no record starts without them. When the active profile or a direct address changes, the relay rewrites `server.yml` and restarts only its ntfy child; the relay process, lock and token do not change.

The read-only check is `ntfy-relay status`: config, lock pid, liveness and phase, state counts, the last log line, then the twelve startup rows, each PASS, FAIL, or SKIP. The last two rows report an elevated process and the install root's ACL, naming the root and the inherited per-user assumption. Once the config loads, it starts and repairs nothing and exits 0, so a FAIL line names the fault; an unreadable config exits 1 before the rows print. On a native root the container rows are SKIP, the `native` and `front` rows replace them, `edge` checks the active direct listener, `forwarder` checks a proxy public name, and an asleep front passes the health row with `asleep`. To act on a failure, re-run `ntfy-deploy install`, start the missing layer by hand, or read `logs\relay-ensure.log`.

The one task uses the user's interactive token, least privilege, `IgnoreNew`, `StartWhenAvailable`, the battery defaults, and a ten minute limit. The action names the windowless relay binary directly; the release binary is GUI-subsystem, so no console window opens. The relay start is `ntfy-relay ensure`: it checks the lock owner and starts the daemon detached, with output under `logs\`. The logon task covers a reboot; there is no periodic checker.

The PowerShell launcher and the startup check were removed in 0.6.0. The VBS launcher was removed in the current cleanup; the logon task now runs `ensure` directly. `docs\startup.md` carries the manual start order and the per-layer checks.

## 7.4 OpenCode notifications

Outbound is the Rust daemon since 2026-11-11 (0.5.0). `rust\crates\outbound` subscribes to `/api/event` and publishes session idle, execution error, permission prompts, `question` tool prompts, and assistant turn text to the project folder name as the ntfy topic, for example `ntfy-proj`. It runs in the relay process, not in the OpenCode server. Every message carries the `oc-out` tag, which the inbound relay ignores. The MCP tool `ntfy_send_file` sends one existing file on request. On a native root it publishes to `front.listen`, the same path the phone uses, so a send wakes a sleeping ntfy and is held until health; a root without a front keeps `ntfy.server`.

The `/api/event` stream has no replay cursor. It closes and reconnects after 90 seconds with no bytes, as does the ntfy subscription. Since 0.7.4 (2026-11-12) the daemon backfills completed assistant text: after a stream reconnect or a start it reads `GET /api/session/{id}/message` (`type=assistant`, newest first, cursor pages) and publishes text it has not delivered. Reconnect scope is the open turns, the session that published last, and the sessions the state file remembers; a cold start reads the newest 20 sessions per project root inside the 15-minute window, capped at 200 messages. One seen journal at `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-seen.jsonl` holds event ids and assistant message ids for 15 minutes (8192 ids at most). A message id is marked before its push and committed after it, so a live part and a backfilled message publish once and a restart inside the window republishes nothing. The journal is an optimization: if it cannot be read or written, the daemon logs once and keeps the in-memory window. Permission asks and question forms have no history endpoint and are not recovered. There is no event forwarder and no second feed; `/api/event` is the only source.

Gate 2026-11-12 (0.7.4): the forwarder was moved out and `opencode reload` ran, then the relay was stopped for 41 s while a gate turn completed. The start logged `backfill cold=true gap=<ms> sessions=20 messages=111 published=1` and the phone received `GATE-A`, `GATE-B`, `GATE-C` once. A second start of the same binary logged `published=0`. The forwarder, the loopback ingest, `ntfy-relay-forward.json`, and its bearer token were deleted; `.opencode\` is gone from the tree.

Configuration lives outside the repository, in the install root (`%LOCALAPPDATA%\ntfy-relay` on Windows, `~/.local/share/ntfy-relay` on Linux; `NTFY_RELAY_HOME` overrides). The paths below show the Windows default:

- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.json`: `outbound.enabled: true` plus the event switches, subagent suppression, permission delay, turn text, and auto-attach values.
- `~/.config/opencode/opencode.jsonc`: `mcp.servers.ntfy` (`type: local`, `command` = the relay binary plus `mcp`, `cwd: "."`, `codemode: false`) and the permission allow for `ntfy_send_file`.
- `%LOCALAPPDATA%\ntfy-relay\ntfy-token.txt`: the only token, read at daemon start and on every MCP tool call; the app keeps its copy. When the file is absent the daemon waits for it with one WARN and attaches it within a second, so a fresh root, `ntfy-deploy install`, and a logon start do not depend on the auth step having run first.

Verified 2026-11-11: the daemon logged `event stream subscribed`; one turn produced one `oc-out` text push; a long turn produced a 11361-byte `turn-*.md` attachment; a three-file turn produced three `oc-attach` pushes; a permission ask produced one `lock,oc-out` push 15 s after the ask; a question form produced one `question,oc-out` push; a child session produced none. An agent call to `ntfy_send_file` returned the plugin text and one `oc-out,oc-manual` push. Gap gate: see the 0.7.4 result above.

The publisher plugin `opencode-ntfy-with-questions@0.2.1` is removed; the patched copy was deleted in 0.7.0 and survives only in git history. The behavior text below describes the push format and behavior the Rust port implements.

Fields: project folder name, session id, error type and message, permission action and patterns, and the full question text plus options. Subagent idle and error events are suppressed. Permission notifications wait 15 seconds and are cancelled when the request is answered in time. A published permission ask is written to the ask registry with its session id, request id, title, and push time, plus a short code derived from the request id. The push ends with `Reply /allow <code>, /always <code>, or /deny <code>; with one ask, /allow is enough.` `/allow`, `/always`, and `/deny` resolve that record; the routing target is never consulted for a permission reply.

A published question form is written to the form registry with its session id, form id, topic, title, and visible fields before the push. The push carries the question and its options and ends with `Reply with /answer and your answer in your own words.` The relay does not interpret the answer: `/answer` followed by any text cancels the newest pushed form with that text as the reason through `DELETE /api/session/{session}/form/{form}?message=<reason>` (`session.form.cancel`), so the desktop form closes at once and the assistant reads the free text. A 404 or 409 removes the record and answers `that question in <title> was already answered`; any other 4xx keeps the record and pushes the server reason. The registry is `ntfy-relay-forms.json` in the relay root, holds 64 forms, and prunes quarantined copies after 7 days.

Turn text: `session.text.ended` parts are buffered per session, sorted by event time then ordinal, and published once at the terminal event. The terminal is debounced for 3 seconds so `session.execution.succeeded` plus `session.status idle` cannot produce two pushes. Text up to 3400 UTF-8 bytes is inline; larger text becomes a `turn-<session>-<unix>.md` attachment with a 500-character summary. A buffer that reaches 10 minutes without a terminal event publishes its text as a partial with the `partial` tag; the tracker holds at most 256 turn states, and a new state at the cap publishes the oldest buffered text as a partial first. `session.execution.failed` publishes the error and any partial text; `session.execution.interrupted` publishes partial text with an `(interrupted)` marker. The turn text push title is the folder name only; idle, error, permission, question, attachment, and relay pushes keep their event suffix.

Link safety: the Android client linkifies any token that looks like a domain, so `readme.md` became a link to the `.md` country domain and opened a scam site. Extensions must never be read as links. Outgoing turn text, file titles, file messages, and relay acks therefore pass through the link filter: `core::link_safe`. The TLD table is generated from `tools\link-safety\tlds.txt`, and `npm run tlds` fails when the Rust table drifts. A token whose last label is one of the 68 entries in `core::link_safe::ALLOWED_TLDS` stays as written: ae ai app at au be bg biz blog br ca ch cloud cn co com cz de dev dk edu ee es eu fi fr gov gr hk hr hu ie il in info int io is it jp kr lt lu lv mil mx net nl no nz online org pl pt ro se sg shop si site sk store tech tw ua uk us za. Every other token that ends in a real IANA top-level domain, or in any two-letter suffix, has its last dot replaced with `[.]`, so `readme.md` is published as `readme[.]md`. Scheme URLs and dotted names that are not domains, such as `package.json` or `main.mjs`, pass through unchanged. The long-text attachment keeps the raw turn text up to the 2 MB per-turn cap; later parts are dropped and logged once.

Files: new media and document files created during a run are auto-attached at the terminal. The allowlist is png jpg jpeg webp gif bmp tiff svg avif heic mp3 wav ogg flac m4a aac opus mp4 webm mov mkv pdf txt md csv docx xlsx pptx epub zip 7z tar gz. `.git`, `node_modules`, `.cache`, `.ntfy-inbox`, `.opencode`, `logs`, `dist`, `build`, `bin`, `target`, `venv`, `.venv`, `__pycache__`, `temp`, `resources`, and `.scratch` are excluded. Caps default to 8 files, 10 MB each, and 30 MB per turn; the accepted range is 1 to 16 files, 1 to 20 MB per file, and 40 MB per turn. Cap skips produce one summary line at min priority. Each file is one push tagged `oc-out,oc-attach` with title `<project> - <filename>` and message `<bytes> bytes`. New source files and modified existing files are not attached. OpenCode's native `filesystem.changed` event only fires for files watched through the API, and the server's recursive watcher does not report nested directories reliably, so the daemon scans the project at the terminal for files whose creation time falls inside the run; a root-level watcher is a real-time supplement. The scan costs one project walk per turn and is capped at 20000 entries. The MCP tool `ntfy_send_file` sends one existing file on explicit request: `path` plus optional `message`, project-confined, 15 MB limit, tags `oc-out,oc-manual`, never throws; a refusal returns `isError: true`.

Verified 2026-11-08: the idle probe arrived after a restart; an induced `session.execution.failed` push arrived on the phone. That probe exposed duplicate idle and error pushes from two loaded locations. The first gate read the wrong field and failed open; it now reads `location.directory`, covers idle and error, and passes offline assertions including the native session JSON fields. Live re-check after the second restart: one `session error` push at 19:38:52 and one `session idle` push at 19:39:18, with both locations loaded.

Phase 2 verified 2026-11-08 with the real handler and ntfy client against the live server: one inline turn push and one long turn push arrived on `ntfy-proj` with `oc-out`; the `.md` attachment content matched the source exactly. Offline assertions cover topic derivation, assembly order, debounce, subagent suppression, the 3400-byte threshold, the attachment name, the client topic override, and the phone config sections.

Folder topic re-verified 2026-11-08 after the prefix removal: one turn push, title `ntfy-proj - Folder topic verify`, body `folder-topic-ok`, tag `oc-out`, no duplicate.

Long text re-verified 2026-11-08 on the folder topic: one `oc-out` push carried a `turn-ses_e42c-1794176892.md` attachment of 5340 bytes. The attachment size field matched the download, the inline summary was the first 500 characters, the begin marker was present, and the end marker was the last line. No duplicate push appeared.

Two locations loaded re-verified 2026-11-08: a second location with its own active plugin instance received the same server-global terminal frames. One turn in `ntfy-proj` produced exactly one `oc-out` push there and zero messages on the second topic (`ntfy-probe`). The gate reads `SessionInfo.location.directory` and fails open only when the session lookup fails.

`ntfy_send_file` verified live 2026-11-09: a 70-byte PNG produced one `oc-out,oc-manual` push on `ntfy-proj`, title `ntfy-proj - phase3-probe.png`, message `phase3 manual`, attachment type `image/png` and size 70.

Auto-attach verified live 2026-11-09: a nested PNG and MP3 created during a turn produced exactly two `oc-attach` pushes (70 and 64 bytes, priority low) with the expected titles; a new `.ts` file and a previously existing modified file produced none. The native event feed and the server-side recursive watcher do not cover nested directories, so the terminal scan is the source of truth; the offline suite covers the scan, allowlist, excluded directories, caps, and MCP tool behavior.

Rust outbound verified live 2026-11-11 on `ntfy-proj`: turn text, a long turn (`turn-ses_e343-1794421292.md`, 11361 bytes), a three-file auto-attach set, a `net user` permission ask pushed 15 s later, a question form, and a child session with no push. The MCP tool call returned `Sent gate-set-1.md (3 bytes) to the phone.` with `oc-out,oc-manual`.

The ntfy version is pinned at 2.38.2; re-audit the server and the Android client before upgrading.

## 7.5 Phone continuation relay

Status: the Rust daemon is the live path in both directions since 0.5.0. Inbound text and attachments, outbound turn text, auto-attach, `ntfy_send_file`, the phone permission commands, and question forms are verified live. Round 2 hardening is implemented: atomic lock, compact state with quarantine, a separate replay cursor, publish timeouts, a transport rule that uses HTTPS except on a loopback host, case-insensitive commands, and a 150-topic subscription cap. Command and control is table-driven with a capability gate and a 60 s confirm hold. The Rust port in `rust\crates\inbound`, `rust\crates\outbound`, and `rust\crates\app` is the only implementation; the Node relay was deleted in 0.8.0. Section 7.9 covers the build, smoke, and cutover.

The topic is the project canonical path's folder name, unchanged: no prefix and no slug. Names outside `[-_A-Za-z0-9]{1,64}` are skipped with a warning. The daemon holds one SSE subscription for all project topics, ignores messages tagged `oc-out`, and routes accepted text into an existing session; free text never creates one. A JSON command table at `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-control.json` supplies the control verbs (`new`, `sessions`, `to`, `auto`, plus `help` and `status`), with built-in defaults when the file is missing; `/steer`, `/compact`, `/allow`, `/always`, `/deny`, and `/answer` stay native. Commands are matched case-insensitively; text starting with `/` that is not a command or a desktop-only verb, such as `/usr/bin/env is missing`, is delivered as a prompt, while a desktop-only verb such as `/btw` answers the unknown-action ack. The subscription covers at most 150 topics; above that it keeps the 150 with the newest activity and logs the rest. Inbound attachments are saved to `.ntfy-inbox` under the project; the relay prunes that directory at startup and every 6 hours, deleting only `<epoch>-<name>` regular files older than 7 days. The Rust inbound path adds a 200 MB per-project byte budget: the oldest matching files are pruned first, and a message that still does not fit gets one error push and no prompt. It limits prompts to 30 per minute per topic with a burst of 10; `/steer` counts, and a burst above 10 gets one `rate limited` error push and no prompt. It also requires attachment URLs to use the `ntfy.server` host or a host of the active profile (the `url` host for a proxy profile, an interface address for a direct profile) at each step. Acks and error pushes pass through the same link filter, so a session title or a `/to` argument that contains a file name cannot become a link.

Routing needs no command. Every text resolves against the session list fetched from OpenCode for that project. A one-shot target set by `/new` or `/to` wins, then the session that accepted the previous prompt inside 10 minutes while no other non-child session was active after it, then the session with the newest activity where activity is the later of `time.viewed` (desktop use) and `time.updated` (any message). A running session breaks an activity tie, then the previous target, then the id. Child sessions are never targets. A stored hint outside its window is ignored, so no decision outlives the evidence and a stale target cannot capture messages. `/sessions` and `/to` list numbers and titles; no command takes a session id. Permissions resolve the ask that was pushed, never the target. Free text never creates a session: start one on the host, or send `/new` to create one and send the next message to it.

Local configuration, not committed, in the relay root `%LOCALAPPDATA%\ntfy-relay\`:

- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.json`: server, token file, `projectRoots`, `adapter` block (`agent` and `model` for created sessions), state and log paths. `opencode.command` is accepted and ignored. `projectRoots` holds any number of roots since 0.3.0; an empty list serves no topics. Each discovered project folder name is a topic, and discovery keeps the newest 150 topics. Two roots whose folders share a name collide on one topic: the more recently active project wins and the relay logs a duplicate-topic warning.
- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-control.json` (optional): command table. Built-in `new`, `sessions`, `to`, `auto`, `help`, and `status` when absent; invalid content stops the relay at startup.
- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-state.json`: routing hints (`last`, `pending`) and processed message ids, compact JSON. A file that is oversized, not UTF-8, invalid JSON, or another version is renamed to `.corrupt-<ms>`, backups older than 7 days are removed at startup, and the relay starts empty; a read error stops the relay and is logged.
- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-asks.json`: published permission asks, compact JSON, mode 0600. Each record holds the code from the push, the request id, the session id, the session title, and the push time. Written before the push, removed on a reply or a desktop answer, capped at 512 records and evicted oldest first. A file that is unreadable, larger than 1 MiB, not UTF-8, invalid JSON, or another version is quarantined to `.corrupt-<ms>` and the relay starts with an empty registry; startup never blocks on it.
- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.log`: log, rotates at 5 MiB, default level `info`, prompt text never written. The heartbeat line carries topic count, last event age, and queue depth.
- `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-state.lock`: single-instance lock, created atomically with `create_new`, carrying the pid, start time, start phase, and image path.

Round 2 behavior: an unreadable lock fails closed instead of being deleted; the replay cursor and the processed id are recorded once a message is accepted, before delivery, so a queue drop never skips messages; publish calls abort after 10 seconds; an attachment URL must name the `ntfy.server` host or the active profile's host, HTTPS at every redirect except a loopback host, with at most 3 followed redirects; acks are capped at 3400 bytes; at shutdown the relay aborts the SSE stream, waits up to 5 s for each task (a 6 s bound), logs the dropped count, then releases the lock.

Run it detached through `ensure`. The command is idempotent: with a live lock it prints `running pid=<n>` once the relay is subscribed and `starting pid=<n>` while it waits for its token, and it exits without spawning a second process either way. A config with `enabled: false` stops a live relay and prints `disabled`. Otherwise it starts the binary hidden, waits up to 60 seconds for the lock, and reports the new pid. The root is `NTFY_RELAY_HOME`, else the binary's directory; the state, log, asks, and journal paths come from the relay config.

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" ensure
Get-Content "$env:NTFY_RELAY_HOME\logs\relay-ensure.log" -Tail 3
```

Run it in the foreground for debugging:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" run
```

The Rust suite is the acceptance gate: `cargo test --workspace` under `rust\`.

Verified 2026-11-08 on the Node relay, deleted in 0.8.0: 40 tests passed on Windows and WSL. A text message published to `ntfy-proj` with the phone token produced exactly one prompt in the existing running session, no new session, and one `oc-out` ack. A relay restart filtered the replayed message as a duplicate. A PNG attachment was saved to `.ntfy-inbox` and prompted successfully; an absolute Windows path in `files[].uri` was rejected with HTTP 400, while `file:///C:/...` was accepted, so the relay always sends `file://` URIs. The suite reached 94 cases on 2026-11-10, in the Node era, before the Rust suites replaced it.

Verified 2026-11-09, before 0.11.0, against real pending permission requests in a scratch session: `/to` pinned the session and wrote the state pin; `/allow` approved once and the `del` command ran; `/always` approved the session-wide pattern and the command ran; `/deny` rejected the request and the tool returned a declined error. Each command produced exactly one ack on `ntfy-proj`. `/always` writes a saved approval row to the local permission table for the project, so the live test rows were removed afterwards.

Verified 2026-11-09 for phase 4: with the relay already running, the wrapper reported `PASS relay-running` and the node process count stayed at one. After a forced stop, the wrapper started a new process, the lock pid matched, the log reached `subscribed`, and the startup check returned all PASS including `relay-process` and `relay-heartbeat`. The first real reboot exposed a hang: the wrapper used `Start-Process`, node inherited the check's stdout pipe, and the check stopped after `PASS podman-binary` with the Podman machine still down. The wrapper then spawned through WMI and the check invoked it with `Start-Process -Wait` (commit `e3f2b44`). Cold start re-verified with the relay and the Podman machine stopped: all PASS, container healthy, HTTPS 200, relay `subscribed`, one node process. The phone then sent `reboot-ok`: the relay accepted it, published a `queued` ack, prompted the newest session, and the turn push `reboot-ok` arrived with tag `oc-out`. The wrapper and the check were removed in 0.6.0.

Modern standby verified 2026-11-09: the host entered S0 Low Power Idle at 12:36:18 and resumed at 12:37:27, 69 seconds later, exit reason keyboard, no login. Connectivity in standby is disconnected by policy, yet the frozen SSE stream resumed without a reconnect line; the 45-second keepalive ticks show a 113-second gap. The phone message `wake-ok` was accepted 27 seconds after the resume and routed to the same session. While the host is in standby the network is off, so a phone publish fails and nothing is stored; resend after resume. A message accepted just before the standby transition is recovered by the relay replay window.

## 7.6 Message flow and inbound requests

The host accepts phone publishes only on the active profile. On a native root a direct profile binds the interface address on the profile port, and a proxy profile leaves the public path to the VPN client's forwarder and keeps the front on loopback. On a container root the profile is proxy-only and the Docker publish is the host listener. The relay reaches ntfy on loopback with both backends.

Host to phone: the Rust outbound task publishes to the ntfy child on loopback; ntfy stores the message and the phone's subscription receives it. The base URL the phone uses is derived from the active profile.

Phone to host: the phone posts to that phone URL: `https://<name>` through the client's forwarder or TLS terminator on a proxy profile, or `http://<interface-address>:8810` on a direct profile. ntfy receives it on the front or the edge (native root), or on the published port (container root). The relay holds one long-lived SSE GET to ntfy on loopback, reading the topic set (`sse.rs` in Rust; `buildSseUrl` was the deleted Node relay's builder), with comma-separated topics and `since=now minus replay window` on the first connection.
Keepalive frames hold the connection open; a dropped stream reconnects with 1 to 60 second backoff, resets the backoff only after a connection stayed up 60 seconds, times out response headers after 30 seconds, closes after 90 seconds with no bytes, and replays from `since`.

Consequences:

- The phone is the only client that crosses the private network; the relay's ntfy connection stays on loopback.
- On a proxy route the host listener is the client's forwarder or terminator on the private interface plus the loopback front (native root) or the Docker publish (container root). On a direct route (native root) the relay edge binds the profile's interface address; the loopback front stays. Neither path adds a firewall rule; the OS prompt and the tight rule are covered in [Firewall and the relay](firewall.md).
- A proxy profile accepts no publishes on the home LAN. A direct LAN profile accepts them on the interface address and port; a LAN link probe then reports the host as reachable.
- Wake-on-LAN is the one path that is not client-initiated. The magic packet is L2 and must reach the NIC from the home LAN; the private network is L3, so the phone cannot deliver it over the VPN.

## 7.7 Host sleep and resume

Host sleep stops the relay, the front and the native ntfy child; a container root also stops the container with the Docker daemon. This is not the idle sleep of the native child, which stops only ntfy and leaves the relay and front up. The network is off, so a phone publish during host sleep fails and is not stored; resend after resume. A short sleep can leave the relay's TCP stream intact, in which case no `subscribed` line appears after resume; a longer sleep drops the socket, and the relay reconnects with backoff up to 60 seconds and logs `subscribed`. A message accepted just before sleep is recovered by the replay window, which outlives the heartbeat and the turn buffer but not the cache. Long sleeps can require a login.

Remote host wake stays a future goal: local input and wake timers exist, and the Intel Wi-Fi 7 NIC is wake-armed for a LAN magic packet, but WoL is L2 and the private network is L3, so the phone cannot resume the host. No inbound rule is allowed.

## 7.8 Remote host wake: parked

Wake-on-LAN over Wi-Fi is not a reliable remote path. The NIC can capture a magic packet and stay associated through modern standby while the host still exits standby only on local input, and a laptop BIOS usually exposes no wake control. Hibernate may be blocked outright by the virtualization driver Docker Desktop uses.

Conclusion: remote host wake needs a host where the platform supports it, which in practice means Ethernet WoL from S4 or S5 on a desktop board; test Wi-Fi wake only where the card and access point both support it. The phone side needs no change: the verified sender already emits a standard magic packet, and its status probe cannot work against a host that exposes nothing on the LAN ([section 7.6](#76-message-flow-and-inbound-requests)).

## 7.9 Rust daemon: build, smoke, cutover

The live path is the Rust daemon since 2026-11-11 (0.5.0; supervision in 0.6.0; reconnect backfill in 0.7.4 on 2026-11-12). `rust\crates\app` builds `ntfy-relay run|mcp|ensure|status` with the same filter, routing, control, permission, attachment, and retention behavior, plus the outbound event subscription, the task supervisor, and the MCP stdio server. The Windows release binary is cross-built at `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.exe` and started hidden through `ntfy-relay ensure`. Service discovery reads `~/.local/state/opencode/service.json` and uses its URL, pid, and password; `opencode.baseUrl` remains an optional override. A missing or dead registration starts the relay degraded on a placeholder client, and the reload picks the registration up when OpenCode appears. After a transport error or HTTP 401 the client re-reads the registration and swaps only when the URL or password changed.

Build and test on the target OS from `rust\`:

```bash
cargo test --workspace
cargo build -p ntfy-relay-app
```

The result runs on that OS only. A Windows cutover needs a Windows build: `cargo build -p ntfy-relay-app` produces `rust\target\debug\ntfy-relay.exe`. A release build for all four tools is `cargo build -p ntfy-relay-app -p ntfy-relay-deploy -p ntfy-relay-auth -p ntfy-relay-admin --release --target x86_64-pc-windows-gnu`. The gnu target needs `x86_64-w64-mingw32-windres`; an MSVC build needs `rc.exe`, and its absence fails the build instead of producing a binary without the icon or version block. CI compiles and tests the workspace on `windows-latest`.

The daemon resolves its config in this order: `NTFY_RELAY_CONFIG`, else `<install root>/ntfy-relay.json`, where the root is `NTFY_RELAY_HOME` or the directory that holds the running binary. It discovers the shared service from `~/.local/state/opencode/service.json`; `opencode.baseUrl` overrides the discovered URL and then uses the password from `~/.config/opencode/service.json`. It also needs the token file, and `adapter.agent` plus `adapter.model` for `/new`. `opencode.command` is accepted and ignored: the Rust client talks HTTP.

Smoke with a temporary state file and log, so live state is untouched. Copy the live config into `temp\rust-smoke\`, set absolute `stateFile` and `logging.file` under that folder, set `logging.echo` to true, and set `NTFY_RELAY_CONFIG` to the copy. No `opencode.baseUrl` is needed while the shared service registration is current. Set `ntfy.tokenFile` absolute as well when the home directory differs from the live one: `~` is expanded before the daemon reads the token.

Run the build for the OS that will run the relay. A Linux binary resolves `~` against the Linux home and `127.0.0.1` inside its own network namespace, so a smoke against a server on another OS needs a native build there or a `baseUrl` both sides can reach. The shared registration is read from `<home>/.local/state/opencode/service.json`, and the override password from `<home>/.config/opencode/service.json`; point `HOME` at the right profile when the process runs under a different account or sandbox.

Stop the relay before the smoke: both processes read the same lock path when they share a state file, and the second process exits 4 on a live lock. There is no stop script; a hard stop leaves a stale lock, and the next start replaces a readable dead pid once. Never delete a lock held by a live pid.

Smoke checks:

- the log lists `topics now` with the project and then `subscribed`;
- `/help` returns one ack;
- one text prompt reaches a session;
- one attachment lands in `.ntfy-inbox`;
- on Linux, Ctrl+C finishes the current message, drops queued messages with one log line, joins the outbound and SSE tasks with a 5 s grace and a 6 s bound per task, and removes the lock; the Windows build is windowless and is stopped by pid, which leaves the lock for the next start to replace;
- `ntfy-relay status` prints the config, lock pid and liveness, state counts, and the last log line, then the read-only platform rows of the startup check (docker, container, native, front, edge, forwarder, legacy files, health, elevated, ACL). It starts nothing, a FAIL line does not change the exit code, and it does not prove the subscription.

Cutover (done 2026-11-11): `ntfy-relay.exe` moved to the install root, then `bin\ntfy-relay\`; it now lives at `%LOCALAPPDATA%\ntfy-relay\`, and `ensure` starts it. The outbound cutover followed on the same day: set `outbound.enabled: true`, remove plugin 0.2.1 from `opencode.jsonc`, register `mcp.servers.ntfy` with `codemode: false`, and restart the relay through `ensure`. Rollback: run a previous `ntfy-relay.exe` build from the same folder. The Node relay was deleted in 0.8.0, so there is no implementation switch; `relay.implementation` in an old config is ignored. Do not restore the deleted publisher plugin. Do not run two relays against the same state file: the lock rejects the second with exit 4. Do not run both publishers: every push would double.

Check the routing hint after a cutover or a long gap: `status` prints `targets` and `pending` counts, and `/status` on the phone prints the target. There is no pin to clear. A one-shot target from `/new` or `/to` expires after 10 minutes or one message; `/auto` drops it early. Routing then follows the newest desktop activity; opening or using a chat updates `time.viewed`, so open or type in the intended chat.
