# HERDR-BUILD-PLAN.md - build plan for the relay Herdr action and phone forwarding

Status: plan only, written 2026-12-27.
The build itself runs next session under board task #94.
Request: bridge board message 93 on this board, answering bridge tile 128.
Owner decisions behind the request:
the relay forwards phone messages addressed to the bridge into the bridge lane, and the machinery is built first with the Herdr method surface filled in as it grows.
Copies: this plan lives at the repo root (`HERDR-BUILD-PLAN.md`) and in `docs/herdr-build-plan.md`.
Update both copies together, or delete the root copy when the built text in the specsheet supersedes it.

## 1. The simple shape

One new crate, one new route, one forwarding hook.
No new listener, no new token, no new process, and no Herdr policy or state in the relay.
The bridge already validates `bridge:herdr` envelopes and calls one wrapped call shape.
The relay executes that call against the installed Herdr programs and answers on the same shape.
Phone messages addressed to the bridge enter through the existing phone inbound handling and join the same lane as inbox request entries.
The bridge answers those entries as it answers every lane entry.

## 2. Current state this builds on

Workspace: `rust/Cargo.toml` lists 12 crates, including `opencode` and `control`.
The new crate joins that list as `crates/herdr`, next to `opencode`, mirroring its role as the only client for its external program.
Control endpoint: `rust/crates/app/src/control_endpoint.rs` owns the fixed carrier route lists, the per-route body caps, and the one-request-per-connection listener.
The lane request parser is `parse_bridge_carrier`, and envelope validation is `parse_bridge_envelope` in the same file.
Lane types live in `rust/crates/control/src/types.rs`: `BridgeEnvelope` carries `v`, `id`, `kind`, `bridge`, `target`, `action`, `args`, and `reply`.
Validation requires id and reply pointer as 16 lowercase hex, `kind` as request or response, a `bridge` value starting with `bridge`, and a non-empty target project.
Pending lane entries live in memory only in `BridgeInbox` in `control_endpoint.rs`.
An entry stays until the bridge acks it by id or the relay restarts, and a duplicate pending id is refused.
Phone inbound: `handle_message` in `rust/crates/app/src/relay.rs` accepts a phone message, logs `accepted id=... bytes=...`, then resolves it through `Control::resolve` in `rust/crates/inbound/src/control/engine.rs`.
The decision enum there is `Prompt`, `Unknown`, `Disabled`, `Run`, `Ask`, `Busy`, `Expired`, `Cancelled`, and `None`.
No forwarding decision exists today.
Spec 12 records that no phone path through ntfy to the bridge exists today, and that the relay phone-to-OpenCode path is unchanged.
Spec 15 records six request-carrier POST routes whose bare JSON is refused in version 2.
Adding this route makes seven, and both specs change during the build, not in this plan step.

## 3. Decisions to settle in the plan, with proposals

### D1. Method naming and dispatch

Proposal: the `method` string names one executor operation.
A method with no `hc.` prefix is a Herdr window command, run as `herdr-app do <method>` with the args object passed as one JSON argument.
A method starting with `hc.` is a herdr-core operation, dispatched by a hand-written adapter per subcommand.
Unknown methods are refused `400 invalid` before any program starts.
Method validation mirrors the bridge: non-empty, at most 64 characters, and no control characters.
The dispatch table in the new crate is the method surface.
A method joins the surface only with its adapter and tests, which is the fill-as-you-go rule.

### D2. First method set

First build serves read and proof methods only:

| method | executor call | answer data |
|---|---|---|
| `status` | `herdr-app status` | parsed stdout JSON, or `{"text": ...}` when stdout is not JSON |
| `ls` | `herdr-app ls` | parsed stdout JSON, or `{"text": ...}` |
| `hc.ls` | `hc ls` with args flags mapped by the adapter | parsed stdout JSON |
| `hc.get` | `hc get <target>` | parsed stdout JSON |
| `hc.read` | `hc read <target>` with optional lines | `{"text": ...}` from stdout |

Window mutation commands such as `space.new` or `pane.split` already fit the generic `do` form.
They join the surface when a caller needs them, with a test each, still with no policy added in the relay.
The token-authenticated bridge caller decides what to run.
The relay only refuses unknown methods and failed executions.

### D3. Phone addressing and target mapping

Proposal: forwarding triggers on the bridge project's own topic.
The phone message text starts with `herdr `, then the method, then optionally one JSON object as args.
`herdr status` forwards with empty args.
`herdr hc.read {"target":"review","lines":100}` forwards with that object as args.
Args that are not a JSON object are refused with the existing phone error publish path, and nothing is forwarded.
Target project is the accepted message's project entry canonical path, and target session is null.
That matches how lane envelopes already name a project with a null session.
Which project counts as the bridge project is the topic's own project entry, so no bridge path is stored in config.
If the bridge project folder is not yet a served topic, it is added through the existing topics operation.

### D4. How a bridge answer reaches the phone again

Proposal: the relay keeps a phone origin registry in memory, keyed by lane entry id.
Each forwarded phone entry registers its id, origin topic, and phone message id.
When a lane response arrives whose `reply` names a registered id, the relay publishes that response envelope body exactly as received to the origin topic, with the `oc-out` tag so inbound ignores it.
The registry entry is then cleared.
A response naming no registered id follows the existing delivery path unchanged.
Entries and registry records share lane semantics: both live in memory only and drop on relay restart.

### D5. Limits

Request body keeps the default control-route cap of 16 KiB.
Program output is captured in memory up to 256 KiB raw.
The serialized answer, data plus wrapper, must also stay under a 512 KiB limit checked before sending, because the bridge relay client refuses any relay answer over 1 MiB in total.
Larger output or an oversized serialized answer is a typed refusal rather than a truncation the caller cannot see.
Each executor call times out at 10 seconds by default.
A timeout kills the child and waits for it, then answers a typed error.
Long-running waits such as `hc wait` are not in the first method set.

### D6. Program discovery

Programs resolve by name through PATH: `herdr-app` and `hc`.
No absolute install path is written in tracked files or config.
Config override keys are out of the first build.
They are added only if the installed location is not on the relay process PATH on some supported platform.

## 4. The new crate: `rust/crates/herdr`

Modules:

- `lib.rs`: crate doc, module list, and the executor trait.
- `dispatch.rs`: the method table from D1 and D2, mapping a method and args to one program call.
- `runner.rs`: the production subprocess runner plus the fake runner seam for tests.
- `error.rs`: typed executor errors with kind and clipped message only.

Dependency direction: `app` depends on `herdr`, and `herdr` depends on `serde` and `serde_json` only.
Request and answer JSON types live in `control` next to `PromptRequest`, as `HerdrRequest { method, args }`.
The runner seam mirrors the transport seam pattern used elsewhere in this workspace.
Unit tests use the fake runner and never spawn a real Herdr program.
The production runner uses `std::process::Command` with an argv list and no shell.
On Windows it sets `CREATE_NO_WINDOW`, matching the native child spawn.
It never runs bare `herdr-app`, which opens the window.
Allowed `herdr-app` forms are only the `do`, `ls`, `status`, and `commands` subcommands.
Stdin is null, stdout and stderr are piped and capped, and a timeout kills and reaps the child.
`hc` errors arrive as JSON on stderr with a kind, message, and hint.
`herdr-app do` errors print an error object and exit 1.
Both map to one typed executor error.
Answer data is parsed stdout JSON when it parses, else `{"text": <stdout>}`.
Error text returned to the caller is clipped and never echoes args content.

## 5. The route: `POST /v1/herdr`

Files: `rust/crates/app/src/control_endpoint.rs`, `rust/crates/app/src/runner.rs`, and `rust/crates/control/src/types.rs`.
Add `HerdrRequest { method: String, args: serde_json::Value }` to control types, with args defaulting to an empty object.
Add `/v1/herdr` to both carrier lists in `control_endpoint.rs`, so the request wrapper is required and verified before parsing, and every handler answer is the response wrapper.
The route count in specs and tests moves from six carrier POST routes to seven.
Parse with the generic carrier path, not the lane envelope parser, because the call shape is `{method, args}`, not a bridge envelope.
Validate that method is a non-empty string and args is a JSON object.
Run the executor inline on the handler thread, which already runs under `spawn_blocking` per connection.
The runner loop constructs one executor at startup next to `BridgeInbox::new()` and injects it into the handler.
Success answers the response wrapper over `{"ok":true,"data":<executor data>}`.
Unknown method answers `400 invalid` with a fixed message.
Executor failure answers a typed error code with the clipped executor message inside the wrapper.
Logs carry the route outcome as counts and byte sizes only.
Method, args, program output, and result content never appear in a log line.

## 6. Phone forwarding in inbound handling

Hook point: `handle_message` in `rust/crates/app/src/relay.rs`, after accept filtering and processed recording, and before `Control::resolve` prompt routing.
The `/v1/bridge` handlers stay untouched, as requested.
Detection is a pure function over the accepted text and the project entry:

- Text must start with `herdr `.
- The next token is the method, up to the first space.
- The remainder, when present, must parse as one JSON object and becomes args.
- The project entry must be the bridge project entry for this topic, settled by D3 topic ownership.

On a match the relay builds one lane envelope.
Fields: `v` 1, fresh id of 16 lowercase hex generated in the relay, `kind` `request`, `bridge` `bridge:herdr`, target project from the project entry and session null, `action` `herdr`, args `{"method": ..., "args": ...}`, and `reply` null.
Exactly the envelope bytes are serialized once.
The inbox entry hash is then computed with the existing `compute_body_hash` helper, because the relay is the sender here.
The entry is queued through the existing `BridgeInbox::queue`, and the origin registry records id to topic and phone message id.
A duplicate id from the generator is regenerated once, then refused.
The phone receives one short ack publish on the origin topic with the `oc-out` tag.
Attachments on a forwarded message are refused through the existing command-attachment error path, because forwarding is text and JSON args only.
Forwarded messages are command-like, so the fixed prompt rate does not apply to them.
The return path from D4 is wired in the `ControlCall::Bridge` delivery handling in `runner.rs`.
Only a response whose reply id is in the phone origin registry takes the new publish path.
Every other lane delivery keeps today's behavior byte for byte.

## 7. Build phases for next session

Phase 1, crate skeleton:

- Add `crates/herdr` with the runner seam, fake runner, and error type.
- Add the D2 dispatch table and its unit tests.
- Add the crate to the workspace members in `rust/Cargo.toml`.

Phase 2, route:

- Add `HerdrRequest` to control types.
- Add `/v1/herdr` to both carrier lists and dispatch in `control_endpoint.rs`.
- Wire the executor in `runner.rs`.
- Tests: bare JSON refused on the new seventh route with a verified wrapper, wrong and malformed hash refused, unknown method refused with no spawn, fake-executor success wrapped and verified, executor failure wrapped, wrong method `405`.
- Update the carrier route tests and their counts from six to seven.

Phase 3, phone forwarding:

- Add the detection function and its unit tests in the inbound or app layer that owns it.
- Queue entries, register origins, ack, and the return publish from D4.
- Tests: forwarded entry shape and hash, args parse refusals, attachment refusal, non-bridge topic text starting with `herdr` still prompts normally, response for a registered id publishes to the origin topic and clears the registry, unregistered response delivery unchanged.
- Extend the e2e smoke tests with a fake bridge-shaped caller and a phone-shaped publish.

Phase 4, docs, gates, and live proof:

- Spec 12: add the `/v1/herdr` route section, replace the no-phone-path sentence, and record D3 and D4.
- Spec 15: carrier lists, the six-to-seven route counts, and the test list.
- Spec 00 and spec 01: crate list goes from twelve to thirteen, and the phone command list gains the `herdr` form.
- Phone manual: how to address the bridge from the phone, and that app queued or connection statuses are app-local state.
- Run workspace tests on Linux, fmt, and clippy with warnings denied.
- Run `npm run links` and `npm run secrets`, regenerate or mirror the site pages for every edited spec page.
- Live proof: one wrapped `POST /v1/herdr` status call, one phone `herdr` message on the bridge topic, one bridge poll, answer, and phone return publish.
- Reply on the bridge board naming this board's message 93 and bridge tile 128 when the build lands, or sooner if the shape needs correcting.

## 8. Risks and open points

- The bridge-side method naming is not visible from this repo.
D1 is a proposal to confirm against the bridge `bridge:herdr` call shape before Phase 1 freezes the dispatch table.
- Spec 12 currently states that no phone path to a bridge suffix exists.
Phase 3 amends that sentence deliberately, and open work 10.21 stays deferred as a separate command topic.
- The phone origin registry is memory only, like the inbox.
A relay restart between forward and answer loses the phone return path, and the bridge answer then follows today's delivery path.
- Generic `herdr-app do` pass-through means any window command the installed app exposes is reachable by the token holder.
That matches the executor-only request, and the token is the boundary.
Per-method adapters for `hc` keep its positional and flag forms explicit instead of inventing a generic argv mapping.
- Relay log discipline is unchanged: ids, counts, and byte sizes only, with no method, args, topic, or result content.
- The D4 phone return is the one exception to lane statements that the relay never delivers to a topic or the phone.
The bridge records the same exception in its spec 10 Herdr machinery subsection, and spec 12 records it during Phase 4.

## 9. Out of scope

- Any Herdr policy, layout, space, or terminal state held by the relay.
- A new listener, endpoint token, or Herdr daemon process owned by the relay.
- Settling the full Herdr terminal surface up front.
- A wake producer, and any change to `GET /v1/wake` staying empty.
- Publishing Herdr results to any topic other than the originating phone topic from D4.
