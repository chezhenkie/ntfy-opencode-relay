# 8. Troubleshooting

GitHub 504 on release downloads: use the API asset endpoint with `Accept: application/octet-stream`; resolve the asset ID from the release JSON first.

`docker` not recognized on Windows (container root): the shell predates the Docker Desktop PATH update. Prepend `C:\Program Files\Docker\Docker\resources\bin` or open a new shell.

Healthcheck missing from the image (container root): rebuild with `docker build`; it keeps the Dockerfile `HEALTHCHECK`.

Container cannot bind a low host port (container root): keep the container port at 8080 and publish the high host port 8810, as this setup does.

The phone cannot reach the Windows container: a container root is proxy-only and has no front or edge, so the forwarder must target `[::1]:8810`, the address the host uses to reach deploy's Windows publish form (`8810:8080` with no host IP under Docker Desktop). A portproxy row is retired; remove an old one once. Do not create a v4tov4 rule to `127.0.0.1` for a container root.

No inbound firewall rule is needed for the private address (the tight rule in [Firewall and the relay](firewall.md) is the optional administrator-owned exception). The listener is on the private address and loopback only, never the internet; the VPN client's inbound rule already allows the private path. A Windows firewall prompt on the relay's first listen is the OS asking for that rule. Allow writes TCP and UDP, any port, any remote; Cancel or close writes two block rules that override the peer allow and stop the phone. The tightest rule, if one is used, is program, TCP 8810, the phone's exact address and the VPN adapter, covered in [Firewall and the relay](firewall.md).
Delete either prompt set with `netsh advfirewall firewall delete rule name="ntfy-relay.exe"`, elevated.

The TLS terminator refuses to start: certificates must be enabled for the private DNS name, and the terminator must be enabled for the node. A failed certificate request confirms it is off.

Android notifications are delayed: confirm the F-Droid build is installed, the VPN client is connected, the "Subscription Service" notification is present, and ntfy is exempt from battery optimization.

Android still shows Firebase: the Play Store build is installed. Uninstall it and install the F-Droid build.

Permission denied on `cache.db` or attachments (container root): the image runs as uid 1000. Chown the cache volume to `1000:1000` while the container is stopped; do not run the container as root. A volume from the earlier root image needs that one-time chown.

Port already in use on Windows: check `Get-NetTCPConnection -LocalPort 8810 -State Listen`; stop the relay with `ntfy-admin stop` before republishing. On a container root, stop the container.

Container does not return after the Docker daemon starts: check the restart policy and that the daemon service is enabled.

```powershell
docker inspect ntfy --format '{{.HostConfig.RestartPolicy.Name}}'
docker info --format '{{.ServerVersion}}'
```

Expected: `unless-stopped` and a daemon version. On Linux the daemon is the `docker` service (`systemctl is-enabled docker` reads `enabled`); on Windows Docker Desktop must be running.

Containers disappear after the daemon stops: expected while the daemon is down. Start Docker Desktop or the `docker` service again; the `unless-stopped` policy restores the container.

`401` or `403` on publish or poll: auth is on and the request has no token. Use `-H "Authorization: Bearer <token>"`, or basic auth with an empty username and the token as the password. `/v1/health` stays open.

Phone says `not authorized` after a token change: the app's user form sends basic auth as `username:password`, and a token in the password field returns `401`. If Settings -> General -> Manage users holds an entry for the server, delete it and set the token as a custom `Authorization: Bearer tk_...` header. The app sends a stored user and the custom header on the same request, so the two must not coexist; the `phone` account's password is random and not recorded.

The add dialog shows `This topic requires you to login. Please type in a username and password.` when `AddFragment.checkReadAndMaybeShowLogin` gets `401` or `403` from `GET /<topic>/auth` and no user is stored for that base URL. With an empty Manage users list there is no user to delete: the custom header is missing for the exact base URL, or it holds a stale token. `Repository.getCustomHeaders(baseUrl)` matches the string exactly, so `http://host:8810` and `http://host:8810/` are separate entries. An `Authorization` entry for that URL is edited in place; the dialog refuses a second header with the same name and URL (`custom_headers_dialog_error_duplicate`). `GET /<topic>/auth` returns `200` with the correct `Authorization: Bearer <token>` and `403` without it.

Phone loses a topic after the host switches profiles: each app subscription stores its own server URL and looks up the custom header for that exact URL. Add an `Authorization` header for each server URL, subscribe the same topic once per URL (the second through "Use another server"), and on a switch set Settings -> General -> Default server to the active URL for new subscriptions and sharing; existing subscriptions keep their stored URL. [The phone manual](phone-app-user-manual.md#two-server-urls-and-switching-vpn) has the steps.

Web UI login: the page at `http://<host>:8810/` loads as the anonymous principal (`GET /v1/account` reports username `*`, role `anonymous`) and has no usable account. `enable-login` is not set, and the `phone` account's password is random and not recorded. The app is the client.

Startup check missing after logon: run `Get-ScheduledTask -TaskName ntfy-relay-startup`. `install` registers the one task; a logon trigger without `<UserId>` fails with `Access is denied`.

Relay not receiving: run `& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" ensure` and read `logs\relay-ensure.log`. A failed start points at `logs\relay-stderr.log` (usually a bad config). A missing token file is not a failure: the relay logs `token: ... is missing or too short; waiting for ntfy-auth apply` and attaches the file when it appears, so check `ntfy-auth status` rather than the start. The relay log is `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.log`; a healthy process prints `subscribed` and a `heartbeat` line every 5 minutes. If the lock pid is stale, ensure replaces it once.

Rust daemon starts with `opencode: no service registration at ...` or `opencode: registration ... points at pid ..., which is not running`: this is one WARN, not an exit. The relay starts degraded on `127.0.0.1:1` and reloads the registration on the first retry after OpenCode appears, so a logon start ahead of OpenCode recovers on its own. The shared registration lives at `~/.local/state/opencode/service.json` and carries the URL, pid, and password. `service.json` under `~/.config/opencode` is only the explicit-server password.

Rust daemon logs `opencode: registration ... points at pid ..., which is not running` after a reboot: the relay started before OpenCode rewrote `service.json`, so the file still named a pid from the previous boot. The WARN is expected; the relay starts degraded and picks the registration up when OpenCode appears. If routing stays down after OpenCode is up, check the registration and the log for `rediscovered`.

Startup and repair run the relay through `ntfy-relay ensure` and verify the process against the lock pid. Keep `ntfy-relay.exe` in the install root (`%LOCALAPPDATA%\ntfy-relay\`); the logon task matches that image name.

Phone messages arrive in an old session: routing follows the desktop's most recent activity, which is the later of `time.viewed` and `time.updated`, so opening or using a chat on the desktop sets the next target, because opening a chat updates `time.viewed`. Open or type in the intended chat on the host before sending. A one-shot target from `/new` or `/to` expires after 10 minutes or one message; `/auto` drops it early.

Empty console window from the relay: the current start has no visible window, because the release binary is windowless and the logon task runs it directly. A visible window means a hand start from a console; close it or restart through `ntfy-relay ensure`.

Running OpenCode under Herdr, tmux or screen: no effect on the relay. The relay is a host process outside the terminal, so pushes, permission asks and phone replies work the same; Herdr's needs-you view is internal to Herdr and reads agent status only, not `ntfy-relay-asks.json`, and adds no permission verb. Answer asks in the OpenCode dialog or with `/allow`, `/always` and `/deny` on the phone.

Relay dies after logon: start it with `ntfy-relay ensure` and read `logs\relay-ensure.log` (one line per start or failure). There is no periodic watchdog; the logon task covers the next logon only.

Shell window flashing from the logon task: the task action is `ntfy-relay.exe ensure` and the release binary is windowless, so a visible window means the task still names a script or a console build. Re-run `ntfy-deploy install` from the release folder to rewrite the task.

File name opens a scam site on the phone: the client linkifies any domain-shaped token, and a name such as `readme.md` points at the `.md` country domain. Pushes now show `readme[.]md`; the Rust path defangs everything outside the allowlist. If a bare file name becomes clickable again, the running path skipped the filter: check `core::link_safe` in the daemon and restart the relay.

Host in modern standby: host sleep stops the relay, the front and the native ntfy child; a container root also stops the container with the Docker daemon. This is not the idle stop of the native child, which leaves the relay and front running. The network is off, so a phone publish during standby fails and is not stored; resend after resume. Resume is instant, though a long sleep can require a login. The relay's TCP stream can survive a short sleep, so no `subscribed` line appears after resume; a longer sleep lets the relay reconnect with backoff. Wake-on-LAN is not a remote path: magic packets are link-local and the private network is L3. Keep the host awake on AC when remote notifications must be continuous.
