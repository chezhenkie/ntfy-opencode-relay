# 12-control-path.md - relay control path

Status: implemented. The crate carries the response body format and error codes, the root policy, the runtime file, the listener, and a blocking client for `ntfy-admin`; the daemon serves the endpoint and `ntfy-admin` is the console CLI for the control endpoint. The network profile request follows `13`; the relay returns the command line and the CLI runs it in the current console. No profile switch needs elevation. The bridge-mode OpenCode actions and the /v1/bridge routes below are implemented on the same endpoint; the manager that calls them is user-supplied software in its own project.

## Why a local endpoint

The relay owns its config, its discovery, and its reload. A CLI that edited `ntfy-relay.json` would be a second writer and could not apply a change without a restart. One loopback endpoint keeps the config single-owned and lets the user change topics while the daemon runs. The user never edits JSON; the manual host route stays for recovery.

## Transport

The daemon listens on `127.0.0.1` with port `0`, so the OS assigns it. Nothing else is reachable: no non-loopback bind, no TLS, no proxy header trust. The listener starts after the lock is taken and stops during shutdown.

After the bind the daemon writes `<root>\ntfy-relay-endpoint.json`:

```json
{"pid":1234,"port":51234,"token":"<32 lowercase hex>"}
```

The file is `0600` on Unix and replaced atomically on every start. A stale file is ignored: the CLI accepts it only when the pid is alive and the request is answered. The token is fresh per process, from OS randomness, and is never logged. A clean stop removes the file; a crash leaves a stale file that the next start replaces. The name is separate from `ntfy-relay-control.json`, which is the command table; 0.3.0 to 0.4.1 shared one name, and a hard kill then left a runtime file that the next start read as a table and refused.

One request per connection with `Connection: close`, an 8 KiB header cap, a 16 KiB body cap, and a 5 s deadline. The three /v1/bridge POST routes (`/v1/bridge`, `/v1/bridge/reply`, `/v1/bridge/ack`) take a per-route 1 MiB body cap instead; every other route keeps the 16 KiB cap, and raising the /v1/bridge limit touches no ntfy child. `Authorization: Bearer <token>` is required on every request; a missing or wrong token is `401` with no detail. Method and path are parsed as exact strings; anything else is `404` or `405`.

## Response body

Requests carry JSON bodies; GET requests carry none. Every response is JSON:

```json
{"ok":true,"data":{...}}
{"ok":false,"error":{"code":"covered","message":"path is inside a served root"}}
```

Codes: `invalid`, `not-found`, `conflict`, `covered`, `unsupported`, `internal`, `unauthorized`, `executor_failed`, `spawn_failed`, `timeout`, `output_too_large`. HTTP status is `200` for `ok:true`, `400` for `invalid`, `401` for `unauthorized`, `404` for `not-found`, `409` for `covered` and `conflict`, `500` for `internal` and the four executor codes `executor_failed`, `spawn_failed`, `timeout` and `output_too_large`, `501` for `unsupported`; a wrong method answers `405` with code `invalid`, and a busy endpoint answers `503` with code `internal`.

## Topic operations

A topic is a project folder name. Served folders are those under an entry in `projectRoots`. The control path edits that list, which is the only user-owned key in the relay config.

`GET /v1/topics` returns `{"roots":[...],"topics":[...]}` from the running discovery.

`POST /v1/topics/add` with `{"path":"<folder>"}`:

- `~` is expanded, the path must be absolute after expansion, must exist, and must be a directory; the stored value is canonicalized with the platform's case rule.
- A path inside an entry is `409 covered`; a path equal to an entry is `409 conflict` with `path is already served`. The config is not written in either case.
- A path that contains existing entries replaces them: the contained entries are dropped in the same write, and one log line names them.
- The new list replaces `projectRoots` wholesale. The file is written to a temporary sibling, flushed, and renamed, so a failure leaves the old config.
- After the write the daemon answers with the filtered live map, then runs discovery immediately instead of waiting for the tick.

`POST /v1/topics/remove` with `{"path":"<folder>"}` removes an exact entry and applies the same write, discovery, and answer. A folder that no longer exists is still accepted for removal, so a dead root does not need a hand edit. Removing an entry that is not present is `409 conflict`. Removing the last entry is allowed and leaves a relay with no topics; an empty `projectRoots` list is valid at load time.

A write failure is `internal` with the old config intact. The relay logs one line per applied change with the resulting root count and topic count. The live root list is shared with outbound scope, and `ntfy-relay mcp` re-reads the config on every tool call, so a change applies to both without a restart.

## Stop and status

`GET /v1/status` returns `{"pid":n,"started":"<iso>","roots":[...],"topics":[...]}`. It answers only while the daemon runs; the file-based `status` subcommand stays for a stopped relay.

`POST /v1/stop` answers `{"ok":true,"data":null}` and then shuts the daemon down through the same path as SIGTERM: finish the current message, drop the queue with one log line, join the outbound and SSE tasks with a 5 s grace and a 6 s bound per task, remove the lock and the endpoint file. The CLI waits up to 15 s for the pid to exit and reports `still running` at that point. This is the graceful stop on Windows, where the windowless process receives no console event.

## Mode request

`POST /v1/mode/plan` with `{"mode":"tailscale"|"nord"|"lan"}` answers with the validated name, the absolute deploy path, and the command line `ntfy-deploy mode <name>`. The CLI runs the returned deploy path in the current console and shows the phone URL that deploy prints. The switch writes the active profile; no portproxy, host route, firewall rule or elevated shell is involved. The relay never spawns deploy, never runs elevated, and never edits `ntfy-deploy.json`; `10` owns the record and `13` owns the network standard.
Only `tailscale`, `nord` and `lan` are accepted here; a custom profile id is selected only through `ntfy-deploy mode <id>`, and `nord` requires a profile with id `vpn` in the record.

## OpenCode actions (bridge mode)

A bridge-mode manager calls this endpoint through its relay control client module: it reads the endpoint file and token, sends JSON over HTTP, and never holds the ntfy token or calls OpenCode itself. The relay executes through the same adapter and target selection as the phone path. There is no second listener, second publisher, new MCP server or extra binary. The relay control client module is not part of this repository; it must use the routes and request and response JSON fields defined in this spec.

`sessions`, `prompt`, `reply` and bridge delivery (`POST /v1/bridge`) wait up to 35 s for the OpenCode call; `POST /v1/herdr` can wait up to about 14 s (a 10 s program timeout plus a 2 s reader join grace per stream) because the program runs inline on the control worker, so a caller needs a read timeout above that; the bundled blocking client in `control` defaults to a 5 s read timeout, which is not enough for those long routes. Every other route keeps 5 s. The listener serves at most four concurrent connection workers (`MAX_WORKERS` 4): a slow herdr call occupies one worker, and with four busy connection workers a fifth connection is refused at once with `503` and code `internal` (the busy answer). Prompt, reply and bridge JSON object text is message content and is not logged; log lines carry ids and counts only.

### Sessions

`GET /v1/sessions` answers `{"sessions":[{"id","topic","project","parent","title","updated","viewed","running"}]}` for every discovered project, up to 20 sessions per project (the per-project fetch limit, `ROUTE_SESSION_LIMIT`). `parent` and `title` are null when absent. A manager picks a session id from this list.

### Prompt

`POST /v1/prompt` with `{"project":"<path>","session":"<id or null>","text":"<text>","files":[{"path":"<path>","bodyHash":"blake3:<64 hex>"}],"create":false}`:

- `project` is a discovered project's canonical path; its topic name also resolves. An undiscovered project is `404 not-found`.
- A null `session` with `create:false` routes like a phone prompt: pending target, then previous target, then newest activity. A successful prompt stores the last target and clears a one-shot pending target it used.
- A null `session` with `create:true` creates one session with the adapter agent and model, then prompts it. `create` with a session id is `400 invalid`.
- A named `session` must be in the fetched session list for that project and must not be a child session: an unknown id is `404 not-found`, a child id is `400 invalid`.
- Text or at least one file is required. Each file entry is `{"path":"<host path>","bodyHash":"blake3:<64 hex>"}` with both keys required; the path must exist as a regular file, or the answer is `400 invalid` naming it. The file `bodyHash` is verified over the exact file bytes before delivery and a malformed or mismatching value is `400 invalid`; a bare path string fails the body parse, and no file hash is returned (spec 15). The relay attaches the path as it attaches a saved phone attachment, and `@skill` mentions resolve as on the phone path. The 16 KiB body cap applies to the JSON, not the file bytes.
- Delivery is the configured routing delivery, queue by default, as for plain phone text. The answer is `{"session","topic","project","created"}`.

### Reply

`POST /v1/reply` takes `{"session":"<id>","permission":"<id>","decision":"once|always|reject"}` or `{"session":"<id>","form":"<id>","text":"<text>"}`. `allow` and `deny` are accepted as aliases for `once` and `reject`. A session and exactly one of the permission or form id are required; a reply without an id is refused.

A permission reply goes to the named session and permission id and removes its ask record when the record is present. A form reply cancels the named form with the text; empty text dismisses it with the standard reason. The answer is `{"kind","session","id","decision","alreadyAnswered"}`. A request already settled on the server answers `ok` with `"alreadyAnswered":true` and clears the record; any other refusal keeps the record.

### Stats

`GET /v1/stats` answers `{"pid","started","phase","queue","lastEventAge","frontAsleep","topics","targets","asks","forms","wakes"}`. `phase` is `starting` or `ready`, mirroring the lock. `lastEventAge` is seconds since the last SSE event, or -1 before the first. `frontAsleep` is true while the front answers 503 with `"healthy":false` (the native child is asleep) and false while awake or with no native front; it comes from the native awake state with no OpenCode call. A program that calls a relay without the field treats the front state as unknown. Each target is `{"topic","session","pending"}` from the stored routing hints. Each ask is `{"session","permission","code","topic","title","pushed"}` and each form is `{"session","form","topic","title","pushed"}`, newest first; a manager takes reply ids from here and never guesses the newest ask. `stats` makes no OpenCode call, so it answers while OpenCode is down, and it carries no message bodies and no file content.

### Wake

`GET /v1/wake` answers `{"wakes":[{"id","service","topic","session","at"}]}` with the pending wake records in record order. `POST /v1/wake/ack` with `{"id":"<id>"}` clears one after the manager starts the service; an unknown id is `404 not-found`. Records live in memory for one relay process and are lost on a restart. No relay event records a wake, by design for now, so the list stays empty; a manager polls it on its own tick and there is no second listener. A /v1/bridge/inbox entry is not a wake record. The bridge specs record the settled `bridge:web` inbox entry itself as the producer path and no relay wake recorded for it, and no producer is built for other /v1/bridge/inbox entries, so `GET /v1/wake` stays empty for bridge requests.

No readiness decision is made by the relay. Whether a service needs a wake, and whether it is ready, is decided by the bridge or the manager from its own state. The relay only records, lists and acks a wake record, and the `service` value in that record stays an opaque string from its trigger source.

### /v1/bridge routes

The /v1/bridge routes carry bridge-to-agent and agent-to-bridge JSON objects on this endpoint. They never enter ntfy: no topic, tag, publish, broadcast, phone copy or ntfy message cap, and the ntfy child may stay stopped for the whole route set. The /v1/bridge handlers do not touch the publisher, the front, the subscription or the ntfy token. Bridge delivery goes through `control_prompt` in `runner.rs`, so it updates routing hints as a prompt does; the queue, inbox and ack handlers only record or clear inbox entries. Direction is fixed per route in the first version; no route carries both directions in this version.

Every bridge JSON object is `{"v":1,"id":"<16 lowercase hex>","kind":"request|response","bridge":"bridge:<suffix>","target":{"project":"<path>","session":"<id or null>"},"action":"<verb>","args":{},"reply":"<id or null>"}`. The sender generates `id`; the relay generates none. A `request` always has `reply` null and a `response` always names the entry it answers there. The relay validates `v`, the id and reply-pointer fields, `kind`, the `bridge` prefix and the target, and passes `action` and `args` unchanged. The reply pointer is checked only for its format (16 lowercase hex); the relay does not check that a matching entry exists. The suffix after `bridge` is opaque to the relay; there is no fixed subject list and no relay change when a suffix is added. Invalid bridge JSON objects are `400 invalid` before the loop, and bridge JSON content is never logged. The relay checks only that `bridge` starts with `bridge`; the colon and suffix in the example are the sender's choice, not relay validation.

Toward the bridge, and toward any other program a `bridge:` suffix names, the relay only carries, queues, delivers and publishes JSON objects and validates the JSON fields, resolves the delivery target, and refuses a target it cannot deliver to, and does nothing more.

The field validation above and the target resolution in the delivery route below are delivery work. Invalid fields are `400 invalid`; an undiscovered project, an unknown session or a child session is refused because the relay cannot deliver to it, with no phone or topic fallback. Neither is interpretation of the suffix, `action`, `args` or request body content, and neither is an allow, deny, gate or policy decision. The program behind the suffix interprets those fields and decides.

This is the relay's role toward the bridge and other programs behind `bridge:` suffixes. The relay's own phone-to-OpenCode path is unchanged, including its native commands, permission replies and form answers.

No phone path through ntfy to the bridge or another program behind a `bridge:` suffix exists today; open work 10.21 (the relay command topic) is deferred and not built.

- `POST /v1/bridge` is bridge-to-agent only: `kind` is `request` for new work or `response` answering an agent inbox entry. It delivers the exact envelope body bytes as prompt text to the resolved target through `control_prompt` in `runner.rs`, the same function `POST /v1/prompt` calls, with no create: a null `session` resolves pending target, then previous target, then newest activity; a named session must be in the fetched session list for that project and not a child. An undiscovered project is `404 not-found`, an unknown session is `404`, a child session is `400 invalid`, with no fallback to a topic or the phone. The answer data is `{"id":"<bridge JSON object id>"}`.
- `POST /v1/bridge/reply` is agent-to-bridge only. The OpenCode agent posts there: a `response` naming the bridge request it answers, or a spontaneous `request` with `reply` null. The relay delivers nothing from this route; it queues the bridge JSON object in the inbox under its own id and answers `{"id":"<bridge JSON object id>"}`. A second pending entry with an id already in the inbox is `409 conflict`.
- `GET /v1/bridge/inbox` answers the wrapped outer JSON `{"bodyHash":"blake3:<64 hex>","body":{"ok":true,"data":{"inbox":[<items>]}}}` with the pending agent-to-bridge entries, oldest first: each entry is the stored wrapper item inside `body.data.inbox`, with its sender hash beside the stored body bytes. The bridge polls it on its own tick.
- `POST /v1/bridge/ack` with `{"id":"<id>"}` clears one entry by its own id and answers `{"id":"<id>","acked":true}`; an unknown id is `404 not-found`.

Inbox entries live in relay memory only, modelled on the wake record: an entry stays until the bridge acks it or the relay process restarts, with no expiry timer in this version, and a restart drops pending entries so the sender reissues under a new id. Event-feed capture of the agent turn is deferred; the first version return path is the explicit post by the OpenCode agent described above.
Hashing on the two bridge POST routes and the inbox items is specified in `15-traffic-hashing.md`: the JSON `bodyHash` object is required and verified over the exact `body` JSON bytes before delivery or queueing, bare bridge JSON is refused `400 invalid` with `bodyHash required`, an inbox entry keeps its sender hash in relay memory, and every handler answer on `POST /v1/bridge`, `POST /v1/bridge/reply` and `GET /v1/bridge/inbox` (outer JSON; entries stay verbatim) is the response wrapper hashed over the exact emitted bytes. `15-traffic-hashing.md` is the normative home for the value, carriers, vectors and open items.

Control-action hashing (`POST /v1/prompt`, `POST /v1/reply`, `POST /v1/wake/ack` and `POST /v1/bridge/ack` request JSON, and answers on those four routes plus `GET /v1/sessions`, `GET /v1/stats` and `GET /v1/wake`) is specified in `15-traffic-hashing.md`: the `bodyHash` wrapper is required and verified over the exact `body` JSON bytes before the route parses the request, bare request JSON is refused `400 invalid` with `bodyHash required`, and every answer on those routes is the JSON object `{"bodyHash":"blake3:<64 hex>","body":<response JSON>}` hashed over the exact response bytes the relay emits. The `POST /v1/herdr` request and answer use the same wrapper, specified under Herdr executor above and in `15-traffic-hashing.md`. The lane routes keep their own request parsing and per-entry inbox forms, and their handler answers use the same response wrapper. A refusal produced before routing, such as a bearer or framing refusal, and a wrong method on a carrier path stay bare JSON.

Expected requests include a spontaneous `bridge:web` request that the OpenCode agent posts to `/v1/bridge/reply` and that the relay queues in the inbox. The bridge polls the inbox and answers through `/v1/bridge`, and interim progress answers may precede the final answer. Interim answers are part of this pattern; they are not abuse, failed retries or phone-path activity. The relay treats `bridge:web` as an opaque suffix, delivers each bridge JSON object through `control_prompt` in `runner.rs`, and derives no behaviour from interim answers. Interim answers get no relay linkage or dedupe: each is a separate prompt delivery, and the bridge acks the spontaneous entry only after the final answer is successfully delivered. No relay change follows from this pattern.

### Herdr executor

`POST /v1/herdr` is a generic management route on the same loopback endpoint, for any manager holding the endpoint token; it is not bridge-specific, and the bridge can call it as an ordinary relay control client. The relay holds no Herdr policy, layout, space or terminal state and starts no Herdr daemon. It adds no listener, token, process or config key. Any token holder can run any window command the installed Herdr app exposes. No phone path through ntfy to Herdr or to a `bridge:` suffix exists; forwarding a phone herdr message into the bridge lane is rejected and not built.

The route is a request and response carrier and takes the wrapper `{"bodyHash":"blake3:<64 hex>","body":{"method":"<method>","args":{...}}}`. The wrapper is required: `request_carrier` and `split_carrier` verify the hash over the exact `body` JSON bytes before the route parses the request. A bare body is refused `400 invalid` with `bodyHash required` in a verified wrapper, and a wrong or malformed hash is refused the same way. The request body cap is the default 16 KiB.

The inner body parses as `{"method":"<method>","args":{...}}`; an omitted `args` defaults to `{}`, and a missing or non-string `method` fails the parse with `400 invalid` and message `body must be {"method":"<method>","args":{}}`.

The dispatch table in `rust/crates/herdr/src/dispatch.rs` is the method surface; a method joins it only with its adapter and tests. Method validation runs before any program starts: an empty method, a method over 64 characters or one containing a control character is `400 invalid` with `invalid method`; a non-object `args` is `400 invalid` with `invalid args`. The methods are:

- `status` (args must be an empty object) runs `herdr-app status`. The answer data is the parsed JSON stdout, or `{"text":"<stdout>"}` when stdout is not JSON.
- `ls` (args must be an empty object) runs `herdr-app ls`, with the same parse-or-text answer.
- `hc.ls` (only key `all`, a boolean; `false` omits the flag; an unknown key or non-boolean value is `invalid args`) runs `hc ls`, plus `--all` when `all` is true; parse-or-text answer.
- `hc.get` (exactly key `target`, a non-empty string) runs `hc get <target>`; parse-or-text answer.
- `hc.read` (allowed keys `target`, a required non-empty string, and `lines`, an optional unsigned integer) runs `hc read [--lines <n>] <target>`. Its answer data is always `{"text":"<stdout>"}`, even when stdout parses as JSON.
- Any other method starting with `hc.` is `400 invalid` with `unknown method`.
- Any other method is a window command name: two or more dot-separated segments, each starting with an ASCII letter and continuing with ASCII letters, digits, `_` or `-`. It runs `herdr-app do <method> <args object serialized as one JSON argument>` with the parse-or-text answer. A malformed name, such as a name with no dot, an empty segment or a leading dash, is `400 invalid` with `unknown method`. All method and args refusals happen before any program starts.

Programs resolve by name through `PATH` (`herdr-app`, `hc`); there is no shell, no absolute install path and no config key for program paths. `argv` is a list, stdin is null, stdout and stderr are piped and drained, and on Windows the child is started with `CREATE_NO_WINDOW`. `herdr-app` is only ever run as `status`, `ls` or `do`, never bare. The executor runs inline on the per-connection control worker thread.

Limits: combined stdout and stderr retention is capped at 256 KiB; exceeding it kills the child and answers `output_too_large` with `executor output too large`. The serialized response, were it wrapped, is measured before sending; over 512 KiB (more than 524288 bytes; 512 KiB itself is allowed) answers `output_too_large` with `executor answer too large` instead of the data. Both are typed refusals, never truncation. The default program timeout is 10 s; on timeout the child is killed and reaped, then the reader threads are joined with a 2 s grace per stream. A stream still open after its grace is detached, and when the child exited on its own but a stream did not complete the call answers `500 executor_failed` with `executor output did not complete`, so the worst-case handler wait is about 14 s (10 s program timeout plus 2 s grace per stream). Error text from a failed run is trimmed stderr, else trimmed stdout, else `executor failed`, clipped to 512 characters; spawn-failure text is clipped to 512 characters; args content is never echoed.

Answers are wrapped once as `{"bodyHash":"blake3:<64 hex>","body":<response JSON>}`. Success is `{"ok":true,"data":<executor data>}`; failure is `{"ok":false,"error":{"code":"<code>","message":"<message>"}}`. Method, args and body-parse failures answer `400` code `invalid` with the fixed messages above. Program and runner failures answer `500` with the shared codes `executor_failed` (non-zero program exit), `spawn_failed` (program could not start), `timeout` (`executor timed out`) and `output_too_large` (`executor output too large` or `executor answer too large`). A wrong method, such as `GET /v1/herdr`, answers `405` bare JSON with code `invalid`, like other carrier paths.

The handler logs exactly one info line per handled herdr request: `herdr http=<status> bytes=<n>`, where `n` is the length of the inner unwrapped response body bytes. Method, args, program output, error message, topic and result content never appear in the log. Carrier refusals before the handler are not logged, like other routes.

Hashing on the route is specified in `15-traffic-hashing.md`: the `bodyHash` request wrapper is required and verified over the exact `body` JSON bytes before parsing, and every handler answer is the response wrapper hashed over the exact emitted bytes.

## CLI

`ntfy-admin`, a console exe beside the relay. It talks to the endpoint only, with no config parsing and no second backend:

```text
ntfy-admin topics
ntfy-admin add <folder>
ntfy-admin remove <folder>
ntfy-admin status
ntfy-admin stop
ntfy-admin mode <tailscale|nord|lan>
```

It resolves the install root like the relay: `NTFY_RELAY_HOME`, else the directory that holds the binary. It reads the endpoint file and exits `3` with `no running relay` when the file is missing, the pid is dead, or the port refuses. A `401` means a stale token: the request is sent again once, which re-reads the file. Output is one line per item, no color, and `--json` prints the response body unchanged; `mode --json` exits `2`, because the mode switch runs the deploy path in the current console and has no plan-only rendering.

Exit codes: `0` ok, `1` refused or failed, `2` usage, `3` no running relay, `4` platform command failed. `mode` passes the deploy exit code through: 2 invalid record, 3 unhealthy, 4 platform failure. `stop` waits up to 15 s for the pid to exit and reports `still running` otherwise. Plain output uses `root:`, `topic:`, `pid:`, `started:`, `mode:`, `deploy:`, and `command:` lines. A rejected request prints `FAIL <code>: <message>` on stderr. `ntfy-admin` wraps topics, status, stop and mode only; the OpenCode actions and the /v1/bridge routes are called by the relay control client module in the bridge binary, the /v1/herdr route by any manager holding the endpoint token, or by curl.

## Crate

`control` is a library shared by the daemon and the CLI: request and response types, the path policy, the runtime file, the pid liveness check, the token check, the listener, and a small blocking client for `ntfy-admin`. It adds no binary and depends on `core` for config types. `server` owns the socket, the framing, the per-route caps, and the bearer check; `app` injects the config write and the discovery trigger through a call channel, so the endpoint holds no policy of its own. `app` routes the OpenCode actions to the adapter and the ask and form registries the phone path uses, owns the wake record and the bridge inbox, and runs `POST /v1/herdr` through the injected Herdr executor. `herdr` (`rust/crates/herdr`, package `ntfy-relay-herdr`) is the only Herdr client: the `HerdrExecutor` trait, the dispatch method table, the capped subprocess runner with a fake runner test seam, the typed error type and the 512-character error clip. It depends on `serde_json` only; `app` depends on `herdr`, and `run` in `rust/crates/app/src/runner.rs` injects the production executor at `control_endpoint::start`. `admin` is the binary: argument parsing, one request per command, and one line per item.

## Tests

Unit: path policy for equal, inside, containing, `~`, relative, missing, and file paths with the Windows case rule; response body and error mapping; token compare and header parsing; endpoint file write, stale file, and `0600` on Unix; pid liveness. Integration: a listener on port `0` with a fake handler, one request per connection, `401` on a wrong token, the 16 KiB body cap on other routes, and the 1 MiB per-route cap on the /v1/bridge POST routes. The app adds the routing table, the mode plan, the root edit, and the atomic config write; `admin` adds argument parsing, the response rendering, the 401 retry, the stop wait, and the mode run over a fake endpoint. The OpenCode actions are covered in `app` with a fake adapter: the sessions list, routed, explicit and create prompts, child and unknown session refusals, permission and form replies by id including settled outcomes, the stats fields including `frontAsleep`, the wake poll and ack, invalid bodies at the handler, and refusal while the relay waits for its token. The /v1/bridge routes are covered the same way: invalid bridge JSON objects refused before the loop, a routed bridge delivery prompting the resolved session and refusing a child session, and the queue, inbox order, duplicate-id refusal and ack round trip. The control-action carriers are covered at the handler: a wrapped request verifies before parsing, a wrong or malformed carrier refuses, bare JSON is refused on all seven carrier POST routes in a verified wrapper, every answer on the five carrier POST routes and the three carrier GET routes is wrapped with the hash over the exact serialized bytes, the answers on `POST /v1/bridge`, `POST /v1/bridge/reply` and `GET /v1/bridge/inbox` are wrapped the same way, prompt files verify their digest and refuse bare, malformed or mismatching entries before delivery, and every other route stays bare. The `/v1/herdr` route is covered in `app` with a fake executor: wrong and malformed hashes refused before any call, unknown and invalid methods and args refused with no program start, a call returning executor data in a verified answer wrapper, a failed execution wrapped as `executor_failed`, typed timeout, spawn and output-cap errors wrapped with their codes, an oversized answer refused as `output_too_large` in a verified wrapper, `GET /v1/herdr` answering `405`, and one log line per handled request with counts only and no method, args or output. The `control` tests cover `HerdrRequest` arg defaulting and string method requirement, the herdr error JSON, and the executor error codes mapping to 500. The `herdr` crate has 29 unit tests across dispatch, runner and error; they use the fake runner and never spawn a real herdr program, and the production-runner tests use a nonexistent program name or `sh` on Unix. No /v1/bridge test publishes to ntfy or touches the publisher, front or subscription.

## Open

- The status response may carry the last log line later; it does not now.
- A settings endpoint is not defined: `projectRoots` is the only user-owned key, and it is reached through topics.
- A wake producer is not built by design for now: no relay event records a wake, so `GET /v1/wake` answers empty. /v1/bridge/inbox entries are not wake records. For the settled `bridge:web` case the bridge specs record the inbox entry itself as the producer path, with no relay wake recorded. For non-web scenarios the bridge supplied the concrete scenario list and the relay classified it: scenarios with no relay-observable signal already ride the lane or demand paths, and the two prompt-observable candidates do not justify a producer. Decision: no producer by design for now, so `GET /v1/wake` answers empty. A prompt that cannot be delivered because OpenCode is stopped fails to its sender as today; the relay does not hold, watch or retry prompts, because that is OpenCode session and process management, not transport. A prompt-text marker is not built, because every plausible marker writer (bridge, manager, agent) already has a direct lane or demand path to wake its service; an event mapping stays rejected, because it needs definition knowledge the relay must not carry, and an explicit record call stays test-only. The generic loopback control channel remains the path for a user-supplied manager to build its own OpenCode controller and waker on its side. Revisit only if the bridge adopts the optional OpenCode child, and then record-only at most. The `service` value in a record is only an opaque string from its trigger source; the record also carries `id`, `topic`, `session` and `at` with fields listed above.
- Wake readiness is not decided by the relay in any candidate above. The bridge or the manager decides whether a wake is needed; the relay records, lists and acks only, with no producer built by design for now.
- Hashing is specified in `15-traffic-hashing.md`: implemented on the control-action JSON carriers, the bridge-lane request and inbox items, prompt-attachment file verification and the wrapped outgoing lane answers including the inbox outer JSON, with digests required on incoming JSON in version 2 (bare requests are refused `bodyHash required` and bare prompt paths fail the body parse); the relay-to-OpenCode prompt JSON carries no hash there.
