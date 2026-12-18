# 3. Ubuntu/Xubuntu path

The Linux install is the native relay: one relay daemon, the pinned ntfy binary as its child, and one systemd user unit. A host that already runs the container backend keeps it; a fresh install is native, and the container is proxy-only.

## 3.1 Install the relay

Download the release archive for the architecture, unpack it, and run the installer from the folder that holds the four binaries:

```bash
curl -fLO https://github.com/chezhenkie/ntfy-opencode-relay/releases/download/v0.7.11/ntfy-relay-0.7.11-x86_64-linux-gnu.tar.gz
tar xzf ntfy-relay-0.7.11-x86_64-linux-gnu.tar.gz
./ntfy-deploy install
```

Version 0.7.11 is the latest published download; the source tree is 0.7.12 and is not yet published, and this instruction is bumped to 0.7.12 at that cut.

The archive holds the four binaries at its root. The installer places them and the pinned ntfy under `~/.local/share/ntfy-relay`, writes `ntfy-relay.json` and `ntfy-auth.json` when absent, places `native/ntfy`, registers the user unit `ntfy-relay-startup.service`, and starts the relay. On a host without a live user manager it writes no unit and prints the skip; start the relay with `ensure`.

The relay owns ntfy as a child on `127.0.0.1:8811` behind the front on `127.0.0.1:8810`. It stops ntfy after 35 idle minutes and starts it when a publish arrives.

Create the network record, then the token:

```bash
~/.local/share/ntfy-relay/ntfy-deploy init --mode <tailscale|nord|lan> --base-url <url>
~/.local/share/ntfy-relay/ntfy-auth apply
```

`init` writes `ntfy-deploy.json` once and prints the apply step. `tailscale` writes a proxy profile with the HTTPS URL and the loopback front target; `nord` and `lan` find the interface that owns the address and write a direct profile. Direct modes are native-root modes: a container root refuses a direct profile with exit 2 (section 3.2). `ntfy-auth apply` creates the `phone` user, its `*` read-write row, and the token file; the relay attaches the token within a second.

Check:

```bash
~/.local/share/ntfy-relay/ntfy-deploy apply
~/.local/share/ntfy-relay/ntfy-deploy status
curl -sS http://127.0.0.1:8810/v1/health
```

`apply` exits 0 when the active profile answers; `status` prints the profile, interface, listener and health. Exit 3 means the profile check failed (no health answer, a listener not answering, or an unreachable forwarder); 2 means an invalid record.

## 3.2 Optional container root

A host that already runs the container backend keeps it. A container root is proxy-only: the ntfy container publishes on loopback and the VPN client's forwarder reaches it. `ntfy-deploy apply` reuses a matching running container or recreates it.

The manual equivalent, from the repository root:

```bash
docker build -t localhost/ntfy:server container
docker run -d --name ntfy --publish 127.0.0.1:8810:8080 \
  -v ntfy-cache:/var/cache/ntfy --restart unless-stopped --read-only \
  --tmpfs /tmp --cap-drop=ALL --security-opt no-new-privileges \
  --log-driver=json-file --log-opt max-size=10m \
  -e NTFY_BASE_URL=<https-url> -e NTFY_BEHIND_PROXY=true localhost/ntfy:server
```

The base URL is the proxy name the phone uses. Do not publish the container on a LAN address or add an inbound rule; the listener is loopback only.

The Docker daemon is a host service, independent of a login session. Enable it at boot so an `unless-stopped` container returns after a reboot:

```bash
sudo systemctl enable --now docker
```

Verify:

```bash
docker ps --format '{{.Names}} {{.Status}} {{.Ports}}'
docker logs --tail 5 ntfy
```
