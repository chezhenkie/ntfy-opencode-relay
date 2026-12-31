# Switching networks - user manual

How to move the ntfy server between a proxy network, a direct VPN, and the local network. The tool is `ntfy-deploy`; the standard is [specsheet 13](specsheet/13-network-vpn-switching.md). A switch changes one file and nothing on the host network: no portproxy, no firewall rule, no route, no elevation. Install and first-run steps are in [operations.md](operations.md); the phone side is in [phone-app-user-manual.md](phone-app-user-manual.md).

## 1. What a switch does

A switch writes the active profile in `ntfy-deploy.json`. The relay's edge reads the record within a second:

- A `direct` profile binds the interface's current address on the profile port and forwards to ntfy on loopback. It closes and rebinds when the address changes or disappears.
- A `proxy` profile opens no public listener. The VPN client forwards its public name to the loopback front. The edge stays on loopback.

The relay process and the front are not restarted. ntfy reloads its base URL so attachment links follow the phone-facing address; that is a short child restart, not a switch of the relay.

Scope: sections 1 and 4 to 10 describe a native root, which has an edge, a front and an ntfy child. A container root is proxy-only: it has no front, no edge and no child, the Docker publish is the host listener, and a direct profile is refused by deploy with exit 2. Because `mode` writes `active` before apply validates, a refused direct switch leaves `active` naming the direct profile; select a proxy profile again to recover. On a container root a switch recreates the container through apply when the env values differ.

| | proxy | direct VPN | direct LAN |
|---|---|---|---|
| record kind | `proxy` | `direct` | `direct` |
| record holds | public URL, loopback target | interface name, port | interface name, port |
| host listener | loopback front only | interface address on the profile port | interface address on the profile port |
| phone URL | the proxy URL | `http://<address>:<port>` | `http://<address>:<port>` |
| TLS | the client's terminator | none | none |

The record stores an interface name, never an IP address. A new VPN is a new profile, not a code change.

## 2. Before you start

- On a native root the relay is running and `curl.exe -sS http://[::1]:8810/v1/health` answers `200`, or `503` with `"healthy":false` while ntfy sleeps; both mean the front is up. On a container root the same address answers `200` when the container is up, and there is no front or asleep `503`. On Linux use `http://127.0.0.1:8810`.
- Exactly one private network is active on the host. Two VPNs that share an address range make the phone path unpredictable.
- `ntfy-deploy.json` exists in the relay root. `ntfy-deploy init` creates it once; `mode` and `profile` rewrite it, and the native relay startup auto-switch rewrites only `active`.
- The phone is on the same private network and you can reach its ntfy settings.
- No elevated shell is needed. If an old portproxy row still holds the port, see section 8.

## 3. The profile record

`ntfy-deploy.json` holds the network record plus the container block this helper owns (omitted below; its presence does not select the backend, which `ntfy-relay.json` decides). A root from `init` or migration starts with one profile; the example below shows a record after `tailscale`, `vpn` and `lan` have all been added with `profile add` (section 6). Profile order is the startup preference order for the automatic choice in section 4:

```json
{
  "version": 1,
  "active": "vpn",
  "profiles": [
    {
      "id": "tailscale",
      "kind": "proxy",
      "url": "https://<name>.ts.net",
      "target": "[::1]:8810"
    },
    {
      "id": "vpn",
      "kind": "direct",
      "interface": "<vpn-interface>",
      "port": 8810
    },
    {
      "id": "lan",
      "kind": "direct",
      "interface": "<lan-interface>",
      "port": 8810
    }
  ]
}
```

`active` is the only field a switch changes. The target of a proxy profile is the loopback listener the forwarder reaches: the configured front on a native root (shipped defaults `[::1]:8810` on Windows, `127.0.0.1:8810` on Linux), or the Docker publish at the platform loopback address on a container root. The forwarder configured in the VPN client points there. On a native Windows root a forwarder pointed at `http://127.0.0.1:8810` answers 502 because the shipped front listens on `[::1]:8810`; point the forwarder at `http://[::1]:8810` instead. `profile add --kind proxy` defaults `--target` to the configured front of the install root.

## 4. Switch with the menu

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode
```

The tool lists every profile in the record and its current state. The output below assumes the three-profile example above; a one-profile root lists one entry and prompts `select 1-1`:

```
available profiles:
1) tailscale  https://<name>.ts.net -> [::1]:8810  [forwarder]
2) vpn        <vpn-interface>:8810 active  [<address>]
3) lan        <lan-interface>:8810  [interface absent]

select 1-3 or press Enter to cancel:
```

An empty line cancels and writes nothing. A profile stays listed when its interface is absent; selecting it reports an unhealthy profile instead of inventing a path.

After the pick it prints the record path, the apply report, and the phone URL:

```
config written: <root>\ntfy-deploy.json
profile: lan (direct)
url: http://<address>:8810
platform: windows
backend: native
interface: <lan-interface>
address: <address>
route: applied
health: 200
result: applied
phone server URL: http://<address>:8810
set this URL in the app if it changed; the token stays the same.
```

A proxy profile prints `forwarder: <target>` instead of `interface` and `address`. A container root prints `backend: container`, the container and env lines, and `container state: reused` or `recreated`.

### Automatic choice at relay start

On a native root the relay selects the active profile at startup before the edge and the ntfy child read the record. It walks the stored profiles in record order and uses the first available one: a `direct` profile is available when its interface has a usable current address, and a `proxy` profile is available when its public URL accepts a TCP connection. If the choice differs from `active`, the relay writes only `active` and logs `network: auto active <old> -> <new>`. When no stored profile is available the record is left unchanged and `status` reports the active profile unhealthy. The startup step never adds or removes a profile and writes no host network state; a VPN that is not in the record still needs one `profile add` (section 6). Put the preferred profile earlier in the record. The menu and `mode <name>` still switch a running relay immediately; a live network change does not trigger a switch.

## 5. Switch with a name

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode tailscale
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode nord
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode lan
```

`nord` selects the record's `vpn` profile. Any profile id is accepted; `tailscale`, `nord`, and `lan` are the tested names. An unknown name exits 2 and lists the ids.

Preview a switch without changing anything:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" mode lan --dry-run
```

This prints the document it would write and the health plan, and writes nothing.

## 6. Add a profile

A VPN that gives the host an interface address uses a `direct` profile. A VPN client that forwards a public name to loopback uses a `proxy` profile.

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" profile add --id office --kind direct --interface <interface> --port 8810
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" profile add --id work --kind proxy --url https://<name>
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" profile list
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" profile remove office
```

The active profile cannot be removed; switch first. The last profile cannot be removed. Adding a profile writes the record only and appends it to the end of the list, so a newly added profile is tried after existing ones at startup; switch to it now with `mode <id>`.

## 7. Set the phone

Set the phone up once for both server URLs the host switches between, then change only the app's default server on a switch. The token in the custom `Authorization` header stays the same, and so does the topic.

- Proxy: the HTTPS name, no port.
- Direct VPN: `http://<vpn-address>:8810`.
- Direct LAN: `http://<lan-address>:8810`.

In ntfy, add one `Authorization` custom header for each URL (Settings -> Advanced -> Custom headers), subscribe the same topic twice with the same topic name, once per URL (the second with "Use another server"), and give the copies distinct Display names. Each subscription stores its own server URL and uses the header for that URL. After a switch, the copy on the active profile's URL connects and receives, the other shows a connection error until its profile is active, and Settings -> General -> Default server is set to the active URL for new subscriptions and sharing; existing subscriptions are not re-pointed by that setting. The [phone manual](phone-app-user-manual.md#two-server-urls-and-switching-vpn) has the steps.

On a proxy path the app reconnects over `wss://`; on a direct path it uses `ws://` inside the private network. Send one message from the phone and answer it from the desktop to prove both directions.

### The Windows firewall prompt

This is not an inbound rule from the internet. The edge listens only on the private network's interface address and on loopback; the host has no public address and no port forward, so no internet host can reach the port.

The first time the edge binds a direct interface address, Windows may still show "Windows Defender Firewall has blocked some features of this app". The answer is written as rules for `ntfy-relay.exe`: Allow writes TCP and UDP allow rules for any local port and any remote address on the checked profiles, and Cancel or close writes block rules with the same scope. A block rule overrides the VPN client's peer allowance, so the phone stops reaching the host even though the listener and `ntfy-deploy status` still answer. The project writes neither, and a switch never does.

Windows asks whenever a program listens on an address other than loopback and no rule names that program. The private network owns the allowance: Nord Meshnet writes an inbound allow for its peer addresses that names no program, so the phone reaches the listener with no relay rule. Leaving the prompt unanswered writes nothing and the listener serves; a phone message was accepted with every `ntfy-relay.exe` rule removed.

Delete either set in an elevated shell and send one phone message to confirm the route:

```powershell
netsh advfirewall firewall delete rule name="ntfy-relay.exe"
netsh advfirewall firewall show rule name="ntfy-relay.exe"
```

The second command answers `No rules match the specified criteria.` when the set is gone. The listener does not move. The next direct bind after a delete asks again; the [Firewall and the relay](firewall.md) chapter covers the LAN exposure and the proxy alternative.

## 8. Migrating an old portproxy root

An old record file used `mode` and `baseUrl`; the profile-record build uses the record. With the network connected and the old file present, run:

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" init --mode <tailscale|nord|lan> --base-url <url>
```

`init` detects the old fields, keeps the container block, stores the interface name for a direct path, and prints `config migrated: <path>`. The old `vpn.ip` and `baseUrl` are not stored; the record holds the interface name.

An old root may still have the retired Windows portproxy rows. The edge binds the interface address directly, so delete the old rows once, elevated, before the relay starts:

```powershell
netsh interface portproxy delete v4tov6 listenaddress=<address> listenport=8810
netsh interface portproxy show all
```

This is a one-time migration from the old model, not a switch. The new tool never runs `netsh` and never asks for elevation. If a row still holds the port, the relay logs `edge: bind <address>: ...`; an old row can still answer health, so remove the row and let the edge rebind.

## 9. Check and roll back

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-deploy.exe" status
```

`status` prints the active profile, its URL, the interface and every current address (direct) or the target and forwarder state (proxy), and the application health. Exit 0 means the active profile is healthy; 3 means it is not; 2 is an invalid record; 4 is a platform failure. A direct profile with no current address prints `note: interface <name> has no current address`.

Rolling back is the same command with the other profile. The relay process, the token, and the topic do not change.

## 10. When it fails

| symptom | cause | fix |
|---|---|---|
| `config: cannot read ...ntfy-deploy.json` | no record on this root | run `ntfy-deploy init --mode ... --base-url ...` |
| `note: interface <interface> has no current address` in `ntfy-deploy status` (and `FAIL edge <interface> has no current address` in `ntfy-relay status`) | the VPN is down or the adapter is disconnected | connect it; the edge binds when the address appears, or restart the relay so the startup auto-switch chooses another stored profile |
| `network: auto no stored profile available` in the relay log | no stored profile is available at relay start | connect a VPN whose profile is in the record, or add the profile with `profile add` |
| `edge: bind <address>: ...` in the relay log | an old portproxy row or another process holds the port | remove the old row once, or stop the process |
| `forwarder: <name>:<port> unreachable` | the VPN client's forwarder or TLS terminator is not running | start the forwarder; `ntfy-deploy` does not configure it |
| `status` exits 3, health answers | the listener is up but the app is not healthy | read the relay log and the ntfy child log |
| Windows asks to allow `ntfy-relay.exe` | the OS asks for a per-program rule on the first direct bind, not an internet rule | leave it unanswered, or delete either set; closing it writes a Block rule that cuts the phone path (section 7, [Firewall and the relay](firewall.md)) |
| `health: 503 (asleep)` (native root) | the relay stopped the ntfy child after its idle window; the relay and front stay up | send an authenticated phone request (read, subscribe or write) or a publish; either wakes the child |
| the phone cannot connect, status is ok | phone URL or its network | check the subscription copy and its `Authorization` header use the active profile's URL, that Default server names that URL for new topics, and that the phone is on the same private network (section 7) |
| messages arrive, attachments do not open | the phone base URL does not match the current profile | switch to the profile the phone uses; links follow the base URL |

## 11. Exit codes

`0` ok. `2` invalid config, unknown argument, or an unavailable name. `3` unhealthy: the active profile has no address, no listener, an unreachable forwarder, or an unhealthy application. `4` a platform command failed.
