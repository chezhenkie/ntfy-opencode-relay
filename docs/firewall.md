# Firewall and the relay

On a native root the relay opens one inbound path: the edge binds the active direct profile's interface address on the profile port and forwards to the loopback front; a proxy profile opens no interface listener. On a container root the relay opens none: there is no front or edge, the Docker publish is the host listener, and the prompt and tight rule below (program `ntfy-relay.exe`) do not apply to it. The default deployment is VPN-only: the active VPN profile is the only inbound path, and the local network is dropped for hardening; a LAN direct profile is off by default. Any private VPN that gives the host an address or a forwarder works; a mesh is not required.
The project writes no firewall rule and a switch never elevates. This chapter covers the Windows prompt, the tightest rule a user can add on Windows or Linux, and what each choice exposes. The design record is [specsheet 13](specsheet/13-network-vpn-switching.md); auth is [specsheet 11](specsheet/11-auth-bootstrap.md); the host firewall standard is [specsheet 14](specsheet/14-security-firewall.md).

## The host side and the rule

Host side means the firewall on the machine that runs the relay, not the relay config and not this repository. The relay listens on the active VPN address; the VPN client's own allowance carries the phone; Windows still raises its prompt because the program is new and no program rule names it. The project writes no rule, requests none and depends on none; the rule belongs to the administrator.

The rule has two jobs. Program, protocol, port, interface and profile decide whether the program may listen and whether the prompt is suppressed. The source address decides which client requests the rule admits. The source is the phone's exact VPN address, so another peer is not admitted by this rule.

The prompt's Allow writes a wide program allow for any source, TCP and UDP; Cancel writes block rules that override the VPN client's allowance and cut the phone. The tight rule is the administrator's narrow alternative: one program, one protocol, one port, one source, one adapter. The VPN client's allowance may still carry the phone when the tight rule's source is stale; update the rule for the intended scope, and if the tight rule is the only allow, a changed source fails closed.

| part | owner | does |
|---|---|---|
| relay | project | binds the active profile address and loopback; writes no firewall rule |
| VPN client | VPN client and user | owns the interface, address, peer allowance or forwarder |
| prompt answer and tight rule | administrator | creates, updates and removes it; the project never applies it |
| OS firewall | OS | raises the prompt, filters by the rules |

## The Windows prompt

The prompt is the operating system, not the relay. Windows raises it when a program starts listening on an address other than loopback and no inbound rule names that program. A direct profile makes the relay edge bind the active interface address, so the first bind can ask; the loopback front never does.

The project adds no inbound rule in any path. The VPN client owns the private allowance: on a mesh the client's rule names the peer addresses and carries the phone. The prompt appears anyway, because it names the program, not the requests.

Windows writes the answer as rules named after the executable, `ntfy-relay.exe`, for TCP and UDP, any local port, any remote address, on the profiles checked in the dialog.

| answer | rules | effect |
|---|---|---|
| Allow | two enabled allow rules | the prompt stops while the rules stay; the program rule admits every source that can reach the bound address on the checked profiles |
| Cancel or close | two enabled block rules | the prompt stops, and the block overrides the VPN client's peer allow; the phone path stops while the host's own health still answers |
| leave it unanswered | none | the listener serves; the peer allow carries the phone; the dialog stays on screen |

Allow and Cancel both persist across a reboot. Neither set is written by `ntfy-deploy` or by the relay.

## The tightest rule

The rule fields are the same on every firewall: inbound allow, program `ntfy-relay.exe`, TCP only, local port `<port>` (8810 in the shipped profiles), source the phone's exact private address, inbound interface the VPN adapter, the profile that adapter is in, no edge traversal, enabled. Everything else stays under the default deny. Do not use the prompt's Allow: it writes TCP and UDP, any port, any remote, on the checked profiles.

A tight rule is tied to the network it describes. If the phone's address changes, or another VPN with another adapter or peer range is used, the rule needs that address or a second rule; if it does not match, the default deny blocks the phone, which is the safe failure. The only portable rule is the prompt's any-remote rule, and that is the wide one.

### Windows

Run this one line in an elevated PowerShell, replacing `<phone-vpn-ip>` with the phone's private address. Keep it on one line; `^` is cmd syntax and PowerShell rejects it.

```powershell
New-NetFirewallRule -DisplayName "ntfy-relay-mesh" -Direction Inbound -Action Allow -Program "<root>\ntfy-relay.exe" -Protocol TCP -LocalPort 8810 -RemoteAddress <phone-vpn-ip> -InterfaceAlias "<vpn-interface>" -Profile Public -EdgeTraversalPolicy Block -Enabled True
```

If the address is not known, read it from the live connection and use the result; do not guess it:

```powershell
Get-NetTCPConnection -LocalPort 8810 -State Established | Where-Object RemoteAddress -like "100.*" | Select-Object -ExpandProperty RemoteAddress -Unique
```

The `100.*` filter matches a CGNAT-range mesh peer. On a VPN with another private range, drop the filter and take the established remote address on the profile port.

`-Profile Public` is an example; check the adapter with `Get-NetConnectionProfile -InterfaceAlias "<vpn-interface>"` and use the profile it reports. A wrong profile means the rule does not match and the prompt can return. `-InterfaceAlias` pins the adapter, so a different VPN needs its own rule. On Windows the shipped root is `%LOCALAPPDATA%\ntfy-relay`; the docs use `<root>` for the generic path.

Verify the five fields, then send one phone message:

```powershell
Get-NetFirewallRule -DisplayName "ntfy-relay-mesh" | Get-NetFirewallPortFilter
Get-NetFirewallRule -DisplayName "ntfy-relay-mesh" | Get-NetFirewallAddressFilter
Get-NetFirewallRule -DisplayName "ntfy-relay-mesh" | Get-NetFirewallInterfaceFilter
```

The rule is expected to suppress the OS prompt for the same exe path and adapter on the next bind. If the prompt still appears, leave it unanswered. Do not Allow it, which writes the wide TCP and UDP rules, and do not Cancel or close it, which writes the block rules; if it was already answered that way, delete the block set (The no-rule path below) and report the case. The rule persists across reboots; remove it with `Remove-NetFirewallRule -DisplayName "ntfy-relay-mesh"` in an elevated shell.

### Linux

Run as root or with sudo, and substitute the VPN interface name and the phone's inner address. The examples insert one rule and leave the existing default policy alone.

nftables, on a host with an `inet filter` input chain:

```bash
nft insert rule inet filter input iifname "<vpn-interface>" ip saddr <phone-vpn-ip> tcp dport 8810 accept
```

iptables:

```bash
iptables -I INPUT -i <vpn-interface> -s <phone-vpn-ip> -p tcp --dport 8810 -j ACCEPT
```

ufw:

```bash
ufw allow in on <vpn-interface> from <phone-vpn-ip> to any port 8810 proto tcp
```

firewalld, in the zone that owns the VPN interface:

```bash
firewall-cmd --permanent --zone=<zone> --add-rich-rule='rule family="ipv4" source address="<phone-vpn-ip>" port port="8810" protocol="tcp" accept'
firewall-cmd --reload
```

nftables and iptables rules are lost on reboot unless the host saves them with its own mechanism; ufw and firewalld persist. Remove the rule with the matching delete command (`nft delete rule`, `iptables -D`, `ufw delete`, `firewall-cmd --remove-rich-rule`) and keep the default policy.

### Hardware and third-party firewalls

A hardware firewall that is not the VPN endpoint sees the encrypted tunnel, not the phone's inner address, so it cannot scope the phone; it can restrict the VPN client's endpoint and transport, and the OS firewall enforces the inner five-tuple. A hardware firewall that terminates the VPN can allow the phone's tunnel address to the host's tunnel address on TCP `<port>` and deny the rest.

A third-party OS firewall replaces or supplements Windows Firewall. Give it the same five fields: program, TCP, port, source, adapter. Do not add an any-any allow and do not disable its prompt globally.

## The no-rule path

With no rule the listener serves, `ntfy-deploy status` reports the profile and `ntfy-relay status` reports the edge, and the phone works through the client's allowance. The prompt is cosmetic at that point; leaving it open writes nothing and the relay keeps serving.

Delete either set in an elevated shell:

```powershell
netsh advfirewall firewall delete rule name="ntfy-relay.exe"
netsh advfirewall firewall show rule name="ntfy-relay.exe"
```

The show command answers `No rules match the specified criteria.` after the delete. The listener does not move and the relay does not restart. The next direct bind after a delete asks again.

## The LAN profile

A direct LAN profile binds `<lan-address>:<port>`. On Windows the LAN interface is normally in the Public profile, where inbound is blocked by default; without a rule the listener and local health report but the phone cannot connect. With an allow rule that changes: while the LAN profile is active, any peer on the LAN, with or without the VPN connected, can reach the token-gated port. The token blocks reads and writes, and the front caps connections at 256, but the service is visible and can be flooded. That is the exposure the rule buys. A LAN profile is an option, not the default setup; a proxy profile is the way to a LAN path without a host rule.

## Tailscale and Nord

A proxy profile opens no interface listener: the relay stays on `[::1]:<port>` on Windows or `127.0.0.1:<port>` on Linux, and the client's forwarder owns the private name. No relay bind means no relay prompt.

A direct profile binds the interface address. Switching from a proxy profile to a Nord direct profile asks on the first bind when no `ntfy-relay.exe` rule exists; a rule that matches the program, adapter and port suppresses the prompt. Switching back to a proxy profile stops the interface listener; the rules stay in the firewall but have nothing to filter. Switching to Nord again asks only if no matching rule was left.

Tailscale's own inbound allowances belong to the Tailscale client; do not add or delete them for the relay. On a direct LAN profile the same program rule covers the LAN bind, which is why the LAN exposure above applies whenever that profile is active.

## Check

```powershell
Get-NetTCPConnection -LocalPort 8810 -State Listen | Select-Object LocalAddress,LocalPort,OwningProcess
netsh advfirewall firewall show rule name="ntfy-relay.exe"
Get-NetFirewallRule -DisplayName "ntfy-relay-mesh"
```

A direct profile shows the interface address and the loopback listener. The rule listing shows `Allow` or `Block` and the profiles; `No rules match` is the no-rule state. Send one phone message after a change: the relay log line `accepted topic=...` proves the peer path, and a missing line with a healthy listener points at the packet filter.
