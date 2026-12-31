# Startup, stop and restart

The stack is three layers: the host services and route, the ntfy server, and the relay. Check them in that order, because a failure in one hides the next. Commands run at the repository root in PowerShell 5.1 on Windows; Ubuntu commands are at the end.

A fresh root is native: the installer writes the bootstrap `native\data\server.yml`, the relay owns ntfy as a child, replaces that file with the active base URL, starts it on `127.0.0.1:8811` and runs the front on `[::1]:8810` on Windows or `127.0.0.1:8810` on Linux. A direct profile adds the interface listener; a proxy profile leaves the forwarder to the VPN client. There is no container step. The `docker` commands below describe a container root, which is proxy-only and keeps its config until `ntfy-deploy install --migrate-native` moves it.

## Check everything

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" status
```

The report is read-only: the config, lock, state, and last log line, then twelve rows: `docker-binary`, `docker-daemon`, `container-present`, `container-health`, `native`, `front`, `edge`, `forwarder`, `relay-root-clean`, `https-health`, `elevated`, and `acl`, each PASS, FAIL, or SKIP. Once the config loads, it starts and repairs nothing and exits 0 as a report, so a FAIL line names the fault; an unreadable config exits 1 before any row prints. The start or repair step is the logon task, or `ntfy-deploy install` from a release folder. On a native root the four container rows read `SKIP <row> native shape`, `native` names the pinned binary and its idle window, and `front` connects to the loopback listener. `edge` reads the active direct profile, resolves its interface, and connects to the address on the profile port; it reads `SKIP <id> proxy` for a proxy profile. `forwarder` connects to a proxy profile's public name; it reads `SKIP direct profile` for a direct profile. `https-health` against a front that is holding ntfy asleep prints `PASS ... asleep`, not a fault; the asleep state is the designed state, `/v1/health` stays local and never wakes the child, and an authenticated phone request (subscribe/read or write) wakes the sleeping child.

The server side alone is one command:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" status
```

Expected output names the active profile and URL, then the platform and backend; a direct native profile adds the interface and its addresses, and a proxy profile adds the forwarder. The health line follows (`health: 200`, or `health: 503 (asleep)` on a native front), then `listener:` lines and `status: ok`. Exit 3 means the active profile is not healthy: the interface has no current address, the listener does not answer, the forwarder does not accept a connection, or the application health is not a valid body. Exit 2 means the deploy record is invalid. Exit 4 means a platform command failed.

`ntfy-deploy status` resolves the active direct interface and probes each current address on the profile port; it opens a TCP connection to the proxy URL for a forwarder check. It runs no docker command on a native root and no netsh on any root. The relay's own health row uses `front.listen` when configured, else `ntfy.server`; both are loopback in the shipped config, and `NTFY_HEALTH_URL` overrides the URL for the relay status report. Either check proves the server answers, not that the phone route works from the phone. Check the route by name with `curl.exe -sS https://<private-dns-name>/v1/health`.

## Check one layer

| layer | check | expected |
|---|---|---|
| private network | `Get-Service Tailscale` | `Running` |
| forwarder | `tailscale serve status` | a 443 route to the loopback front (native root) or the Docker publish (container root) |
| direct edge | `Get-NetTCPConnection -LocalPort 8810 -State Listen` | the interface address on 8810 |
| loopback front | `Get-NetTCPConnection -LocalPort 8810 -State Listen` | `::1` on Windows, `127.0.0.1` on Linux |
| Docker daemon | `docker info --format '{{.ServerVersion}}'` | a version on a container root |
| container | `docker ps -a --filter 'name=^ntfy$' --format '{{.Names}} {{.Status}}'` | `Up ... (healthy)` |
| relay | `& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" status` | `lock ... alive`, a heartbeat log line within 12 minutes (the heartbeat runs every 5 minutes by default), and the platform rows |
| relay endpoint | `& "$env:NTFY_RELAY_HOME\ntfy-admin.exe" status` | `pid:`, `started:`, the roots, and the live topics |
| logon start | `Get-ScheduledTask -TaskName ntfy-relay-startup` | `Ready` |

`ntfy-relay status` proves the process and the lock, not the subscription; `ntfy-admin status` proves the control endpoint and shows the live topic set; the last relay log line covers the subscription. The status rows are a read-only report: once the config loads they start and repair nothing and exit 0, so a FAIL line names the fault; an unreadable config exits 1. The lock file sits beside the state file under the install root (default `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-state.lock`), and its `pid` must match a running `ntfy-relay.exe run`. `run` exits 0 on a clean stop and 4 when the lock names a live relay, which it logs as `relay already running with pid <pid>`; a startup failure exits 1 and a bad command exits 2. `ensure` prints `running pid=<pid>` and exits 0 instead of starting a second relay.

The route examples use a proxy profile and Tailscale Serve. For a direct profile, check the interface address and the `listener:` line from `ntfy-deploy status`; see [switching networks](switching-networks-user-manual.md).

## Start

At logon Windows runs the `ntfy-relay-startup` task, which runs `ensure` for the relay and starts no Docker process; no console window opens. On a native root the relay starts its ntfy child and binds the active direct interface within a second, so the phone path returns with the relay. That start is separate from a wake: after the idle stop, an authenticated phone request (subscribe/read or write) wakes the child while health stays local, whereas `ensure` starts the relay, which starts the front and the child with it. The first direct bind on Windows may raise the OS firewall prompt; Allow writes a wide program rule and Cancel writes a block rule that stops the phone, so the project writes neither.
The tightest rule, or no rule at all, is covered in [Firewall and the relay](firewall.md). On a container root no task starts the Docker daemon or the container: Docker Desktop (or the host Docker service) starts the daemon, and the daemon restores an `unless-stopped` container when it starts; `ntfy-deploy apply` recreates the container when it is absent. A container root is proxy-only with no front or edge: the VPN client's forwarder points at the Docker publish (`127.0.0.1:<port>:8080` on Linux; on Windows the publish form has no host IP and the host reaches it at `[::1]:<port>`). To start a container root by hand, in order:

```powershell
docker info --format '{{.ServerVersion}}'     # the daemon answers
docker start ntfy                             # only after an explicit container stop
& "$env:NTFY_RELAY_HOME\ntfy-relay.exe" ensure
```

`docker start ntfy` is for a container that was stopped on purpose. If the container is gone, `& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" apply` recreates it from the record's active `proxy` profile and the container block in `ntfy-deploy.json`. Do not use a bare `docker run` without `apply`'s values: the image bakes no base URL, so push and attachment links are wrong unless `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY` are passed with the platform publish form. Use `apply`, or compose with those values.

`ensure` is idempotent. It prints `running pid=<n>` and exits 0 when the lock names a live, subscribed relay; `starting pid=<n>` when the relay is alive but still waiting for its token; `disabled` when the config sets `enabled: false`, after it stops a live relay. Otherwise it starts the binary detached, prints `started pid=<n>` when the lock appears, and exits 1 with a FAIL line in `logs\relay-ensure.log` when the child dies first or the lock does not appear within 60 s. The logon task runs this subcommand once per logon. Do not start a second relay by hand: the lock rejects it with exit 4, and separate state files would give every phone message two handlers.

The Tailscale service is Automatic and needs no manual start. `Start-Service Tailscale` is the recovery step, and it needs an elevated shell.

## Project topics

The topic is the project folder name. The relay serves every OpenCode project under each folder in `projectRoots`, so one parent folder covers every project below it. The list is local: it sits in `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.json` and the relay writes it, so no path is compiled into the binary. A parent entry looks like this:

```json
"projectRoots": ["C:\\projects"]
```

`ntfy-admin` changes the list while the relay runs; discovery reruns at once, and outbound scope and a running `mcp` process follow it, so no restart is needed:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-admin.exe" topics
& "$env:NTFY_RELAY_HOME\ntfy-admin.exe" add C:\work
& "$env:NTFY_RELAY_HOME\ntfy-admin.exe" remove C:\work
```

A new project under an existing root needs no host edit. Open it once so OpenCode registers the folder; the relay discovers it within 60 seconds, resubscribes, and the phone can subscribe to the folder name. A hand edit of `projectRoots` still works for recovery, but it needs a relay restart.

Every project under the root gets a topic and its turns are published there, whether or not the phone follows it; the phone shows only its subscriptions. A project outside every root is silent in both directions, and the log shows `outbound skipped session ...: project is outside projectRoots`. The live topic set is `ntfy-admin topics` or the `topics now` line in the relay log; the `topics=` field in `status` counts routing state, not the subscription.

## Stop

Stop in reverse order: relay, then container. The Docker daemon is a host service and stays up.

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-admin.exe" stop

docker stop ntfy
```

`ntfy-admin stop` posts to the control endpoint. The daemon finishes the current message, drops the queue with one log line, joins the outbound and SSE tasks with a 5 s grace and a 6 s bound per task, and removes the lock and the endpoint file; the CLI waits up to 15 s for the pid and reports `still running` otherwise. A force stop is immediate and leaves the lock file behind; the next start replaces a readable dead pid once. A message in flight can be lost or repeated: restart within the 60-minute replay window. The Windows binary is windowless, so a foreground run receives no Ctrl+C. If the endpoint does not answer, the fallback on Windows is `Stop-Process -Id <pid> -Force`, which sends no signal; on Linux `kill <pid>` sends SIGTERM and follows the same clean stop path.

`docker stop ntfy` stops only the server; the relay keeps running and retries. Stop the relay first, so it does not retry against a stopped server. Stopping the private network client takes the phone route down as well; the direct edge reports the interface absent and rebinds when it returns. `Stop-Service Tailscale` needs an elevated shell.

## Managed installs

A managed root is supported. `ntfy-deploy install --no-autostart` removes the startup task or unit, writes `%LOCALAPPDATA%\ntfy-relay\ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, stops a live relay and does not start one; `ntfy-relay ensure` then prints `managed` and starts nothing. The manager runs `ntfy-relay.exe run` itself and stops it with `ntfy-admin stop` plus a 15-second grace. Plain `install` deletes the marker and restores the one startup entry, so the commands above stay the current path.

## Restart

On a container root, restart a hung server with `docker restart ntfy`; a config or image change needs `& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" apply`, which recreates the container. A new relay binary or config needs `ntfy-admin stop` followed by `ntfy-relay.exe ensure`, or a re-run of `ntfy-deploy install` from the release folder. A token rotation restarts the relay through `tools\rotate-token.ps1 -RestartRelay`. After a reboot the logon task starts the relay; a native root starts ntfy with it and binds the active direct interface, and a container root returns when the Docker daemon starts its `unless-stopped` container.

## Ubuntu

Native relay:

```bash
systemctl --user status ntfy-relay-startup --no-pager
systemctl --user start ntfy-relay-startup
journalctl --user -u ntfy-relay-startup -f
```

The unit is a oneshot that runs `ensure`; stop the relay with `ntfy-admin stop`, not with the unit.

Container root:

```bash
docker ps -a --filter name=^ntfy$
docker start ntfy
docker stop ntfy
docker logs --tail 50 ntfy
```

`ntfy-deploy install` writes the systemd user unit on Linux: it places the four binaries and the pinned ntfy binary from the release's `native/` folder, writes `ntfy-relay-startup.service`, then enables it. The startup unit runs `ntfy-relay ensure`; a native edge binds the active direct interface without a firewall rule, a container returns through `unless-stopped` when the Docker daemon starts, and `apply` stays a deploy step. The Windows task does not apply. `ntfy-deploy status` and `ntfy-admin status|topics|stop` work on both platforms.

Alpine and any other host without systemd take the same install with the unit step skipped. The report carries `unit: skipped, no systemd (systemctl not found)` and `warning: no autostart, run ntfy-relay ensure after each boot`, the relay still starts, and the last line reads `result: installed, without autostart`. A host whose `systemctl` answers but whose user manager is not running takes the same path and reports `unit: skipped, no systemd user session (systemctl --user show-environment failed)`. The relay on such a host does not come back by itself after a reboot. The token comes from the host that runs the server: `ntfy-auth` drives `docker exec` on a container host, or the pinned native binary with `NTFY_CONFIG_FILE` on a native root.

## Logs

| file | holds |
|---|---|
| `<root>\logs\relay-ensure.log` | one line per start or failed start through `ensure` |
| `logs\relay-stdout.log`, `logs\relay-stderr.log` | the daemon's own output |
| `%LOCALAPPDATA%\ntfy-relay\ntfy-relay.log` | relay heartbeat, subscription, delivery, errors |
| `docker logs --tail 50 ntfy` | server log |

Tail the relay log with `Get-Content "$env:NTFY_RELAY_HOME\ntfy-relay.log" -Tail 20 -Wait`. The relay log rotates at 5 MiB; the ensure, stdout and stderr logs rotate at 1 MiB with one `.1` copy. The stdout and stderr logs are 0600 on Unix.
