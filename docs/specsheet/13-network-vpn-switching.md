# 13-network-vpn-switching.md - network and VPN switching standard

## Header

- Status: standard, decided; the profile record replaced the portproxy model in 0.7.5.
- Scope: any application on a host whose network changes between VPNs and the local network; this repository and the related repositories.
- Related: `10-deploy-mode.md` (current deploy record and backend), `docs\network.md`, `docs\switching-networks-user-manual.md`, `docs\https.md`, `14-security-firewall.md`.

## Scope

This standard applies to any application that runs on a host whose network changes between VPNs and the local network. Windows and Linux are equal targets. The design uses the operating system's interface table and an unprivileged socket; it has no platform-specific host route. It defines what the workload, the proxy or edge, and the framework must do, and what they must never do, so a network change stays a data change and never becomes a system operation.

## The one rule

The application never owns the host network. A switch or apply writes no routes, portproxy rows, firewall rules, DNS records or network scripts, and never requires elevation (Administrator or sudo) to switch networks. Install is the one exception for install state only: the installer writes the one startup entry and, on Windows, the root variable (spec 10, Installer); it writes no network state. The VPN client owns reachability. The project owns its profile record and its own sockets, nothing else.

The old pattern is retired on every platform: no portproxy row, no `netsh` or `iptables` call, no host firewall rule, no repair task and no elevated apply. There is no fallback to it.

## Layers

- Application or service: the workload. On a native-shaped root it binds loopback only, and the relay and front do not restart for a network change (the ntfy child restarts only when its base URL changes). On a container root it binds inside the container only; see the container branch below. It does not read VPN state and does not know VPN brands.
- Proxy or edge: the only network-facing component. For a direct profile it binds the active interface address and forwards to the application loopback. For a proxy profile it opens no public listener; the VPN client forwards to the loopback. It reads the interface table and binds an unprivileged socket, nothing else.
- Framework or control: owns the profile record, selects the active profile, reports health and prints the URL. It does not touch the OS network.
- VPN client: owns the interface, the address, the firewall allowance and any forwarder. The project does not configure or repair it.

The application can be replaced without changing the record; the framework can change profiles without changing the application. That separation is the point.

Container-root branch: the workload is a container listening inside the container (ntfy on 8080 in this repository). No relay front or edge process exists on a container root, and no relay socket binds the host. The Docker publish is the host listener: Linux publishes `127.0.0.1:<port>:8080` literally; Windows publishes `<port>:8080` with no host IP and the host reaches it at `[::1]:<port>`. A proxy profile's forwarder or terminator in front of the container targets that published port. A direct profile cannot work there because no edge process exists to bind the interface; deploy refuses it with exit 2 and offers no fallback process to add.

## Profile record

One file, owned by the framework:

```json
{
  "version": 1,
  "active": "tailscale",
  "profiles": [
    {
      "id": "tailscale",
      "kind": "proxy",
      "url": "https://<name>.ts.net",
      "target": "127.0.0.1:8810"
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

- `kind` is `direct` or `proxy`.
- `profiles` is an ordered list; the native relay startup auto-switch uses that order as its preference order.
- `interface` is the operating system's interface name, never an IP address. Windows and Linux use different names for the same client; the record stores the name the OS reports.
- `url` is the public URL for a proxy profile. A direct profile derives `http://<interface-address>:<port>` when it binds.
- The record holds no secrets. A direct profile carries the interface name; a proxy profile carries the public URL and the loopback target. This document shows placeholders. A proxy `target` names the loopback listener the forwarder reaches. On a native root it must equal the configured front listener exactly; the configured front may be either loopback family, and `[::1]:8810` on Windows and `127.0.0.1:8810` on Linux are the shipped defaults. On a container root it must be the platform loopback address (`[::1]` on Windows, `127.0.0.1` on Linux) on the target's own port, naming the Docker publish.

## Exposure kinds

### Direct

The edge resolves every usable address of the interface (IPv4 first, then IPv6) and binds each on `<address>:<port>`. It closes and rebinds when the address changes or disappears; while the address is absent it reports unhealthy and retries. No route, no rule and no elevation. The VPN client's existing allowance covers its own interface. The application stays on loopback.

Edge loop:

```text
address = resolve(profile.interface)
if address is absent: close listener, report unhealthy, retry
if address changed: close listener, bind the new address
if no listener: bind address
```

### Proxy

The VPN client terminates the public connection and forwards to the front's loopback listener: `[::1]:<port>` on Windows, `127.0.0.1:<port>` on Linux. The edge opens no public listener. The framework checks the client's forwarder state; it does not configure it and does not elevate. This is the preferred kind when the client offers a stable name and TLS.

## Switching

A switch writes the active profile in the record; the edge reads it and rebinds. The relay process and the front do not restart. On a native root the ntfy child restarts when the base URL changes. On a container root there is no child and no edge: `mode` writes `active` then applies, and apply recreates the container with the new env values when they differ.

On a native root the relay also selects the active profile at startup, before the child base URL and the edge read the record. It walks the stored profiles in record order and writes `active` to the first available profile when that differs from the current choice. A `direct` profile is available when its interface has a usable current address; a `proxy` profile is available when its public URL accepts a TCP connection. When none is available the record is left unchanged and the profile reports unhealthy. The startup choice logs `network: auto active <old> -> <new>`, never adds or removes a profile, and writes no host network state. It runs once at relay start; a live network change does not trigger a switch, and the running relay keeps its active profile. Profile order is the startup preference order; put the preferred profile first. The manual menu and `mode <name>` still switch a running relay immediately.

A host can move between a VPN and the local network several times a day. That is normal, not an exception. When the user changes the network, the connected interface changes; a switch writes the profile, and the edge binds the active profile's interface when it is direct. If more than one interface is up, the active profile decides for manual switches; at startup the first available profile in record order wins. There is no guessing of paths that are not in the record and no silent fallback beyond the logged startup choice.

A profile whose interface is absent, or whose client forwarder is not configured, is unhealthy. The framework reports it and stops there. No switch writes host state: no elevation, no startup task, no watchdog, no repair script.

## Health and failure

`ntfy-deploy status` reports the active profile: interface present, current address, listener state for a direct profile, forwarder state for a proxy profile, and application health. The mode menu lists every profile in the record. Exit 0 when the active profile is healthy, 2 for an invalid record, 3 when it is not healthy, 4 when a platform command cannot be run. A failure names the cause and does not repair it with admin rights. A running relay does not fall back to another profile; the next native relay start applies the startup selection among stored profiles.

## Tailscale - proxy example

Tailscale, on Windows and Linux, provides `tailscale serve`, which presents the node's MagicDNS name over HTTPS and forwards to a loopback target. The profile is `proxy`; the record holds the `.ts.net` URL and the loopback target (`[::1]:<port>` on Windows, `127.0.0.1:<port>` on Linux). The forwarder configuration lives in the Tailscale client and persists with it. The framework probes the public name by TCP and never runs `tailscale` or elevates. No relay listener exists on the tailnet address and no firewall rule is added.

## Nord Meshnet - direct example

Nord Meshnet gives the host an address on its VPN interface; the name differs by platform, for example `NordLynx` on Windows and `nordlynx` on Linux. The profile is `direct`; the record holds the interface name and port, not the address. The edge binds the interface's current address and forwards to the application loopback. The Nord client's Meshnet peers allowance is the only inbound allowance; the project adds none and writes no portproxy row. On Windows the first bind may raise the OS firewall prompt for a per-program rule. Allow writes TCP and UDP, any port, any remote; Cancel writes a block rule that overrides the client's peer-scoped allowance and stops the phone path. The project writes neither and does not depend on either: leave the prompt unanswered, delete either set with `netsh advfirewall firewall delete rule name="ntfy-relay.exe"`, or use the tight five-tuple rule in the firewall chapter. The host firewall standard is [14-security-firewall.md](14-security-firewall.md). When Meshnet reconnects or the address changes, the edge rebinds. The old repair problem disappears.

## Local network - direct example

The profile is `direct` with the LAN interface; examples include `Wi-Fi` or `Ethernet` on Windows and `wlan0` or `eth0` on Linux. The edge binds the LAN address. The OS firewall may block inbound publishes on that profile; the framework reports the listener and health and adds no rule. With no rule the phone cannot reach a LAN profile on a Public profile. A per-program allow admits every LAN peer that can reach the host to the token-gated port while that profile is active, with or without the VPN; that is the exposure it buys, so the default record is VPN-only and the LAN profile is opt-in. If the environment needs a guaranteed path with a stable URL, use a `proxy` profile that carries the publishes over the local network, such as Tailscale peers connecting directly on the LAN. Do not use a wildcard bind and do not add a firewall rule.

## Other VPNs

A client that provides a forwarder uses `proxy`. A client that gives the host an interface address and already allows its peers uses `direct`. A client that provides neither is unsupported: the profile reports unhealthy; the project does not add a rule, elevate or invent a route.

## Anti-patterns

- Host route or firewall tools: `netsh interface portproxy`, `New-NetFirewallRule`, `iptables`, `nft`, `ufw`, `firewall-cmd`, route or DNS writes.
- Scheduled tasks, systemd units or cron jobs, services, watchdogs, VBS or shell launchers and repair scripts for the network. The installer's one startup entry at install time is install state, not a network switch (see The one rule).
- Elevation (Administrator or sudo) for a switch or a repair.
- VPN brand detection in the application, the core or the proxy.
- Storing IP addresses instead of interface names.
- Writing the VPN address as a stored address into the record. The record stores the interface name; the generated native `server.yml` `base-url` holding the current address is required and is rewritten by the relay, not stored in the record.
- Binding `0.0.0.0` or a wildcard interface from a relay socket. The one exception is the container publish form in Layers: Windows publishes with no host IP because Docker Desktop presents it that way, and loopback reachability there rests on Docker Desktop.
- Silent fallback, dual config or a second path.
- Restarting the relay or front for a network change. The ntfy child restarts on a native root, and the container is recreated on a container root, only when the base URL changes.

## Review checklist

1. Does this change write host network state? If yes, redesign.
2. Does it require elevation at switch time? If yes, redesign.
3. Does it store an address instead of an interface? If yes, redesign.
4. Does the application know a VPN brand? If yes, move the knowledge to the profile record.
5. Does a failure repair itself with admin rights? If yes, remove the repair.
6. Is the active profile the only source of truth? If not, remove the second source.
7. Can a new VPN be added by adding a profile, with no code change? If not, the design is not generic.

## Public repository

This document is public. It carries placeholders, not real addresses, host names, machine interface names, paths or tokens. Examples use `<name>`, `<address>`, `<port>` and `<interface>`.
