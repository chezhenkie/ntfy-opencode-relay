# 4. Private network

The network switching standard is [specsheet 13](specsheet/13-network-vpn-switching.md). The application stays on loopback; the relay's edge binds the active direct profile's interface address, or a proxy profile uses the VPN client's forwarder. The project owns its profile record and its sockets, not the host network.

## 4.1 Requirements

The phone and the host join the same private network: a VPN or the local network. The host has an address the phone reaches, and a DNS name when TLS is used.

Check the host address and the route on the host:

```powershell
ipconfig
ping <host-private-ip>
```

```bash
ip addr
ping <host-private-ip>
```

No public address, port forward, or third-party relay is needed. Nothing in this chapter exposes the server outside the private network. The default profile is VPN-only; the local network is not a path unless a LAN profile is added and active.

## 4.2 What loopback means

A loopback address belongs to the machine itself. A packet sent to it is delivered inside the host and never reaches a cable, Wi-Fi or the VPN. IPv4 uses `127.0.0.1`; the whole `127.0.0.0/8` range is reserved for it. IPv6 uses `::1`. `localhost` is a name that resolves to one or both.

A listener binds an address or a wildcard. `127.0.0.1:8811` accepts connections only from processes on that host; `0.0.0.0:8811` or an interface address accepts connections from other machines. The relay keeps its internal pieces on loopback (native backend): ntfy on `127.0.0.1:8811`, the front on `[::1]:8810` on Windows or `127.0.0.1:8810` on Linux, and the `ntfy-admin` control endpoint on an OS-assigned loopback port. The phone reaches the edge on the profile address, or the VPN client's forwarder, and that last step goes to the loopback front. None of the loopback listeners is reachable from the phone or the local network.

The two address families are separate. A listener on `[::1]:8810` is not reachable at `127.0.0.1:8810`, and `localhost` may resolve to either. A client that picks the wrong family gets connection refused. This is why the addresses above name the platform.

Loopback is not encryption and not a user boundary. A local process can connect. The control endpoint adds its per-process token, and the ntfy API still requires the client token. A listener also stays inside a container or a VM: `127.0.0.1` there is that container or VM, not the host, so a forwarder target must name the address that actually listens.

A loopback listener raises no Windows firewall prompt and needs no inbound rule. Only the direct edge, which binds an interface address, can raise the prompt described in 4.3.

## 4.3 Native root: the direct edge

A native root runs ntfy on `127.0.0.1:8811` and the relay front on a loopback listener, normally `[::1]:8810` on Windows or `127.0.0.1:8810` on Linux. The front is the edge:

- A `direct` profile names an OS interface and a port. The edge resolves the interface's current address and binds `<address>:<port>`, forwarding to ntfy on loopback.
- The loopback front stays bound in every profile for local health, MCP, and a proxy forwarder.
- When the address changes or disappears, the edge closes and rebinds. While it is absent the profile is unhealthy and the edge retries.

There is no host route, portproxy row, firewall rule, scheduled task, or elevation. The VPN client's own allowance covers its interface; the project adds none.

The first bind of a non-loopback address on Windows raises the OS firewall prompt. Allow writes two program allow rules; Cancel or close writes two block rules that override the client's peer allow and stop the phone path. The project writes neither. Leave the prompt unanswered, or delete either set in an elevated shell with `netsh advfirewall firewall delete rule name="ntfy-relay.exe"`; the listener and `status` do not change. The [Firewall and the relay](firewall.md) chapter has the full behaviour, the LAN exposure and the proxy alternative.

Check the listener on the host:

```powershell
Get-NetTCPConnection -LocalPort 8810 -State Listen | Select-Object LocalAddress,LocalPort,OwningProcess
```

A direct profile shows the interface address and the loopback address.

The phone URL is `http://<address>:8810` on a direct path. The record stores the interface name, not the address, so a reconnect is a rebind and not a config edit.

## 4.4 Proxy and TLS

A `proxy` profile names a public URL and the loopback target the VPN client forwards to. The edge opens no public listener. The client terminates TLS or forwards plain HTTP to the loopback front on a native root, or to the Docker publish on a container root, depending on the client. A container root forces `behind-proxy: true` at creation, which is correct only when that forwarder sets `X-Forwarded-For`.

Windows example with a client that terminates TLS on 443 and forwards to IPv6 loopback:

```
phone -> https://<name> (443)
      -> VPN client forwarder
      -> [::1]:8810 (relay front) -> 127.0.0.1:8811 (ntfy)
```

On Linux the forwarder targets `127.0.0.1:8810`. The forwarder configuration lives in the VPN client and persists with it; `ntfy-deploy status` checks that its target accepts a connection and that the public name accepts a TCP connection. `ntfy-deploy` does not configure the forwarder and does not elevate.

A local TLS terminator can target the loopback front directly:

```
terminator :443 -> http://[::1]:8810        # Windows
terminator :443 -> http://127.0.0.1:8810    # Linux
```

The certificate must cover the DNS name, not the numeric address. The name is published in Certificate Transparency; the messages stay private. No public exposure feature is enabled.

## 4.5 Linux: direct private reachability

The edge binds the active direct profile's interface address on the profile port. The loopback front stays bound. No host firewall rule is added:

```bash
ip -4 -o addr show
ss -ltnp | grep 8810
```

If a host firewall blocks the profile interface, `ntfy-deploy status` reports the listener and health and adds no rule. Connect the network the profile names; the client's allowance is the inbound path.

Test from another node on the private network:

```bash
curl http://<host-private-address>:8810/v1/health
```

## 4.6 base-url matrix

`base-url` controls web app links, attachment URLs, and iOS push topics. The rows below are native-root rows. The relay derives it from the active profile: a proxy profile uses its `url`; a direct profile uses `http://<address>:<port>`. On a native root the relay stops and restarts the ntfy child with the new server config when the value changes. On a container root there is no direct row: the profile is proxy-only, deploy supplies the URL as `NTFY_BASE_URL` when it recreates the container, and no image rebuild happens. The relay process and the front do not restart in either backend.

| Deployment | profile kind | base URL |
|---|---|---|
| Windows, localhost only | proxy with a loopback URL | `http://[::1]:8810` |
| Windows, HTTP over a VPN | direct | `http://<vpn-address>:8810` |
| Windows, TLS terminator | proxy | `https://<name>` |
| Ubuntu native, private address | direct | `http://<lan-address>:8810` |
| Ubuntu, TLS terminator | proxy | `https://<name>` |

Plain HTTP requires a loopback or interface address in the active profile. A proxy URL must be a bare HTTP or HTTPS host. The record never stores the address.

Change it by switching profiles with `ntfy-deploy mode`, or by adding a profile with `ntfy-deploy profile add` and selecting it with `ntfy-deploy mode <id>`. No image rebuild and no relay restart; on a native root the ntfy child restarts with the new base URL, and on a container root apply recreates the container with the new env values.
