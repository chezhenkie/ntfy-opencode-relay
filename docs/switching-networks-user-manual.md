# Switching networks - user manual

How to move the ntfy server between Tailscale, NordVPN Meshnet, and the local network. The tool is `ntfy-deploy`, which sits beside the relay and never touches it. Install and first-run steps are in [operations.md](operations.md); the phone side is in [phone-app-user-manual.md](phone-app-user-manual.md). The target design is [specsheet 13](specsheet/13-network-vpn-switching.md); it removes the elevated portproxy switch described below, so the commands here are the current live shape.

## 1. What a switch does

`ntfy-deploy mode` detects the network paths that exist on this host, rewrites `ntfy-deploy.json` for the one you pick, applies it, and prints the phone URL. The file must already exist; `mode` does not create it. On a container root the apply recreates the container with the new base URL. On a native root the relay owns ntfy and the front, and the apply only reconciles the network rule around them.

| | proxy (Tailscale) | vpn (Nord Meshnet) | lan |
|---|---|---|---|
| server URL | `https://<name>` | `http://<private ip>:8810` | `http://<lan ip>:8810` |
| TLS terminator | required | not used | not used |
| Windows portproxy | loopback | loopback plus the mesh address | loopback plus the LAN address |
| phone network | tailnet | Meshnet | same LAN |

A switch does not rebuild the image, restart the relay, change the token, or edit the relay config. On a container root the container is replaced, which takes a few seconds; the cache volume and all messages survive. On a native root nothing is replaced: the relay keeps its ntfy child and the front on 8810, and only the Windows portproxy and the base URL change. The relay's own server address stays on the backend port in both shapes.

## 2. Before you start

- The relay is running and `curl.exe -sS http://127.0.0.1:8810/v1/health` returns 200; on a native root that is asleep it returns 503 with `"healthy":false`, which still means the front is up.
- Exactly one private network is active on the host: Tailscale or Nord Meshnet. Both use `100.64/10`, and two routes over that range make the phone path unpredictable.
- On Windows, open an elevated PowerShell. The portproxy step uses `netsh` and fails with exit 4 without administrator rights.
- The phone is on the same private network and you can reach its ntfy settings.
- `ntfy-deploy.json` exists in the relay root; `mode` rewrites it and does not create it.

The commands below run from the repository root, or from the install directory with `ntfy-deploy` on `PATH`.

## 3. The three paths

**Tailscale.** Tailscale is connected and the TLS terminator still serves 443 to loopback. The tool reads the node's MagicDNS name and IPv4 from `tailscale status --json`. The phone uses the HTTPS name, so the certificate must cover it.

**Nord Meshnet.** NordVPN is connected with Meshnet enabled, and the host has a `100.64.x.x` mesh address on the Nord interface. The `10.5.x` address is the tunnel endpoint and is not reachable from the phone; the tool prefers the mesh address and prints a note when it finds only the tunnel one. The phone must be on Nord Meshnet too, from the same account.

**Local network.** The host and the phone share a LAN and the host address is private. There is no TLS on this path; the phone uses plain HTTP inside the network. On Windows the tool adds `192.168.x.x:8810 -> ::1:8810` beside the loopback listener, so the phone reaches the front or the container through the host address. A host name or IPv6 `baseUrl` host adds no row; use the LAN IPv4 address.

## 4. Switch with the menu

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode
```

The tool lists what it found and waits for a number:

```
available network paths:
1) Tailscale proxy  https://ntfy.example.ts.net
2) NordVPN   vpn    http://100.64.0.10:8810
3) Local network lan    http://192.168.1.20:8810
     note: the phone must be on the same network

select 1-3 or press Enter to cancel:
```

An empty line cancels and writes nothing. A path is listed only when its address exists, so a stopped VPN is simply absent.

After the pick it prints the written config path, the apply report, and the phone URL. A native root looks like this:

```
config written: %LOCALAPPDATA%\ntfy-relay\ntfy-deploy.json
mode: proxy
base url: https://ntfy.example.ts.net
platform: windows
backend: native
front: [::1]:8810
route: applied
health: 200
portproxy: 127.0.0.1:8810 -> ::1:8810
result: applied
phone server URL: https://ntfy.example.ts.net
set this URL in the app if it changed; the token stays the same.
```

`health: 503 (asleep)` means the relay is holding ntfy down until the next publish; the route is still healthy and the phone wakes it. A container root prints `backend: container`, the `container:` and `publish:` lines, the `env:` pair, and `container state: reused` or `recreated` instead of `route: applied`. The sample is abridged: a real run also prints one `changed:` line per rule it writes.

## 5. Switch with a name

Named targets skip the menu and are safe in a script:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode tailscale
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode nord
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode lan
```

An unavailable name exits 2 and names what was detected:

```
FAIL nord is not available; detected: tailscale, lan
```

Preview a switch without changing anything:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode nord --dry-run
```

This prints the exact JSON document it would write and the apply plan, and writes nothing.

## 6. Set the phone

After the switch, open ntfy on the phone, open the subscription, and set the server URL the command printed. The token in the custom `Authorization` header stays the same, and so does the topic.

- Tailscale: `https://<name>`, no port.
- Nord Meshnet: `http://100.64.x.x:8810`.
- LAN: `http://192.168.x.x:8810`.

On the Tailscale path the app reconnects over `wss://`; on the other two it uses `ws://` inside the private network. Send one message from the phone and answer it from the desktop to prove both directions.

## 7. Check and roll back

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" status
```

`status` prints mode, base URL, backend, health, and the active portproxy or listener. On a native root it prints the front and counts both an awake 200 and an asleep 503 with `"healthy":false` as a healthy route. On Windows the required rows are the loopback listener plus the mesh address in vpn mode or the LAN address in lan mode. On a Windows native root it also probes the sockets listening on the deploy port: a row with no listener prints `portproxy: <row> rule only, no listener`, an expected address the host does not have prints `portproxy: <row> address absent`, and a row missing from the table prints `portproxy: <row> rule missing`. Exit 0 means the active shape is up and the rules the mode requires exist and have their listeners: on Windows the portproxy entries, on Linux the publish binding for a container or the front. Exit 3 means one of those is missing.

Rolling back is the same command with the other path, for example `mode tailscale` after a Nord session. Going back to proxy removes the mesh or LAN portproxy entry, because the apply of the new config also deletes the addresses the previous config owned. The relay pid and the token do not change.

## 8. When it fails

| symptom | cause | fix |
|---|---|---|
| `no network path detected` | no VPN connected, no LAN address | connect the VPN, or check `ipconfig`; every path needs an address |
| target exited 2 as unavailable | that VPN is down | connect it, then rerun with no target to see what is listed |
| `FAIL ... netsh ...` exit 4 | shell is not elevated | rerun from PowerShell started as administrator |
| `Cannot connect to Podman` exit 4 | a container root and the Podman machine is down | run `podman machine start`, then rerun the switch |
| the phone cannot connect, health is 200 | phone URL or route | check the URL and that the base URL is the host's address on that network; the VPN client's existing allowance is the only inbound rule, and none is added |
| `status` prints `health: 503 (asleep)` | the relay stopped ntfy after its idle window | send one phone message or publish; an authenticated write wakes it |
| both `tailscale` and `nord` are listed | both VPNs are up | disconnect one; the note on the Nord entry says the same |
| messages arrive, attachments do not open | `baseUrl` does not match the phone's network | switch to the path the phone is on; links follow `baseUrl` |
| `status` exits 3 in vpn mode | the mesh portproxy entry is absent, or a VPN reconnect left the row without its listener | run `apply` in an elevated shell; it adds the entry or deletes and adds the stale row |
| `status` exits 3 in lan mode | the LAN portproxy row is absent while the base URL names this host's LAN IPv4 address | run `apply` in an elevated shell; it adds the row |
| the phone cannot connect in lan mode | the base URL is a host name or another machine's address, so the tool adds no LAN row | set the base URL to this host's LAN IPv4 address with `mode lan` |
| `portproxy: ... rule only, no listener` | a VPN reconnect or an `iphlpsvc` restart left the row behind | run `apply` in an elevated shell; `status` returns to 0 |

If a switch writes a config and then fails at the health wait, the server is down but the config names the new path. Fix the cause, then run `apply` again; there is no separate undo step. A container switch never starts the Podman machine, so a machine that is down fails at the first podman command with exit 4. A native switch runs no podman command; it fails only on the portproxy or the front.

## 9. Exit codes

`0` ok. `2` invalid config, unknown argument, or unavailable path. `3` unhealthy: the container is down or the front does not answer. `4` a platform command failed, most often `netsh` without elevation.
