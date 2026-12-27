# 15-traffic-hashing.md - traffic-integrity hashing

## Header

- Status: implemented on the relay loopback control endpoint for the control-action JSON carriers, the bridge-lane request JSON and inbox items, prompt-attachment file verification and the outgoing bridge-lane response JSON including the inbox outer JSON. The lane request and inbox-item carriers released in 0.7.10 and the control-action carriers in 0.7.11 are live on 0.7.11; prompt-attachment verification and outgoing lane wrapping are live on 0.7.12. Version 2 requires the wrapper on incoming JSON and the object form on prompt files; bare forms are refused. The relay-to-OpenCode prompt JSON format is defined in section 6 (no hash on that hop). Version 2 is published in 0.7.13; the live binaries are the `b843feb` build.
- Target direction: all bridge traffic is hashed. Outgoing bridge-lane answers are hashed, prompt-attachment files always carry a digest, and incoming bridge JSON requires the wrapper; future bridge traffic surfaces use the same pin.
- Scope: the relay project's hashing spec: the BLAKE3 value, the JSON `bodyHash` carriers on the control endpoint, the helpers in `ntfy-relay-control`, in-memory storage, pinned vectors, tests and open relay work. `12-control-path.md` carries the route and OpenCode action fields; the bridge project's traffic-hashing spec carries the shared pin and the cross-project decisions.
- Related: `12-control-path.md`, `AGENT-NOTES-NTFY.md`, `docs/open-work.md`, `rust\crates\control\src\types.rs`, `rust\crates\app\src\control_endpoint.rs`, `rust\crates\app\src\runner.rs`.

## 1. Scope and position in the chain

- The relay control endpoint is loopback HTTP on `127.0.0.1` with an OS-assigned port and a per-process bearer token (`12-control-path.md`). Bridge JSON objects and control-action JSON cross this endpoint. Hashing runs inside the relay process on those JSON bytes; there is no new listener, no new HTTP header, no separate hasher process and no second config.
- The shared pin is settled in the bridge project's traffic-hashing spec: field `bodyHash`, unkeyed BLAKE3, value `blake3:` plus 64 lowercase hex characters, over the exact bytes as transferred, sender computes and receiver verifies before parsing, forwarding, delivery or queueing, and absent or wrong or malformed fails closed in version 2. This spec is the relay project's normative home for the implemented JSON carriers, helper functions, tests, vectors and relay-side open items. All hashing across the shared projects is in memory; no repository writes a hash file, config value or persisted digest.
- Hashing is in memory only. `compute_body_hash` and `verify_body_hash` operate on byte slices in memory; `split_carrier` reads the `body` JSON bytes from the request bytes in memory; `wrap_body_hash` hashes the response JSON string once in memory. `BridgeInboxEntry` keeps the stored JSON string and `body_hash` in `BridgeInbox` memory only. No key, no persisted digest and no hash file is written.
- Not hashed here: ntfy traffic (outbound turn text, files, asks and forms, MCP `send_file`, inbound phone commands, text and attachment downloads, and the front/edge byte tunnel); control routes outside the list in section 3; and the relay-to-OpenCode prompt JSON.
- The shared bridge traffic-hashing spec names future traffic outside this repository: peer inference requests and completion streams, peer administrative records, operational snapshots, and files a proxy reads or writes including one-shot result files.

## 2. Algorithm and value

- Algorithm: unkeyed BLAKE3. The workspace `rust\Cargo.toml` sets `blake3 = "1"`, locked at `1.8.9` in `rust\Cargo.lock`, and `ntfy-relay-control` is the only crate that uses it (`rust\crates\control\Cargo.toml`). No separate hashing crate or binary exists in the relay workspace; no shared code or crate exists across repositories, and sibling projects carry their own helpers and vectors.
- Field name: `bodyHash`. `BODY_HASH_PREFIX` is `blake3:`. `is_valid_body_hash` accepts only the prefix followed by 64 lowercase hex characters.
- Value shape: `blake3:` followed by 64 lowercase hex characters. A wrong algorithm prefix, wrong length, uppercase hex, non-hex characters or trailing characters is malformed.
- Bytes covered: the exact JSON bytes of the `body` member as sent. Incoming `split_carrier` reads the raw `body` JSON value before parsing it; outgoing `wrap_body_hash` hashes the exact response JSON string it emits and writes those bytes unchanged into the response JSON object. No escaped JSON string text and no re-serialized JSON is hashed.
- The wrapper is required in version 2. On incoming JSON, a top-level object with both `bodyHash` and `body` keys is the hashed form; a body without both keys is the bare form and is refused `400 invalid` with message `bodyHash required` before parsing, delivery or queueing.
  Exactly one of the two keys, a non-string `bodyHash`, a non-object `body`, or a missing value is malformed and refused `400 invalid` with message `malformed bodyHash carrier` before parsing, delivery or queueing.
  A present but malformed value is refused `400 invalid` with message `bodyHash must be blake3: plus 64 lowercase hex characters`; a valid-format wrong hash is refused `400 invalid` with message `bodyHash mismatch`.
  Refusal JSON never echoes body bytes or the received hash, and logs carry ids and counts only.
- The hash detects corruption, truncation, stale or wrong-payload delivery and accidental modification. It is not authentication or a keyed MAC: the endpoint bearer token authenticates the control endpoint, and keying per transfer is not built.

## 3. Built carriers on the control endpoint

- Carrier route lists live in `control_endpoint.rs`: `CARRIER_POST_ROUTES = ["/v1/prompt", "/v1/reply", "/v1/wake/ack", "/v1/bridge/ack"]` accept the request wrapper and `CARRIER_GET_ROUTES = ["/v1/sessions", "/v1/stats", "/v1/wake"]` carry no JSON request body. `RESPONSE_CARRIER_POST_ROUTES` adds `"/v1/bridge"` and `"/v1/bridge/reply"` and `RESPONSE_CARRIER_GET_ROUTES` adds `"/v1/bridge/inbox"` to those lists; every handler answer on a response-carrier pair is wrapped by `wrap_body_hash`. All routes use the existing endpoint bearer token, one request per connection, an 8 KiB header cap and a 16 KiB body cap on other routes; the three `/v1/bridge` POST routes use a 1 MiB per-route body cap. The hash fields change neither route caps nor status codes.
- Control-action requests: `POST /v1/prompt`, `POST /v1/reply`, `POST /v1/wake/ack` and `POST /v1/bridge/ack` require a JSON object `{"bodyHash":"blake3:<64 hex>","body":{...request JSON...}}`; a bare request object is refused `400 invalid` with `bodyHash required`. `request_carrier` and `split_carrier` verify the hash over the exact `body` JSON bytes before the route parses the request. A carrier refusal from `request_carrier` is itself returned as the response JSON object with `bodyHash` and `body` containing `ok:false` and the error JSON.
- Control-action responses: every answer produced by the route handler on those four POST routes and on `GET /v1/sessions`, `GET /v1/stats` and `GET /v1/wake` is `{"bodyHash":"blake3:<64 hex>","body":<response JSON>}`. `wrap_body_hash` computes the digest over the exact response JSON bytes it emits once and preserves the status code; `body` contains `ok:true` and `data`, or `ok:false` and `error`. A `GET` carrier route carries no JSON request body. A refusal produced before routing, such as a bearer or framing refusal, and a wrong method on a carrier path stay bare JSON.
- Prompt-attachment files: `POST /v1/prompt` `files` entries are a JSON object `{"path":"<host path>","bodyHash":"blake3:<64 hex>"}` with both keys required; `PromptRequest.files` is `Vec<PromptFileInput>` in `types.rs`. The handler checks each path is a regular file; it validates the digest value form, reads the file once in full in memory and verifies the digest over the exact file bytes before delivery or queueing. A malformed digest is `400 invalid` with `file bodyHash must be blake3: plus 64 lowercase hex characters`; a wrong digest is `400 invalid` with `file bodyHash mismatch`; an entry missing a key, including a bare path string, fails the request body parse as `400 invalid`. The relay mints and returns no file hash, writes no hash file, and forwards only the path and name to the OpenCode adapter. The outer request `bodyHash` and each file `bodyHash` are independent.
- Bridge-lane requests: `POST /v1/bridge` (bridge-to-agent) and `POST /v1/bridge/reply` (agent-to-bridge) call `parse_bridge_carrier`. The input is the JSON object `{"bodyHash":"blake3:<64 hex>","body":{...bridge JSON object...}}`; a bare bridge JSON object is refused `400 invalid` with `bodyHash required`. `split_carrier` verifies the hash before `parse_bridge_envelope` parses the bridge fields. `parse_bridge_carrier` keeps the exact `body` JSON text in `ParsedBridge.body` and the sender hash in `ParsedBridge.body_hash`. The bridge passes `bodyHash` top level and untouched, never inside `args`.
- Bridge relay control client: wraps the lane and control-action request JSON and verifies any response JSON carrying `bodyHash` before parsing; it passed its live carrier check 12/12 on 0.7.11, and it already verifies a wrapped inbox outer response.
- Bridge delivery and inbox: `POST /v1/bridge` passes `ParsedBridge.body` unchanged as the prompt text through `control_prompt` in `runner.rs`, without re-serialization.
  `POST /v1/bridge/reply` stores `BridgeInboxEntry { envelope, body, body_hash }` in `BridgeInbox` memory only; the inbox drops on ack, duplicate pending id is `409`, there is no expiry timer, and relay restart drops pending entries.
  `GET /v1/bridge/inbox` builds the bare outer JSON `{"ok":true,"data":{"inbox":[...]}}` in `bridge_inbox_response`, inserting each stored item as a JSON object `{"bodyHash":"<stored hash>","body":<stored body JSON>}`. The dispatch wraps that outer JSON in the response carrier, so the response JSON sent is `{"bodyHash":"blake3:<64 hex>","body":<outer JSON>}` hashed over the exact outer bytes; entries inside keep their stored form unchanged.
- Bridge-lane responses: every handler answer on `POST /v1/bridge` and `POST /v1/bridge/reply` is `{"bodyHash":"blake3:<64 hex>","body":<response JSON>}` hashed over the exact emitted bytes, with the success body `{"ok":true,"data":{"id":"<bridge JSON object id>"}}` and handler errors inside `body` as `ok:false`. These two pairs are in `RESPONSE_CARRIER_POST_ROUTES` but not in `CARRIER_POST_ROUTES`: their requests keep `parse_bridge_carrier` parsing. `POST /v1/bridge/ack` is in both lists, so its request JSON and response JSON use the control-action carrier above.
- Other control routes: `/v1/topics`, `/v1/topics/add`, `/v1/topics/remove`, `/v1/status`, `/v1/stop` and `/v1/mode/plan` take and return bare JSON with no `bodyHash`. Unknown paths are `404`; wrong methods are `405`; server refusals before the handler, such as bearer, framing and busy responses, are bare JSON.
- Logs: `control bridge queued id=<id>` and `control bridge ack id=<id>` carry the bridge JSON object id; the shared control prompt log line carries session, created and file count only. No JSON body, received hash, file content or topic name is logged.

## 4. Helpers, limits and memory

- `rust\crates\control\src\types.rs` exports `BODY_HASH_PREFIX`, `compute_body_hash(&[u8]) -> String`, `is_valid_body_hash(&str) -> bool` and `verify_body_hash(&[u8], &str) -> bool`. `compute_body_hash` calls `blake3::hash(bytes).to_hex()`; `verify_body_hash` checks the value shape and compares the computed value.
- `rust\crates\app\src\control_endpoint.rs` uses those helpers in `split_carrier`, `request_carrier`, `parse_bridge_carrier`, `wrap_body_hash`, `CarrierProbe`, `ParsedBridge`, `BridgeInboxEntry` and `bridge_inbox_response`. There is no streaming hasher helper in the relay crate: production paths hash buffered JSON request or response bytes up to the route cap.
- No hash is persisted. The relay does not write a hash file, does not store a digest in config, state, journal or logs, and keeps inbox hashes only in `BridgeInbox` memory. Prompt-attachment verification reads each hashed file once in full into memory for the BLAKE3 computation (`std::fs::read` in the prompt handler) and writes no hash file or persistent digest.

## 5. Vectors and tests

The shared unkeyed vectors are pinned in `body_hash_matches_the_shared_vectors` in `rust\crates\control\src\types.rs`; the exact bodies live in that Rust test. The five rows below are the shared set. The combined ten-input vector package is closed: these five shared vectors plus two file-tile surface vectors and three loopback HTTP surface vectors from sibling projects. Those five surface vectors are not relay tests and are not restated here; the relay's own tests compute digests over request JSON and inbox items inline.

| name | input bytes | length | digest |
|---|---|---|---|
| empty | empty | 0 | blake3:af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262 |
| short | ASCII `foton bridge` | 12 | blake3:0a534f79752a022900660b747bbf5d460f0edc0a7f89644ae5620fcaf74d41e5 |
| tile | the 145-byte tile, LF, trailing LF | 145 | blake3:9dfa9ebd599518cf6e28512836d4da6f57a04542d24d4a0e75c34e169c331b31 |
| envelope | the 179-byte envelope, compact, no trailing newline | 179 | blake3:3d783645fe19b85c229bf7d4798213ec3aaab40062804ca9611badac87d4ce49 |
| unicode | UTF-8 bytes `63 61 66 c3 a9` | 5 | blake3:e4e52b2a0ab9d8584bf4b913af316d96865f92f305b17a0d50b6677bd9ec71c0 |

Shared tile, 145 bytes: these lines joined by LF, ending with LF after `Body line two.`

```
---
id: 77
title: Vector tile
status: messages
priority: medium
class: standard
created: 2026-12-14T00:00:00Z
---

Body line one.
Body line two.
```

Shared envelope, 179 bytes, one line with no trailing newline:

```
{"v":1,"id":"0123456789abcdef","kind":"request","bridge":"bridge:kanban","target":{"project":"proj-a","session":null},"action":"read_board","args":{"board":"proj-a"},"reply":null}
```

The `control` tests `body_hash_matches_the_shared_vectors` and `body_hash_format_is_checked` cover the five digests, tamper rejection and malformed values.
The `app` tests in `control_endpoint.rs` and `runner.rs` cover the JSON carriers: `a_wrapper_carrier_verifies_before_the_envelope_is_parsed` checks exact `body` JSON bytes, stored hash, wrong hash, malformed hash, a lone key and a refused bare bridge body; `the_inbox_response_returns_stored_bytes_and_hash_unchanged` checks verbatim inbox items;
`a_control_request_carrier_verifies_before_the_route_parses`, `a_carrier_answer_wraps_the_exact_serialized_bytes`, `carrier_routes_are_the_fixed_pairs` and `carrier_routes_take_wrapped_requests_and_answer_wrapped` cover the control-action request and response JSON carriers; `lane_routes_answer_wrapped_and_the_inbox_outer_is_wrapped` covers the wrapped lane answers, the wrapped handler error and the wrapped inbox outer JSON with verbatim entries; `bare_json_is_refused_on_all_six_carrier_post_routes` covers the verified refusal wrapper on every carrier POST route; `prompt_files_verify_a_supplied_hash_before_delivery` covers a verified hashed file, a refused bare path, and malformed, mismatching, incomplete and missing file refusals before delivery; `bridge_queue_inbox_and_ack_round_trip` covers the inbox round trip with stored hashes. The `control` test `a_prompt_file_entry_is_a_hashed_object_only` covers the object `files` entry and refused bare and incomplete entries.

Verification checklist:

- A bare JSON object is refused `400 invalid` with `bodyHash required` on all six carrier POST routes, in a verified response wrapper; the JSON object with correct `bodyHash` is accepted; a wrong valid-format hash and a malformed carrier both return `400 invalid` before parse or action; a lone `bodyHash` or `body` key fails closed.
- Every answer on the four carrier POST routes and three carrier GET routes is JSON `{"bodyHash":"blake3:<64 hex>","body":<response JSON>}`; the `bodyHash` verifies over the exact bytes of the `body` JSON text; error answers are inside `body`; pre-routing refusals and wrong methods stay bare JSON.
- A bridge-lane request with a hash verifies before envelope parsing; the exact `body` JSON bytes reach OpenCode prompt text unchanged and come back unchanged in the inbox; an inbox item is the stored JSON object with the same `bodyHash`; the outer inbox JSON response is wrapped and verifies over its exact bytes.
- A prompt file `bodyHash` verifies over the exact file bytes before delivery, a bare path string fails the body parse, and a malformed, mismatching, incomplete or missing file entry is `400 invalid` with no delivery; no file hash is minted, returned or forwarded to the OpenCode adapter.
- The five shared vectors match; tampered bytes fail; malformed hash values fail; no hash file or persisted digest exists.
- No `bodyHash` field appears on ntfy traffic, the relay-to-OpenCode prompt JSON or routes outside the carrier lists.

## 6. Open items

- Requiring digests on incoming JSON (built, version 2): lane requests on `POST /v1/bridge` and `POST /v1/bridge/reply` and the four control-action POST requests require the `bodyHash` wrapper and verify the hash over the exact `body` bytes; bare JSON is refused `400 invalid` with `bodyHash required` in a verified wrapper (section 3). Prompt files require the object form with a per-file `bodyHash`, verified before delivery; a bare path string fails the body parse. Outgoing answers are always wrapped. The bridge prompt caller reads each attachment once in full in memory, always supplies the per-file digest in object form, and stops before contacting the relay when an attachment is unreadable.
- Relay-to-OpenCode prompt JSON format (defined, no hash): `rust\crates\opencode\src\api.rs` serializes `PromptBody { text, delivery, files, skills }` once to JSON for `POST /api/session/{session}/prompt`; file attachments are `PromptFile { uri, name }`. The JSON carries no `bodyHash` field, wrapper or head field, and no verification step exists on this hop: the receiving session API defines that body format and checks nothing custom, so a digest here would have no verifier, and the loopback binding of the session API is the integrity boundary. Absent acceptance does not apply because no hash form is defined. Bridge JSON delivered through `/v1/bridge` is placed unchanged in `text`, byte-exact and hashed bridge to relay; prompt-attachment file digests stay relay-side pre-delivery checks (section 3) and are forwarded nowhere. A serialization or transport failure on this hop is an internal error, logged with ids, counts and byte sizes only.
- Phone and ntfy traffic, and other local traffic: outbound turn text, files, asks and forms to ntfy; MCP `send_file` uploads; inbound phone commands, text and attachments downloaded from ntfy; the front/edge byte tunnel; and control routes outside section 3 carry no `bodyHash`. The shared bridge hashing spec excludes ntfy traffic. Other traffic named in the shared bridge traffic-hashing spec is separate work outside this repository.
- Streaming, keying and carried content hash: no streaming hash path exists on the control endpoint; request JSON is buffered to the route cap and response JSON is serialized once in memory.
  The shared decisions currently record that keying per hop is parked as a far goal behind the cross-repository build-out, and that when keying is taken up its scope may be limited to cross-boundary, web, outgoing ntfy and incoming ntfy traffic only; the stream chunk and trailer format is deferred to the peer inference stream path, and file attachment hashing is deferred in the shared spec.
  Outgoing lane answers and prompt-file digests are built above, and incoming digests are required in version 2. One-shot result files the bridge writes are not built. A carried content hash separate from `bodyHash` has no relay handling and no field name. No separate hasher process, key or persisted digest exists.
