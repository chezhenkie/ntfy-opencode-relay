# Mock wake protocol

This is the mock's concrete proposal for the relay to bridge channel. The plan leaves the transport and verbs open; this file records what the mock does so the bridge reproduction can match it, not as an accepted decision.

## Transport

Loopback HTTP on `127.0.0.1`, an ephemeral port. The bridge writes `state/bridge.json` with `pid`, `port` and the three service ports. The relay is started with `MOCK_BRIDGE_URL`. No authentication on the control channel: it is loopback only and the mock's purpose is the lifecycle, not the endpoint.

## Relay to bridge

`POST /v1/relay/event`

```json
{
  "event": "publish",
  "at": "2026-12-04T14:00:00.000Z",
  "request": {
    "method": "POST",
    "path": "/proj",
    "topic": "proj",
    "kind": "message"
  },
  "stats": {
    "container": "down",
    "health": false,
    "opencode": "absent",
    "at": "2026-12-04T13:59:58.000Z"
  }
}
```

`event` is `publish`, `wake`, `activity` or `sleep`. A publish carries metadata only: method, path, topic and kind. The bridge never sees the body or the token.

`POST /v1/relay/stats`, every 2 seconds or on change:

```json
{ "container": "up", "health": true, "opencode": "ready", "at": "2026-12-04T14:00:00.000Z" }
```

## Bridge to relay

The response to a publish or wake is held until the start finishes or fails:

```json
{ "decision": "forward", "wakeMs": 420, "asleep": false }
```

```json
{ "decision": "reject", "status": 503, "retryAfter": 30, "reason": "refused" }
```

`activity` answers `{"decision":"noop"}` and resets the idle clock. `sleep` answers `{"decision":"handled"}` after the stop. `reject` becomes 503 with `Retry-After: 30` at the front.

The response is a decision, not a task queue. Push and prompt tasks are out of scope for the mock.

## Front rules

| Request | Asleep | Awake |
| --- | --- | --- |
| `GET /v1/health` | 503, `healthy:false`, no wake | proxied |
| other `/v1/*`, subscription, UI | 503, `Retry-After: 30`, no wake | proxied |
| `POST /` or `POST /<topic>` | token check, then wake and hold | token check, then proxied |
| `POST /relay-control` | handled locally | handled locally |
| WebSocket upgrade | 503, no wake | tunnelled |

Control topic commands: `/wake` starts the services explicitly; `/status` answers the front, upstream, wake and last stats; `/sleep` asks the bridge to stop now. The real relay serves the same topic through its subscription while awake; the mock handles it locally in both states.

## Lifecycle

At boot the bridge starts the relay first and leaves the services down, because the front must answer while asleep. A wake starts the machine, the container and OpenCode, in that order, and never restarts the relay. The relay's health on 8811 and the OpenCode registration gate the forward. OpenCode is a soft dependency for a publish; a failed start is logged and the publish still goes through.

Idle stop order: OpenCode, container, machine. The relay stays. A stop with other containers reported keeps the machine. TTL is minutes, 0 = never, default 35. Any forwarded publish resets the clock; health probes and stats do not.

## Timing

- Wake cap: 10 seconds by default (`--wake-cap-ms`). Past it the front answers 503 and stops waiting; the bridge may finish behind the reply.
- Container health gate: 5 seconds.
- OpenCode registration gate: 3 seconds.
- Idle check: every 250 ms; TTL is not a precise timer.
- Stop grace: 3 seconds, then kill.

## State machine

`asleep` means the container is down and the front answers 503. `waking` means one caller holds the wake promise and other callers wait on it. `awake` means the container health on 8811 answers 200. The mock reports `front` and `asleep` separately from `subscribed`; it has no subscription, so `front` is the only readiness signal it proves.
