# 5. TLS front end and firewall surface

The walkthrough applies a TLS terminator on the host that proxies to `127.0.0.1:8810`. Any terminator that presents a certificate the phone trusts applies; the ntfy settings below stay the same. The same steps apply to a native root, where the terminator reaches the relay front instead of the container.

## 5.1 What the switch changes (applied)

Before:

```
client -> http://ntfy.example.ts.net:8810
       -> portproxy 100.64.0.10:8810 -> [::1]:8810
       -> container :8080
```

After:

```
client -> https://ntfy.example.ts.net (443)
       -> TLS terminator
       -> http://127.0.0.1:8810 -> container :8080
```

Consequences:

- The URL loses the port: `https://ntfy.example.ts.net`.
- WebSockets become `wss://` automatically.
- `base-url` becomes the HTTPS name. A container root also sets `behind-proxy: true`; a native root keeps `behind-proxy: false`, because the front forwards bytes and adds no client header.
- The VPN-facing portproxy is removed on apply; the loopback listener remains. `mode` keeps the detected VPN address in `vpn.ip` so apply knows which row it owns.
- HTTP remains only on loopback between the terminator, the host, and the container.

## 5.2 Prerequisites

- A DNS name that the phone resolves on the private network.
- A certificate for that name, trusted by the phone.
- A TLS terminator that listens on 443 and proxies to `http://127.0.0.1:8810`.
- No public exposure feature. The server stays inside the private network.

A certificate for a private address is normally unavailable, so HTTPS requires the DNS name. The hostname is published in the Certificate Transparency ledger and cannot be removed; the message traffic stays private.

Check the certificate before changing anything:

```powershell
curl.exe -sS -o NUL -w "%{http_code}`n" https://ntfy.example.ts.net/
```

`200` means the terminator and the certificate are working. A TLS error means the name, certificate, or trust store does not match.

## 5.3 Enable and verify

Windows:

```
terminator :443 -> http://127.0.0.1:8810
curl.exe -sS https://ntfy.example.ts.net/v1/health
```

If the terminator rejects an IPv6 literal target, keep the loopback listener. The minimal Windows portproxy is a loopback-only rule, `127.0.0.1:8810 -> [::1]:8810`. It adds no firewall rule and listens only on loopback. Elevated:

```powershell
netsh interface portproxy add v4tov6 listenaddress=127.0.0.1 listenport=8810 connectaddress=::1 connectport=8810
netsh interface portproxy show all
```

Then point the terminator at `http://127.0.0.1:8810` and verify:

```powershell
curl.exe -sS https://ntfy.example.ts.net/v1/health
```

A native root has no `wslrelay`: the relay front owns `[::1]:8810` and the terminator reaches it through the same loopback portproxy. On the container route, a terminator inside the Podman machine also removes `wslrelay` from the path.

Ubuntu native and Podman:

```
terminator :443 -> http://127.0.0.1:8080   (native, or 8810 for Podman)
```

## 5.4 Config changes

The deploy config switches to proxy mode:

```json
{
  "version": 1,
  "mode": "proxy",
  "baseUrl": "https://ntfy.example.ts.net",
  "behindProxy": true,
  "port": 8810,
  "container": {
    "name": "ntfy",
    "image": "localhost/ntfy:server",
    "cacheVolume": "ntfy-cache"
  }
}
```

```powershell
ntfy-deploy mode tailscale
ntfy-deploy status
```

`mode tailscale` rewrites `mode`, `baseUrl`, `behindProxy`, and `vpn.ip` (the detected address) in the existing `ntfy-deploy.json` from the detected MagicDNS name and applies it; the other keys keep their values. The file must already exist, because `mode` does not create it.

The auth keys from [section 2.3](windows-podman.md#23-build-context) stay unchanged. The terminator ends TLS, so `baseUrl` must be the HTTPS name. On a container root `behindProxy: true` makes ntfy read the `X-Forwarded-For` header the terminator sets; without it, rate limiting and logs see `127.0.0.1` for every client. A native root keeps `behind-proxy: false`: the terminator reaches `front.listen`, and the front forwards bytes without adding a header, so logs see the front's loopback address. The loopback visitor exemption keeps rate limiting out of the native path; the front enforces its own connection cap.

`ntfy.server` may carry a reverse-proxy path prefix, for example `https://host/notify/`. Turn text is published as a JSON POST to the base URL with the topic in the body, so the proxy must route the bare prefix; acks and files use `/<topic>` under the same prefix, which must be preserved.

The container is recreated with `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY`. The image and the cache volume are unchanged, and the relay config and token are not touched. A native root rewrites `native/data/server.yml` with the base URL, keeps `behind-proxy: false`, and restarts only the ntfy child; the relay keeps running. On Ubuntu the same command applies; it publishes on all interfaces outside proxy mode and on loopback in proxy mode.

## 5.5 Remove the VPN-facing portproxy

Procedure, elevated, after the HTTPS checks pass:

```powershell
netsh interface portproxy delete v4tov6 listenaddress=100.64.0.10 listenport=8810
netsh interface portproxy show all
```

Expected: no entry for `100.64.0.10:8810`, only the loopback listener `127.0.0.1:8810 -> [::1]:8810`. The portproxy listens only on loopback and is not reachable from the private network. The VPN entry is never restored; it would expose the port outside loopback.

## 5.6 Firewall surface after the switch

No inbound rule is added, and none is needed:

- The terminator accepts connections on the private interface and already has the client's inbound allow rule.
- Nothing listens on the LAN or WAN address unless the private interface is the LAN.
- The container port stays on loopback through `wslrelay`.
- The deleted portproxy was the only Windows-side listener on `100.64.0.10:8810`.
- The optional loopback listener listens only on `127.0.0.1`; it is not reachable from the private network or the LAN.
- Access control is the private network itself, with the phone token as the only application credential. The terminator exposes only port 443.

Verify:

```powershell
netsh interface portproxy show all
Get-NetTCPConnection -LocalPort 443 -State Listen
Get-NetConnectionProfile | Select-Object Name,InterfaceAlias,NetworkCategory
```

Expected: no portproxy entry for `100.64.0.10:8810`, a 443 listener on the private address only, and the private interface in the Private profile. If the interface flips to Public, the client's allow rule can stop matching; set it back to Private.

## 5.7 Verification checklist

```powershell
curl.exe -sS https://ntfy.example.ts.net/v1/health
curl.exe -sS -o NUL -w "web ui http=%{http_code}`n" https://ntfy.example.ts.net/
curl.exe -sS -o NUL -w "https publish http=%{http_code}`n" -H "Authorization: Bearer <token>" -d "https publish test" https://ntfy.example.ts.net/ntfy-proj
```

Expected:

```text
{"healthy":true,"role":"active"}
web ui http=200
https publish http=200
```

Phone: change the server URL to `https://ntfy.example.ts.net`, no port. The app reconnects with `wss://`. Publish again with the app backgrounded.

## 5.8 Rollback

Stop the terminator or remove its 443 listener. Then switch back with `ntfy-deploy mode nord` (or the target matching the VPN), or set the full deploy config by hand and run `ntfy-deploy apply`:

```json
{
  "version": 1,
  "mode": "vpn",
  "baseUrl": "http://100.64.0.10:8810",
  "behindProxy": false,
  "port": 8810,
  "vpn": {
    "ip": "100.64.0.10"
  },
  "container": {
    "name": "ntfy",
    "image": "localhost/ntfy:server",
    "cacheVolume": "ntfy-cache"
  }
}
```

On a container root the container is recreated with the HTTP base URL; on a native root the relay rewrites `server.yml` and restarts only its ntfy child. Apply restores the VPN portproxy row from `vpn.ip`. The old VPN URL works again.

## 5.9 Expected end state

- The terminator answers `https://<name>` and forwards to `http://127.0.0.1:8810`.
- Only the loopback portproxy remains; no VPN-facing entry.
- `ntfy-deploy.json` has mode `proxy`, the HTTPS name and `behindProxy: true`, and the front or the container is healthy.
- The phone uses the HTTPS name, because the certificate covers the name and not the private address.
- A `wss://` subscribe and publish cycle works with the app backgrounded.
- Browser notifications are available over HTTPS. Do not enable them in Chrome on Android: Chrome push uses FCM.
- On reboot the private network client starts automatically; a native root starts ntfy with the relay, and a container root returns after `podman machine start`.
- Ubuntu is unaffected: the terminator targets the published port directly, with the same deploy `baseUrl` and `behindProxy` values.
