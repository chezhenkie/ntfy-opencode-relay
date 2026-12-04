# Mock bridge and relay

Temporary, standalone test peer for the sleeper front described in `relay-front-plan.md`. It exists to exercise the relay side of the wake protocol before the real bridge is ready, and it is the reference the bridge is later asked to reproduce. Delete this folder only after that reproduction is complete and proven.

Node 20 or newer, no dependencies. It does not import or copy any bridge project code, schema or vocabulary. The only inputs are the ntfy plan and the relation in `docs/bridge-relay-relation.md`.

## Run

```powershell
node demo.mjs
```

The demo uses ports 18810 to 18852 so it never touches the live stack. It starts five short-lived mock bridges, runs 15 checks, prints PASS or FAIL per check, and exits non-zero on a failure.

Manual run on the faithful ports:

```powershell
node mock-bridge.mjs --ttl-minutes 35
curl.exe -sS http://[::1]:8810/v1/health
```

The bridge starts the relay, prints the front URL, and leaves the machine, container and OpenCode down until a publish arrives. The token is created in `state/token.txt`; it is printed nowhere. A manual publish:

```powershell
$token = (Get-Content .\state\token.txt).Trim()
curl.exe -sS -X POST -H "Authorization: Bearer $token" --data "hello" http://[::1]:8810/proj
```

The default ports are the production ones: front `[::1]:8810`, upstream `[::1]:8811`, OpenCode `127.0.0.1:8812`. Stop the live container first if it still publishes 8810. Environment overrides: `MOCK_FRONT_PORT`, `MOCK_UPSTREAM_PORT`, `MOCK_OPENCODE_PORT`, `MOCK_STATE_DIR`, `MOCK_TOKEN_FILE`, `MOCK_CONTROL_TOPIC`.

## What it proves

- The relay holds the front while the machine, container and OpenCode are down; health answers 503 with `healthy:false` and never wakes.
- A subscription or UI request gets 503 with `Retry-After: 30` and never wakes.
- An unauthenticated request gets 401 and changes no state.
- An authenticated publish is held while the bridge starts the machine, the container and OpenCode, then forwarded to 8811 and returned unchanged.
- Concurrent publishes share one wake and one container start.
- Past the wake cap the phone gets 503 with `Retry-After: 30`; the start may finish behind the reply.
- The bridge owns the TTL. Idle stops OpenCode, the container and the machine; the relay stays up. TTL 0 never stops.
- With other containers reported, idle stops the container and keeps the machine.
- The relay polls the container health and the OpenCode registration and reports changes to the bridge. The bridge does not poll the runtime after a start.
- The bridge never reads the ntfy token; token rotation takes effect on the next request without a restart.

## What it does not model

Real Podman, `ntfy-deploy apply|status`, the portproxy, the Android client, ntfy's own JSON and WebSocket protocols, the MCP process, rate limiting, or the definition loader. The WebSocket path only tunnels bytes while the upstream is healthy and returns 503 while asleep.

## Files

- `mock-bridge.mjs`: lifecycle owner and wake decision. TTL, start and stop order, stats sink.
- `mock-relay.mjs`: front on 8810. Token check, wake lock, hold, proxy, 503 paths, control topic, stats.
- `mock-ntfy.mjs`: upstream on 8811. Health, publish echo with body hash, SSE.
- `mock-opencode.mjs`: registration file and health endpoint.
- `demo.mjs`: the scenarios above.
- `PROTOCOL.md`: event and decision frames, state machine and timing.
- `state/`: token and runtime files, ignored.
