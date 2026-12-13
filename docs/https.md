# 5. TLS front listener and firewall rules

The walkthrough applies a TLS terminator on the host that proxies to the relay front on loopback. Any terminator that presents a certificate the phone trusts applies; the ntfy settings below stay the same. On a native root the terminator reaches the relay front; on a container root it reaches the published loopback binding through IPv6 loopback on Windows or plain loopback on Linux.

## 5.1 What the switch changes

Before, on a direct profile:

```
client -> http://<address>:8810
       -> relay edge (interface address) -> 127.0.0.1:8811
```

After, on a proxy profile:

```
client -> https://<name> (443)
       -> VPN client forwarder or TLS terminator
       -> http://127.0.0.1:8810 (relay front) -> 127.0.0.1:8811
```

Consequences:

- The URL loses the port: `https://<name>`.
- WebSockets become `wss://` automatically.
- `base-url` becomes the HTTPS name. A container root sets `behind-proxy: true`; a native root keeps `behind-proxy: false`, because the front forwards bytes and adds no client header.
- The direct listener on the interface address is closed when the active profile becomes `proxy`; the loopback front stays.
- HTTP remains only on loopback between the forwarder, the front, and ntfy.

## 5.2 Prerequisites

- A DNS name that the phone resolves on the private network.
- A certificate for that name, trusted by the phone.
- A forwarder or terminator that presents the name and reaches the loopback front. Tailscale Serve is one tested option; any client forwarder works.
- No public exposure feature. The server stays inside the private network.

A certificate for a private address is normally unavailable, so HTTPS requires the DNS name. The hostname is published in the Certificate Transparency ledger and cannot be removed; the messages stay private.

Check the certificate before changing anything:

```powershell
curl.exe -sS -o NUL -w "%{http_code}`n" https://<name>/
```

`200` means the terminator and the certificate are working. A TLS error means the name, certificate, or trust store does not match.

## 5.3 Enable and verify

Tailscale Serve. The target is the relay front on the platform's loopback form:

```
# Windows
tailscale serve --bg --https=443 http://[::1]:8810

# Linux
tailscale serve --bg --https=443 http://127.0.0.1:8810

tailscale serve status
```

A local terminator uses the same target:

```
terminator :443 -> http://[::1]:8810
```

Then check:

```powershell
curl.exe -sS https://<name>/v1/health
```

No portproxy row is involved. A native root has no container forwarding; the relay front owns the loopback listener.

## 5.4 Profile changes

Switch to the proxy profile:

```powershell
ntfy-deploy mode tailscale
ntfy-deploy status
```

The record's network part becomes:

```json
{
  "version": 1,
  "active": "tailscale",
  "profiles": [
    {
      "id": "tailscale",
      "kind": "proxy",
      "url": "https://<name>",
      "target": "[::1]:8810"
    }
  ]
}
```

The target is the actual loopback front: `[::1]:8810` on a Windows native root, `127.0.0.1:8810` on Linux, and `[::1]:8810` on a Windows container root. The record must match the listener; on a native root `init` reads it from `ntfy-relay.json`, and a container root uses the platform loopback default.

The auth keys from [operations 7.2](operations.md#72-auth-and-tokens) stay unchanged. The terminator ends TLS, so the proxy `url` is the HTTPS name. On a container root `behind-proxy` makes ntfy read the `X-Forwarded-For` header the terminator sets; without it, rate limiting and logs see the forwarder's address. A native root keeps `behind-proxy: false`: the terminator reaches the front, and the front forwards bytes without adding a header, so logs see the front's loopback address. The loopback visitor exemption keeps rate limiting out of the native path; the front enforces its own connection cap.

`ntfy.server` may carry a reverse-proxy path prefix, for example `https://host/notify/`. Turn text is published as a JSON POST to the base URL with the topic in the body, so the proxy must route the bare prefix; acks and files use `/<topic>` under the same prefix, which must be preserved.

A container root is recreated with `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY`. A native root rewrites `native/data/server.yml` with the base URL, keeps `behind-proxy: false`, and restarts only the ntfy child; the relay keeps running.

## 5.5 Remove an old VPN-facing portproxy

A root migrated from 0.7.4 can still carry the retired rows. Delete them once, elevated, before the new relay binds the interface address:

```powershell
netsh interface portproxy delete v4tov6 listenaddress=<old-address> listenport=8810
netsh interface portproxy show all
```

Expected after the migration: no portproxy row remains. This is a one-time migration command, not part of a switch. The new tool never runs `netsh`.

## 5.6 Firewall rules after the switch

No inbound rule is added, and none is needed:

- The terminator or forwarder accepts connections on the private interface and already has the client's inbound allowance.
- The relay edge opens no public listener for a proxy profile.
- Nothing listens on the LAN or WAN address unless the active profile is a direct LAN profile.
- Access control is the private network itself, with the phone token as the only application credential.
- The front enforces its own connection cap and token check for a wake.
- On Windows the first direct bind raises the OS firewall prompt for a per-program rule. Allow writes TCP and UDP, any port, any remote; Cancel or close writes two block rules that cut the phone path. The project writes neither; delete either set with `netsh advfirewall firewall delete rule name="ntfy-relay.exe"`, elevated, or use the tight five-tuple rule in [Firewall and the relay](firewall.md).

Verify:

```powershell
Get-NetTCPConnection -LocalPort 8810 -State Listen | Select-Object LocalAddress,LocalPort,OwningProcess
Get-NetTCPConnection -LocalPort 443 -State Listen
Get-NetConnectionProfile | Select-Object Name,InterfaceAlias,NetworkCategory
```

Expected: a loopback listener on 8810, a 443 listener on the private address only, and the private interface in the Private profile. If the interface flips to Public, the client's allowance can stop matching; set it back to Private.

## 5.7 Verification checklist

```powershell
curl.exe -sS https://<name>/v1/health
curl.exe -sS -o NUL -w "web ui http=%{http_code}`n" https://<name>/
curl.exe -sS -o NUL -w "https publish http=%{http_code}`n" -H "Authorization: Bearer <token>" -d "https publish test" https://<name>/ntfy-proj
```

Expected:

```text
{"healthy":true,"role":"active"}
web ui http=200
https publish http=200
```

Phone: change the server URL to `https://<name>`, no port. The app reconnects with `wss://`. Publish again with the app backgrounded.

## 5.8 Rollback

Switch back to the direct profile:

```powershell
ntfy-deploy mode nord
```

Or switch to the local network:

```powershell
ntfy-deploy mode lan
```

The record's `active` changes; the edge closes the loopback-only path and binds the direct interface address. The relay pid and the token do not change. There is no portproxy to restore and no elevated step.

## 5.9 Expected end state

- The forwarder answers `https://<name>` and forwards to the loopback front.
- No portproxy row exists.
- `ntfy-deploy.json` has an active `proxy` profile with the HTTPS name and the loopback target; `ntfy-deploy status` exits 0.
- The phone uses the HTTPS name, because the certificate covers the name and not the private address.
- A `wss://` subscribe and publish cycle works with the app backgrounded.
- Browser notifications are available over HTTPS. Do not enable them in Chrome on Android: Chrome push uses FCM.
- On reboot the private network client starts automatically; on Windows the relay's logon task starts the relay and its ntfy child, and on Linux the `ntfy-relay-startup.service` user unit starts them.
