# End-to-end smoke tests

One Node script, `smoke.mjs`, exercises the live ntfy server over its HTTP API: the anonymous health endpoint, the deny-all gate, signup refusal, a bad token, header and JSON publish, poll read-back, SSE delivery, and an attachment round trip.

It needs no npm packages and speaks only to the server. The listener, container, and relay process are covered by `ntfy-relay status` and `ntfy-deploy status`.

## Run

Windows, from the repository root:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\e2e-smoke-tests\run-windows.ps1
```

Linux:

```bash
bash e2e-smoke-tests/run-linux.sh
```

`run-linux.sh` accepts `--base-url`, `--token-file`, `--topic`, and `--timeout`; `run-windows.ps1` takes `-BaseUrl`, `-TokenFile`, `-Topic`, and `-TimeoutMs` and forwards them as those options. `node e2e-smoke-tests/smoke.mjs` runs the same suite directly. Both wrappers honour `NTFY_NODE` when `node` is not on PATH (the Windows wrapper falls back to `%ProgramFiles%\nodejs\node.exe`).

The base URL defaults to the platform loopback: `http://[::1]:8810` on Windows and `http://127.0.0.1:8810` on Linux. Pass `-BaseUrl` or `--base-url` only for a proxy name or another listener. The token file defaults to `$NTFY_TOKEN_FILE`, else `$NTFY_RELAY_HOME/ntfy-token.txt`, else `%LOCALAPPDATA%\ntfy-relay\ntfy-token.txt` on Windows, else `bin/ntfy-relay/ntfy-token.txt` under the repository. On Linux the installer leaves `NTFY_RELAY_HOME` unset and the root is `~/.local/share/ntfy-relay`; pass `--token-file ~/.local/share/ntfy-relay/ntfy-token.txt` or set the variable.

To test the phone route instead of loopback, pass the name the phone uses:

```bash
bash e2e-smoke-tests/run-linux.sh --base-url https://ntfy.example.ts.net
```

## Checks

| check | proves |
|---|---|
| `health-anonymous` | `/v1/health` answers 200 with `healthy:true` and needs no token |
| `publish-denied-anonymous` | an untokened publish returns 403 and stores nothing |
| `read-denied-anonymous` | an untokened poll returns 401 or 403 |
| `signup-refused` | `POST /v1/account` does not answer 2xx, so signup is closed |
| `token-random-refused` | a random `tk_` token is refused on publish and on read |
| `publish-header` | token publish to `/<topic>` with `Title`, `Tags`, and a text body returns one 12-character message id |
| `read-back` | `/<topic>/json?poll=1&since=` returns that id with the same body, title, and `oc-out` tag |
| `sse-live` | `/<topic>/sse?since=` opens, a later publish arrives as a message frame with the same body |
| `publish-json` | JSON publish to the base URL returns a message that reads back with the same title; the priority is reported but not compared |
| `attachment-roundtrip` | a `PUT` upload stores the file, and the attachment URL returns the same bytes |

Before the checks, the suite polls the topic once with the configured token. A 401 or 403 ends the run with `FAIL setup token: refused` and exit code 2 instead of ten separate check failures.

## Options

| option | environment | default |
|---|---|---|
| `--base-url` | `NTFY_BASE_URL` | `http://[::1]:8810` on Windows, `http://127.0.0.1:8810` on Linux |
| `--token-file` | `NTFY_TOKEN_FILE` | relay root `ntfy-token.txt` |
| `--topic` | | `e2e-smoke` |
| `--timeout` | | `10000` ms per request |
| `--cache-db` | `NTFY_CACHE_DB` | none |
| `--attachment-dir` | `NTFY_ATTACHMENT_DIR` | `attachments` beside `cache.db` |

## Notes

The suite publishes to `e2e-smoke` with the `oc-out` tag. The relay ignores that tag and subscribes only to project folder names, so the messages never reach a session.

ntfy has no HTTP route that removes a published message. With `--cache-db` the suite deletes the topic's rows from a local `cache.db` and removes their attachment files, which requires Node 22.13 or newer; without it, cleanup prints `skipped` and the messages expire with the server cache. The CI container job bind-mounts its cache directory, so the topic is empty after that run.

An attachment URL is a bearer capability. The download needs no token, so anyone holding the URL can fetch the file until it expires.

The token is read once and never printed. Exit code 0 means every check passed, 1 means at least one failed, 2 means the setup or an argument was wrong.

## Front checks

`front.mjs` exercises the phone-facing front of a native root, which the smoke suite reaches only with ordinary HTTP. It opens a raw WebSocket upgrade, uploads and downloads a 16 MiB attachment, and with `--wake` proves that a second request is answered while the first write is held waiting for a sleeping ntfy. It needs the same token file and base URL as the smoke suite.

```powershell
node e2e-smoke-tests\front.mjs
node e2e-smoke-tests\front.mjs --wake --asleep-timeout 180000
```

The first form needs ntfy awake and runs the upgrade and attachment checks. The wake form waits for the backend to report asleep itself, within `--asleep-timeout`; set `ntfy.native.idleMinutes` to 1 in `ntfy-relay.json`, restart the relay and let the idle window pass if you want that wait short, then run it and restore the value. The run leaves its messages and the uploaded file in the `e2e-front` topic and the native attachment folder; they expire with the 72 h cache.

Each run adds a 16 MiB file to the visitor's attachment total, a per-visitor limit defaulting to 100M and separate from the server's `attachment-total-size-limit: "1G"`. After a few runs the upload is refused with `41301 attachment too large, or bandwidth limit reached`. Clear the topic's rows and files by running the smoke suite against it with the native cache paths; cleanup removes the old front files too, and a following front run passes:

```powershell
node e2e-smoke-tests\smoke.mjs --topic e2e-front `
  --cache-db "$env:LOCALAPPDATA\ntfy-relay\native\data\cache.db" `
  --attachment-dir "$env:LOCALAPPDATA\ntfy-relay\native\data\attachments"
node e2e-smoke-tests\front.mjs
```

`--size-mb` changes the attachment size up to the server's 40 MiB limit. `--timeout` bounds each request, and `--asleep-timeout` bounds the wait for the sleep.
