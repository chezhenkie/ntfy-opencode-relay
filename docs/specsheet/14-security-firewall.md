# 14-security-firewall.md - host firewall and security boundary

## Header

- Status: standard, decided. The application writes no host firewall state; a user or administrator may add one tight rule, specified here.
- Scope: host firewall rules on Windows and Linux, the OS prompt, the optional tight rule, the LAN exposure, and the hardware and third-party firewall limits.
- Related: `13-network-vpn-switching.md`, `11-auth-bootstrap.md`, `docs/firewall.md`, `docs/network.md`, `docs/https.md`, `docs/switching-networks-user-manual.md`.

## Boundary

The application never writes, requests or depends on a host firewall rule. On a native root it binds one unprivileged listener per current address of the active direct interface and keeps the front on loopback; a proxy profile opens no interface listener. On a container root the relay binds no interface address at all: there is no front and no edge, the Docker publish is the host listener, and neither the Windows prompt for `ntfy-relay.exe` nor the tight rule below (program `ntfy-relay.exe`) applies to it. The VPN client owns the private allowance. A switch never elevates. The OS prompt belongs to the operating system, and the project's standard is no rule.

The project accepts one optional exception: a single tight inbound rule, created and maintained by the administrator, never by the application, the installer, a switch or a repair script. The manual chapter `docs/firewall.md` carries the commands; this spec fixes the rule fields and the boundary.

## Responsibilities

- Project (native root): binds the active direct address and the loopback front; writes no firewall rule, requests none, depends on none and never elevates. It does not test or support a host firewall configuration. On a container root it binds nothing; see Boundary.
- VPN client: owns the interface, address, peer allowance or forwarder. Its allowance is the path; the OS prompt is separate.
- Administrator: answers the OS prompt, creates the optional tight rule, updates its source and adapter, and removes a prompt-created set. The project never applies it.
- OS firewall: raises the prompt when a program listens with no rule; filters by the rules.

## The Windows prompt

Windows raises the prompt when a program listens on an address other than loopback and no inbound rule names that program. The prompt is per program path and profile, not per port or per request.

| answer | writes | consequence |
|---|---|---|
| Allow | two rules named `ntfy-relay.exe`, TCP and UDP, any local port, any remote, the checked profiles | the prompt stops while the rules remain; every source that can reach the bound address on those profiles is admitted |
| Cancel or close | two block rules with the same scope | the block overrides the VPN client's peer allow; the phone path fails while the host's local health still answers |
| no answer | none | the listener serves; the peer allow carries the phone; the dialog remains |

Allow and Cancel both persist across a reboot. The project writes neither. Deleting either set with the documented command restores the no-rule path; the next direct bind after a delete asks again.

## The tight rule

If a rule is used, it carries all of these fields and nothing else:

- inbound, action allow, enabled;
- program the installed relay executable, never a shell or a helper (native roots; a container root has no relay listener for this rule to name);
- protocol TCP only; no UDP;
- local port `<port>`, the profile port; no range and no any;
- remote source the phone's exact private address, a `/32` or `/128`; no subnet unless the address cannot be pinned;
- inbound interface the VPN adapter; no wildcard interface;
- the network profile the adapter is in; no Domain unless the adapter is there;
- no edge traversal, no public address, no port forward.

Windows uses `New-NetFirewallRule` with `-Program`, `-Protocol TCP`, `-LocalPort`, `-RemoteAddress`, `-InterfaceAlias`, `-Profile` and `-EdgeTraversalPolicy Block`. `netsh advfirewall` cannot pin the adapter alias; use it for deletion only. Linux uses the same five fields with `iifname` or `-i`, the source, `tcp dport` and an accept rule in the existing input chain, persisted by the host. A hardware firewall that is not the VPN endpoint sees the encrypted tunnel, not the phone's inner address; it scopes the VPN transport, and the OS rule carries the inner five-tuple. A third-party OS firewall uses the same fields.

The rule is per network. A changed phone address or another VPN adapter needs its own scope. A mismatch leaves the phone under the default deny; it never widens to admit another source. The prompt's any-remote rule is the portable but wide option and is not the standard.

## Exposure

- Direct VPN: the listener is the VPN interface address; only peers that can route to it reach the port, and the tight rule narrows to the phone. The token gates reads and writes, the front caps connections at 256, and health is anonymous.
- Direct LAN: the OS blocks inbound by default on a Public profile. With an allow rule, every LAN peer that can reach the host is admitted to the token-gated port while the LAN profile is active, with or without the VPN. That is the exposure the rule buys; the default record is VPN-only, the LAN profile is opt-in, and a proxy profile is the guaranteed path.
- Proxy: no interface listener; the client's forwarder owns the private path and its own allowance; the relay stays on loopback.
- Loopback: the OS does not filter it; local users on the host can reach the front.
- No public exposure, no wildcard bind by a relay socket, no port forward, no internet-facing direct listener. The Windows container publish form (spec 10) is the one named exception to the wildcard wording; it is a Docker publish, not a relay bind.

## Threat model

- Internet: no route, no port forward, no public bind. The direct address is private.
- VPN peers: the client's allowance admits peers; the tight rule narrows the source to the phone; the token gates the application.
- LAN: blocked by default; an allow rule admits LAN peers to the token-gated port, so visibility and connection exhaustion remain. The LAN profile is a deliberate exposure decision.
- Host: loopback is trusted; the OS account boundary applies.
- Phone or token compromise: the token is the only application credential; rotate it with the documented tool. The firewall does not replace auth and auth does not replace the source scope.

## Switching

A proxy profile opens no interface listener, so the relay never prompts. A direct profile binds the adapter address; the prompt appears on the first bind when no matching rule exists. An allow or block rule persists across switches and is inert while a proxy profile is active. A tight rule pinned to an adapter applies only to that adapter; another VPN needs its own rule. A block rule is never left in place; it cuts the phone path and is removed with the documented command. The switch itself writes no rule and does not elevate.

## Verification

- `ntfy-deploy status` exits 0 with the listener on the direct address; `ntfy-relay status` reports the edge.
- The rule listing shows one allow with the declared program, TCP, port, source, adapter and profile; no block set and no any-remote set from the prompt.
- One phone message produces `accepted topic=...` in the relay log; a missing line with a healthy listener points at the packet filter.
- A failed bind or a missing address is reported, not repaired.

## Anti-patterns

- Any-any allow, UDP, any port, any remote, or a wildcard bind.
- An application, installer, switch or repair script that writes a firewall rule or elevates.
- A public address, port forward, or internet-facing listener for the direct profile.
- A LAN rule without the exposure decision; a block rule left in place.
- Disabling the OS notification globally as a substitute for a scoped rule.
- A subnet-wide rule when the phone's address is known.
