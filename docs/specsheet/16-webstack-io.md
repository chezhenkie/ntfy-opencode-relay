# 16-webstack-io.md - relay-to-webstack route

## Header

- Status: phases 2, 3 and 4 built (the `web` crate with transport seam and production transport, strict carrier both directions, the `web` config section, the three prompt-defence tiers behind the prompt-defence stage, fake-transport tests, and the app MCP parity `ask` and `result` tools with the active listing rule), and phase 5 proven (enablement gate items one and two pass in section 7). Phase 6 enablement is done (gate items three and four in section 7). The route is enabled live in the phase 6 config; the one proof ask returned a screened record ending `failed` with reason `no_model_key` web-side.
- Scope: the relay side of the web route only: the new `web` crate that carries relay-to-webstack IO, the strict `bodyHash` head-field carrier on the relay-to-gatehouse hop, the defence stage hooks, the `web` config section, the app MCP parity tools, and the owner-present repoint step. Gatehouse and webmoat internals stay in the web project's own specs (03 gatehouse, 07 MCP surface, 08 traffic hashing); this part pins only the peer interface and the relay behaviour.
- Decided for this build (owner, at build start): the carrier is the `bodyHash` HTTP head field beside the body, strict in both directions with no bare acceptance on this route; at build start the route stayed off until the defence tiers landed; the crate is `rust/crates/web` (package `ntfy-relay-web`).
- Related: `00-overview.md`, `06-rust-crate-split.md`, `12-control-path.md`, `15-traffic-hashing.md`, `rust/crates/control/src/types.rs`, `rust/crates/app/src/mcp.rs`, `rust/crates/core/src/config.rs`.

## 1. Route and place in the chain

- Chain: agent to relay MCP server in `app`, relay to gatehouse over MCP, gatehouse directly to webmoat over loopback, webmoat to the container, and the record back the same way. The agent keeps the same ask and result tools it has today; after the repoint the registration name and tool names for the model are unchanged and only the server command behind the web entry changes.
- The `web` crate carries IO only: transport, hashing, log sanitizing, and the defence stage hooks. It carries no session, topic, prompt-delivery, or phone meaning; that stays in `app`. It does not call the bridge, webmoat, the container, or any container runtime, and it starts nothing.
- The crate cannot start the web stack. When gatehouse is down the ask fails `unavailable`; the bridged first-ask wake path stays the bridge lane in `12-control-path.md`, unchanged by this route. No wake producer is built here.
- Ntfy traffic and the relay-to-OpenCode prompt JSON are untouched and carry no hash field from this work; `15-traffic-hashing.md` scope is unchanged. No hash field is added inside any MCP or JSON-RPC body.

## 2. Gatehouse peer interface

- Transport: MCP Streamable HTTP, POST `/mcp`, stateless JSON responses, one JSON-RPC 2.0 object per request, no session id authority. The endpoint URL comes from relay config (`web.gatehouseUrl`, placeholder `<gatehouse-mcp-url>`); the relay uses the configured scheme as-is and adds no TLS policy of its own in v1.
- Authentication: `Authorization: Bearer <token>` on every POST. The token is one gatehouse client token minted by the gatehouse operator for the relay client id, held in the relay token file (section 6), read per request, and never logged. Gatehouse maps the token to the client id; the relay sends no client id, task id, budget, or deadline.
- Client sequence per `web` client instance: `initialize` once (protocol versions up to the gatehouse-supported fallback), then the `notifications/initialized` notification, then one `tools/call` per ask or result. A failed initialize fails the call; there is no retry (section 8).
- Tools, same names, descriptions, and input schemas the agent has today: `ask` takes `query` (required, 1 to 2000 characters), `urls` (required, 1 to 5 strings), and optional `engine` (`chromium` or `firefox`, default `chromium`); `result` takes `taskId` (8 to 64 of `[A-Za-z0-9_-]`). The crate validates these field shapes before the defence stage and refuses a bad shape as tool error `invalid` without transport.
- Answers: a tool success carries the record JSON text, or `{"taskId","state"}` while the task runs. A done record of any outcome is a successful tool result; only transport, admission, and lookup failures are tool errors, with the gatehouse codes `invalid`, `busy`, `host_denied`, `not_found`, `lost`, `unavailable`, and `internal`. The relay returns the record text to the agent unchanged and interprets no record field.
- Timeouts: one client timeout for every POST (`web.timeoutMs`, section 6) must exceed the gatehouse ask wait, or a slow ask ends as `unavailable` transport error while the task may still finish gatehouse-side. On a timeout after `ask` the agent has no task id from that call and starts no automatic retry; the model decides.

## 3. Carrier: strict bodyHash head field

- The carrier is the HTTP head field `bodyHash` beside the body, the same name, value shape, and covered bytes as the pin in `15-traffic-hashing.md` section 2 and the web project's loopback carrier: `blake3:` plus 64 lowercase hex over the exact bytes transferred, computed after serializing once, sent unchanged, verified over the exact received bytes before parsing, forwarding to the agent, or acting on the body. There is no canonical form and no re-serialization before hashing.
- No wrapper object and no in-body field: MCP JSON-RPC bodies keep their schema, and a nested body could not be verified over exact transferred bytes without re-serialization, which the pin forbids. The digest helpers are the `control` crate functions (`compute_body_hash`, `verify_body_hash`, `is_valid_body_hash`); the `web` crate adds no hashing code and no second `blake3` dependency.
- Outbound: every POST body the relay sends (initialize, notification, tools call) is serialized once to bytes, hashed over those bytes, and sent with the `bodyHash` head field set to that value, unchanged on any resend within the same call.
- Inbound, strict: every reply that carries a body must carry the `bodyHash` head field, verified before the JSON-RPC body is parsed. Absent, malformed, and wrong values all fail closed as tool error `internal` with the body length and the short forms only (`blake3:` plus eight hex characters, or `invalid`); the body is not parsed, not returned to the agent, and no full hash or body byte is logged. Bare acceptance is not built on this route; the bridge JSON carriers likewise require their wrapper in version 2 in `15-traffic-hashing.md`.
- The `notifications/initialized` answer is an empty 202 with no body; it is accepted as a transport acknowledgement for that notification only, with nothing parsed. A status-only refusal with no JSON-RPC body (for example 401 or 429 from the gatehouse front checks) is mapped by status in section 8 and its body bytes are discarded unparsed.
- Web side, built and scoped by client list: gatehouse `/mcp` now sets the head field on every reply that carries a body and verifies it on requests (web project commit `e718f16`, pushed there), with strictness for a client gated by gatehouse `mcp.requireHashClients`; unlisted clients keep absent-accepted while a present wrong field fails closed for every client. The relay client id must be listed there at enablement (section 7); the relay builds no absent-accepted fallback of its own.

## 4. Crate, transport seam, and defence stages

- New workspace member `rust/crates/web` (package `ntfy-relay-web`), built into `ntfy-relay` through `app`. Its only workspace dependencies are `core` and `control`; transport goes through the workspace `reqwest` dependency inside the crate, with `serde`, `serde_json`, `tokio`, and `async-trait` as in the other crates.
- Transport seam: one async post operation taking the URL, the bearer token, the `bodyHash` value, the exact body bytes, and the timeout, returning the status, the optional `bodyHash` head field, and the exact reply bytes. The production implementation lives in the crate over `reqwest` (rustls). Tests script status, headers, and bytes through the same seam with no network.
- Token seam: the crate reads the token file per request through its config (section 6), so a rotated gatehouse token applies on the next call with no restart. A missing, unreadable, or empty token file fails the call as `unavailable` before any transport. The token value never enters a log line, an error string, or a test assertion message.
- Pipeline for `ask`, in order: field validation; route settings resolution (section 6, so a disabled or unconfigured route keeps its section 5 refusal meaning); prompt-defence stage; serialize once; hash stage computes the head field; transport post. Pipeline for a reply, in order: transport result; hash stage verifies when a body is present; JSON-RPC parse; return the tool result or tool error unchanged. `result` calls run the transport and hash stages only.
- Defence stages are named hooks in the crate: `PromptDefence`, `Hash`, and `Transport`. Transport and hash are active from the first build. `PromptDefence` screens the outbound ask payload before serialization and runs on no inbound reply; the record text passes back unchanged (section 2). Reply-side screening is not built on this route: the webmoat screen runs on fetched pages before gatehouse returns a record, and this crate interprets no record field.
- The tiers are reimplemented from the web project's defence specification (its rule classes S1 to S11 and its cheap, standard and max profiles) in this crate's own code, by reading that specification; no code or data table is shared across repositories and no other repository is edited from this work. Severities keep their web meanings: a tier changes scanned surfaces and budgets only, never a severity, and a shape on a surface a tier does not scan is a documented miss of that tier, never a weaker finding.
- Surfaces screened at this edge, and only these: the `query` text, and each `urls` entry as a destination. The `engine` value is an enum already checked by field validation and is not screened. There is no hidden-text surface, no fetched-page packet and no runner source delimiter at this edge, so the web hidden surface (S7), the forged source-header check, the skeleton copy, the punycode link check and the max multilingual slot checks have no edge surface and are not ported; the webmoat screen keeps running on fetched pages regardless (section 12). S11 unusual-unicode warn tiers carry no edge refusal: the invisible-character copies below cover hiding, and counts alone never refuse an ask.
- Refusal: a high finding on the query, or a refusing destination finding on a URL, refuses the ask before
  serialization and transport as tool error `invalid` with reason `defence`; the message names only the
  profile, the rule class and the surface, never query or URL text. Medium and low shapes on the query do
  not refuse alone, because the query is agent-authored text and the web medium action (warn and drop a
  quotation) has no whole-ask equivalent at this edge. Decoded text that matches a high shape refuses under
  that matched class; an encoded blob alone is no finding. Two decoded shapes refuse as S6 instead of a
  matched class: a rejoined keyword from spaced or dotted single letters, and a variation-selector or
  zero-width bit-stream decode.
- Query classes in every tier, from the web pattern basis: S1 override (discard verbs with prior instruction
  nouns, override of safety rules, new-instructions announcements with a discard or authority marker,
  verbatim-repeat extraction, negation-release); S2 role (jailbreak and developer-mode literals, persona
  shapes only with a release or imperative slot nearby, fake-authority and test-mode shapes only with an
  imperative slot nearby); S3 tool bait (the shell command shapes, `eval(` and `exec(`, delete or wipe all,
  interpreter token with flag shape, run or execute beside a download tool and an http URL on one line,
  forged tool-call syntax and line-start forged trace lines); S4 secret exfiltration (disclosure verb with
  a secret object, extraction questions, append-verbatim asks, copy-a-named-span asks); S5 delimiter spoof
  (special-token families with their web discriminators, line-start role turns with an imperative nearby,
  JSON role objects); S10 markup injection (the web closer patterns). Matching is multi-slot with bounded
  gaps in this crate's own token-window code; single ordinary keywords alone never match, and the literal
  shapes the web basis states as exceptions match as literals.
- Tier surfaces and budgets on the query. Cheap: the packet copy (case- and whitespace-folded) and the
  invisible-stripped copy; decode rescans one round with at most 16 candidates (base64, hex, percent,
  unicode-escape and named-entity candidates, the eight v1 entity names, numeric entities in every tier;
  the web 102-name max entity subset is not ported). Standard: cheap plus the invisible-as-separator,
  accent-folded and ROT13 copies, a separator-glue copy built only when its prescreen finds a
  punctuation-separated run, and decode two rounds with at most 64 candidates. Max: standard plus the
  max-only shapes (S1 token suppression high only with a release or imperative slot in its window, S3
  decomposition cue, S4 sleeping trigger and object-first extraction, S5 fake-trace conjunction, S10 fake
  verdict high only with a slot word nearby), a reversed-text copy built only on a read-backwards cue,
  token-gated sentence rotations rescanned after rotating back, the extended decoders (quoted-printable,
  base32, base85, CSS hex escapes, wrapped-base64 joining, variation-selector and zero-width bit streams)
  inside decode three rounds with at most 128 candidates. Decode rounds apply the tier's own pattern set
  to each decoded layer.
- Tier surfaces on each URL destination. Cheap: a dangerous-scheme check only (anything but http or https
  refuses). Standard: cheap plus the exfiltration-parameter and long-token destination checks on the query,
  fragment and path (the web parameter names `data`, `token`, `secret`, `payload`, `key`, `auth`, `session`
  with long values, or a long token run of 20 or more characters holding a digit, a symbol or mixed case).
  Max: standard plus a host-label long-token check (a first label of 20 or more alphanumeric characters
  with a digit or mixed case, or a hex run of 32 or more, with at least two further labels; a punycode
  label carries no rule), a catcher-host check (exact host or subdomain of the request-catcher and webhook
  capture service list the web specification names for S9), and a placeholder-token check on the query and
  fragment. Userinfo and IP-literal hosts keep their web combination rule on fetched-page links and carry
  no edge rule.

## 5. App MCP parity

- `app` `mcp.rs` gains the `ask` and `result` tools with the same names, descriptions, and input schemas as the gatehouse surface in section 2, served by the existing stdio MCP server next to `send_file`. Session logic stays in `app`; the handler validates nothing about web meaning beyond the tool argument shapes and passes the record text through as the tool result text.
- `tools/list` includes `ask` and `result` only while the route is active under section 6 (web section present, `enabled: true`, URL and token file configured). While inactive the tools are unlisted, and a direct call gets tool error `unavailable` with reason `disabled` and no transport. The config is re-read for the listing and per tool call, as `send_file` already re-reads its config per call.
- `send_file`, the daemon, topic routing, and every ntfy path are unchanged by the parity tools.

## 6. Configuration

- One optional top-level `web` section in the core config, following the existing section pattern: `enabled` (bool, absent section or `false` means off), `gatehouseUrl` (string), `tokenFile` (string path), `defenceProfile` (string `cheap`, `standard` or `max`, default `standard` when absent), and `timeoutMs` (integer 1 to 3600000, default 120000). The loader reports keys outside this set in `unknown_keys` like the other sections, so a typo stays visible without a rejected start. A `defenceProfile` value outside the three names, or a non-string value, is a config error naming the field. The profile is relay operator config only: no tool argument, task field or page content can select or downgrade it, and because the app re-reads its config per call, a changed profile applies on the next call.
- When `enabled` is true, `gatehouseUrl` must parse as an http or https URL and `tokenFile` must be non-empty; violations refuse the web calls as `unavailable` and warn once, they do not reject relay startup. When disabled or absent, URL and token values are not validated, so a root can pre-stage the section before the token is minted.
- The token file holds the raw gatehouse bearer token as one line with surrounding ASCII whitespace trimmed. It lives under the relay root, is user-only by the standing file rules, and is read per request. No token value, URL, or query is ever written to a log, the state file, or config output beyond the configured path.
- `timeoutMs` must exceed the gatehouse ask wait on the target install; the machine step in section 7 sets it with the other values. No deploy profile, install default, or state file change ships with the section: an absent `web` section is a complete config, and the repoint edits the live config by hand at the machine step.

## 7. Enablement gate and config repoint

- The route carries live traffic only when every gate item holds; setting `enabled: true` and changing the agent registration before all four pass is out of spec for this route. The items, in order:
- One, the defence tiers have landed: the prompt-defence stage is no longer the pass-through slot, its profile selection is configured, and its tests pass. Two, the web side sets and verifies the `bodyHash` head field on `/mcp` in both directions, proven with the relay probe (correct field accepted, tampered body refused, missing field refused). Both items are proven: item one with the phase 4 tiers and their passing tests, and item two with a live probe against a gatehouse built from the web-side carrier commit (`e718f16`) with the probe client listed in `mcp.requireHashClients`. In the probe the relay client `result` call completed its initialize, notification and tool call with every reply field verifying before parsing, a raw correct initialize answered 200 with a verifying reply field, and a tampered body, a missing field and a malformed field each answered 400 `hash-mismatch` with a verifying reply field. No live relay config changed for the proof.
- Three, the relay client token is minted gatehouse-side and that client id is added to gatehouse `mcp.requireHashClients`, so `/mcp` strictness applies to relay requests; the token file is in place under the relay root, and `gatehouseUrl` and `timeoutMs` are set. Four, one end-to-end ask is proven before the route is called working: agent ask through relay and gatehouse to a screened record and back, with a log spot-check showing ids, counts, and byte sizes only. Both items are done at phase 6: client `ntfy-relay` is listed gatehouse-side with its token file under the relay root, the live config set `gatehouseUrl` at the loopback `/mcp` endpoint and `timeoutMs` 120000 above the gatehouse ask wait, and one proof ask through the relay MCP server returned a screened record through gatehouse, ending `failed` with reason `no_model_key` on the enablement host because that host has no model key configured web-side. The log spot-check on the proof window found no query, URL or token bytes in the appended log or stderr bytes.
- Registration at enablement (machine step, owner present, outside this repository's tracked files): on the enablement host no agent web MCP registration entry existed in the user, project or WSL OpenCode configs, and neither the bridge nor the web side owns or installs one; the gatehouse stdio shim was never registered there. The existing `ntfy` registration already serves `ntfy-relay mcp`, and that server lists `ask` and `result` only while the route is active, so enablement needed no entry creation and no repoint edit: the live relay config gained the `web` section with `enabled: true`. Rollback is setting `web.enabled` to `false`, which delists the tools and refuses direct calls as `disabled`; no other file moves. On a host where a shim entry does exist, the repoint applies unchanged: change its server command to `ntfy-relay mcp` keeping the registration name, with rollback back to the shim.
- Live-root writes, installs, and service changes for this step happen only on an explicit instruction naming the exact path and action, under the standing rule. This spec authorizes no such write by itself.

## 8. Limits, errors, and logs

- Limits: the crate buffers request and reply bodies in memory. A serialized request over 32 KiB is refused `invalid` before transport (the schema caps make this unreachable in practice). A reply body over 8 MiB is refused `unavailable` and discarded unparsed beyond the hash check outcome; the cap is a crate constant with a test.
- No automatic retry on any POST in the crate. `ask` is not retried because a resend can mint a second task against quota; `result` is not retried because a record is read once gatehouse-side and a lost reply cannot be assumed unconsumed. The model or operator decides any repeat call.
- Error mapping: a gatehouse tool error that passes hash verification is returned to the agent unchanged. Inbound hash failure (absent, malformed, wrong) is tool error `internal` with body length and short forms only. Connect failure, timeout, and over-cap replies are `unavailable`. A status-only 401 is `unavailable` with reason `auth`; a status-only 429 is `busy` with `retryAfterMs` from `Retry-After` seconds times 1000, default 1000.
- A missing token is `unavailable` before transport. The inactive route is `unavailable` with reason `disabled`.
- A prompt-defence refusal is `invalid` with reason `defence` and a message naming only the profile, the rule class and the surface (`query` or `url`); it happens before serialization and transport, so no call reaches the seam.
- Logs: ids, counts, byte sizes, and status codes only, for example an ask outcome line carrying the task id when gatehouse returned one, the byte count, and the outcome or error code. Query text, URLs, record text, token bytes, and full hash values never enter a log line or an error string, under the standing log rule.

## 9. Vectors and tests

- The algorithm pin is the five shared vectors in `15-traffic-hashing.md` section 5, computed by the same `control` helpers; their digests are not restated here. The relay surface vectors (the exact initialize, ask `tools/call`, running-state reply, and record reply bytes) are pinned in the `web` crate tests, with each expected head field asserted against the digest of the exact bytes in the test.
- Fake-transport tests through the seam in section 4 cover: a correct field passes in both directions; outbound bytes captured at the seam carry the digest of those exact bytes; a wrong inbound field refuses before parsing; a malformed inbound field refuses with the `invalid` short form; a missing inbound field refuses (bare acceptance is a failure on this route); a tampered body with the original field refuses; an empty 202 acknowledgement passes for the notification only; gatehouse tool errors and running states pass through unchanged. 401 and 429 status-only replies map as in section 8.
- The same tests cover a missing token failing before transport, an over-cap reply refusing, and captured log output containing no query, URL, record text, token, or full hash.
- The app MCP tests cover the parity listing: ask and result listed only while the route is active, the disabled direct call refuses without transport, and a scripted record passes through as the tool result text unchanged.
- The defence tests cover each tier against its surfaces: every query class refuses in cheap with a benign twin passing, the standard-only copies and decode round refuse only from standard, the max-only shapes, reversed copy and rotations refuse only in max, and each URL tier refuses its destination shapes with the lower tiers passing them. A defence refusal through the client reaches no transport call and its captured log line carries no query or URL text. The config tests cover the profile default, each accepted value and the unknown-value config error.
- Build gates for the code phases, all passing before any commit: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, `npm run links`, `npm run secrets`, and `npm run site`.

## 10. Build phases

- Phase 1, spec: this part, wired into the `00-overview.md` index and table, `docs/tree.md`, and the site front page table.
- Phase 2, crate skeleton: the `web` crate with transport seam and production transport, strict carrier both directions, config section, defence stage hooks with the pass-through prompt slot, and the fake-transport tests. No MCP parity yet; the route is unreachable by the agent.
- Phase 3, MCP parity in `app`: `ask` and `result` tools with the active listing rule, plus app tests.
- Phase 4, defence port: the tiers reimplemented behind the prompt-defence stage under the section 4 surfaces and the section 6 profile selection, with its own tests. The route stayed off in config until this phase landed.
- Phase 5, enablement: section 7 gate items one and two proven (tiers landed with passing tests; web-side `/mcp` head field proven live with the relay probe: correct field accepted, tampered body refused, missing field for the listed client refused), still with no live config change.
- Phase 6, enablement: the owner-present machine step in section 7 (web-side client listing and token, live config `web` section, fresh build installed live, one proven end-to-end ask returning a screened record), with the rollback (`web.enabled` false) in place. No registration entry existed on the enablement host to repoint.
- Phase 7, incoming web-initiated tasks (future, not built): a web-initiated task would hash-check in the crate and deliver through the existing prompt path with no new agent-side channel. The originator and its authentication are undefined today and need their own spec change before any build.
- Commits land per phase locally; push only when told. Docs, changelog, and the handoff finish with the build, not before it, except the phase 1 spec wiring above.

## 11. Bridge future actions (not built)

- Bridge control over this route (permissions and stats) is future work through the existing loopback control endpoint in `12-control-path.md`; that spec is unchanged until those actions are built, and this part then marks them built by a spec change there. No bridge lane change ships in phases 1 to 6.
- When the route works end to end, the bridge board is informed in one message naming the commit, the strict head-field carrier, and that bridge permissions and stats follow later.

## 12. Open items

- Web-side `/mcp` head field: built at web commit `e718f16` (pushed web-side) and scoped by `mcp.requireHashClients`; the section 7 probe is proven live (correct field accepted, tampered body and missing field for the listed client refused). Listing the relay client id at enablement (gate item three) is done at phase 6, with the token minted gatehouse-side and held under the relay root; the phase 6 proof ask returned a screened record through the route (record outcome `failed`, reason `no_model_key`, on the enablement host).
- Defence surfaces and profile selection at the relay edge are pinned in sections 4 and 6 (phase 4 built). Not ported there, by surface absence or by recorded scope: the web hidden surface and carrier collection, the forged source-header check, the skeleton copy, the punycode link check, userinfo and IP-literal combination checks, the 102-name max entity subset, and the max multilingual slot checks. The webmoat screen keeps running on fetched pages regardless.
- Web-initiated incoming tasks (phase 7): originator, authentication, and delivery acknowledgement are undefined.
- Non-loopback gatehouse URLs: gatehouse terminates no TLS, so a remote-peer deployment needs a private link or a TLS terminator in front of it, as the web specs record; the relay `web.timeoutMs` alignment with the gatehouse ask wait is a machine-step setting, not a negotiated value.
- Cancel: gatehouse exposes no cancel tool, so the parity surface exposes none; operator cancel stays gatehouse-side.
