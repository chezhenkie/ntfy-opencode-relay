# Changelog

## Unreleased

* Audit of `AGENT-NOTES-NTFY.md` against the 0.7.15 code and live state: corrected the stale 0.7.14 release/live state and gate count, herdr test isolation and carrier classification (fifth request-carrier, seventh response-carrier POST route), wake record schema, bridge lane version history, effective wake hold (owner 15 s wait), token protection and readers, install and migration config precision, admin exit codes, lock readiness for an empty topic list, and the shared hashing open-item classification; `docs\ubuntu.md` download links updated to the v0.7.15 assets; generated site HTML regenerated. Deploy fixes: on Linux a startup unit naming another root is kept on remove and `--no-autostart`, unit/task ownership matching is prefix-safe, and `--migrate-native` treats `"native": null` as absent; deploy crate tests 115 passed, fmt and clippy `-D warnings` clean. Docs and deploy code only.
* Parked Android notification TTS in open work 10.24 and agent notes: upstream `binwiederhier/ntfy-android` has no built-in TTS (open request `binwiederhier/ntfy#871`), posts standard notifications on per-priority channels and emits the `io.heckel.ntfy.MESSAGE_RECEIVED` broadcast. TTS is deferred until a self-owned voice stack exists; STT remains the priority and no fork is made. The candidate design marks speakable messages relay-side and speaks a short project-prefixed line on one queue with same-project replacement and a length cap. Docs only; generated site HTML regenerated.
* Phone docs for two server URLs and host VPN switches: `docs\phone-app-user-manual.md` gains the section "Two server URLs and switching VPN": one `Authorization` custom header per server URL, the same topic subscribed twice with the same topic name (the second through "Use another server"), distinct Display names, only the copy on the active profile's URL connecting, and Settings -> General -> Default server set to the active URL on a host profile switch; Default server applies to new subscriptions and sharing and does not re-point existing subscriptions. `docs\android.md` step 7, `docs\switching-networks-user-manual.md` section 7 and its troubleshooting row, `docs\troubleshooting.md`, and `docs\open-work.md` item 10.17 carry the same setup; the phone manual troubleshooting bullet drops the force-stop step. Generated site HTML regenerated. Docs only.
* Published 0.7.15: release workflow run `52903651627` passed, tag `v0.7.15` at `6fad88f`, eight assets, and the previous `v0.7.14` release and remote tag deleted by the workflow. The empty version input bumped the patch from 0.7.14 in a workflow bump commit. The eight assets were downloaded to the local `release/` folder, every `SHA256SUMS` entry verifies, and `tools/verify-release.sh` checked the archive members and the ntfy 2.38.2 pin chain.
* Live install of 0.7.15: installed from the verified Windows archive with plain `install`; the four placed executables are hash-equal to the archive, configs, token and pinned ntfy 2.38.2 kept, prior copies kept, the startup task registered, and the relay started ready. `ntfy-deploy status` exits 0 with `status: ok` and health 200, `ntfy-relay status` rows pass (`edge` SKIP proxy), loopback and Tailscale `/v1/health` answer 200, and the wake-on-read front fix is live.
* Native front wake fix: while the ntfy child is idle-stopped, the front now wakes it for an authorized read as well as an authorized write (GET, HEAD, POST, PUT, PATCH, DELETE), holds the request until health answers and forwards it unchanged; `/v1/health` stays local with `503 {"healthy":false}` for every caller with or without a token and never wakes, OPTIONS and unknown methods answer `503` with `Retry-After: 30` and never wake, and a waking request without the owner token gets `401` and changes no state. The relay's own SSE reader still targets the loopback upstream directly and never wakes the child; an authorized SSE GET tunnel holds the idle clock at zero, so a connected phone keeps ntfy awake and sleep resumes after the tunnel closes and the idle window passes. Spec 01, operations, startup, switching manual, phone app manual, agent notes and generated site HTML are updated. Unit tests cover the decision table, local non-waking health on any method with and without a token, OPTIONS refusal on other paths, unauthorized read, write and HEAD answering 401 with no wake, an authorized GET waking and forwarding, and a full wake channel timing out at `wakeTimeoutMs` with 503. Gate on Linux: 995 workspace tests passed, 1 ignored; fmt check and clippy `-D warnings` clean; links (40 markdown files), secrets (280 files, 0 hits), action pins (19 checked) and tlds (1285) pass; site regenerated (16 chapters, 18 spec pages, 42 links, 0 missing). At that step: local commit, not pushed, released or installed live.
* Startup auto-switch among stored profiles on native relay start: new `rust/crates/app/src/autoswitch.rs` runs before the child base URL and the edge read `ntfy-deploy.json`, walks `profiles[]` in record order and writes `active` to the first available profile when it differs (direct: interface has a usable current address; proxy: public URL accepts a TCP connection). It rewrites only `active`, preserving profile order and the container block, logs `network: auto active <old> -> <new>`, leaves the record unchanged when none is available, never adds or removes a profile and writes no host network state. Specs 10, 13 and 17, the switching manual, operations page, agent notes and generated site HTML are updated; the manual now states that `init` and migration write one profile, that the menu lists only stored profiles, that a Windows forwarder must target `[::1]:8810` (not `127.0.0.1:8810`, which answers 502), and the actual `status` note text. Eight `autoswitch` unit tests cover record order, the `active`-only rewrite preserving the container block and the `network: auto active <old> -> <new>` log line, the same-active no-write case, the untouched no-profile and probe-error cases, invalid or missing records, and the TCP reachability probe against a local listener and a closed port. The native interface test row uses the documentation LAN placeholder instead of the real host address. Gate on Linux: 993 workspace tests passed, 1 ignored; fmt check and clippy `-D warnings` clean; docs links (40 markdown files, 42 site links, 0 missing), secrets and action pins pass; site regenerated.
* Live Tailscale on the relay: added the `tailscale` proxy profile (node HTTPS name, target `[::1]:8810`) to the live `ntfy-deploy.json`, switched `active` from `vpn` to `tailscale` with `ntfy-deploy mode tailscale`, and repointed Tailscale Serve from `http://127.0.0.1:8810` to `http://[::1]:8810` (tailnet only). The Tailscale `/v1/health` URL answers 200, `ntfy-deploy status` exits 0 with `status: ok` and the forwarder reachable, `ntfy-relay status` rows pass (`edge` SKIP proxy, forwarder PASS), and the relay log shows the proxy edge line and `ntfy` restarted on the HTTPS base URL. The live binary stays 0.7.14; the startup auto-switch above is built and tested but not released or installed live.
* Reboot and phone checks on the first reboot after the 0.7.14 live install: the logon task ran with result 0, the edge waited for the VPN interface and bound the VPN address, ntfy restarted on the active base URL, the relay reached ready, deploy status exited 0 with health 200 and the relay status rows passed; the tight firewall rule was the only relay rule, no prompt-created rule set existed and the portproxy table was empty; one phone message (4 bytes) was accepted and prompted the routed session.
* Docs: one-shot result files are recorded as settled and rejected, not as open unbuilt work. Bridge tiles 132 and 133 settle that the bridge writes no `exit.json`, `stdout.log` or `stderr.log` result files and no per-run folder, that a one-shot outcome stays in the existing exited record and status, that the helper inventory is settled with kanbanpost as the model case and no generic result capture, and that action follows only when a new helper beyond the existing integrations is scheduled. Spec 15, agent notes and the handoff corrected. Docs only; no code changed.
* Published 0.7.14: release workflow run `52113748831` passed, tag `v0.7.14` at `d1a42f4`, eight assets, and the previous `v0.7.13` release and remote tag deleted by the workflow. The empty version input bumped the patch from 0.7.13 in a workflow bump commit. The eight assets were downloaded to the local `release/` folder, every `SHA256SUMS` entry verifies, and `tools/verify-release.sh` checked the archive members and the ntfy 2.38.2 pin chain.
* Live install of 0.7.14: installed from the verified Windows archive with plain `install`; the four placed executables are hash-equal to the archive (relay PE subsystem 2), configs, token and pinned ntfy 2.38.2 kept, the startup task registered, relay ready, `ntfy-deploy status` exits 0 with health 200 and `ntfy-relay status` rows pass. One wrapped live `POST /v1/herdr` call with method `status` answered HTTP 200 with the response `bodyHash` verified over the exact 281 emitted body bytes and exactly one new log line `herdr http=200 bytes=281`, numbers only. The bridge board was messaged (its message 135 naming ntfy-proj message 93 and bridge tile 128) and task 94 is closed; the bridge-side live proof stays bridge-side.
* Docs record the live 0.7.14 state: README crate list (13, including `herdr`) and Linux gate (985 passed, 1 ignored at `825d486`), spec 03 gate, Ubuntu download version, spec 15 status, agent notes and site pages. Docs only; no code changed.
* Docs for the herdr route: spec 12 gains the `POST /v1/herdr` route section and its error codes, spec 15 carries the fifth control-action request and seventh response-carrier POST route in its carrier lists and seven-route counts, the crate lists move from twelve to thirteen across specs 00, 03 and 06, `requirements.md`, `docs/tree.md`, the docs index and `AGENT-NOTES-NTFY.md`, and the relay crates map diagram adds `herdr`. The superseded `HERDR-BUILD-PLAN.md` and `docs/herdr-build-plan.md` copies are removed. Docs only; no code changed.
* Generic `POST /v1/herdr` on the existing loopback control endpoint over the `herdr` executor: `HerdrRequest` with `method` and `args` defaulting to an empty object, four new `ErrorCode` variants `executor_failed`, `spawn_failed`, `timeout` and `output_too_large` all answering status 500, the seventh response-carrier POST route and the fifth request-carrier POST route (version 2 wrapper verified before parsing, answer wrapped once), success `{"ok":true,"data":...}` and typed failures with the clipped message, unknown or invalid methods refused `400 invalid` before any spawn, a wrong HTTP method `405` bare, the serialized wrapped answer capped at 512 KiB before sending and over-limit answers refused as `output_too_large` with message `executor answer too large` rather than truncated, one numeric-only log line `herdr http=<status> bytes=<inner body len>` with no method, args, output or error text, and the production executor built at startup in `runner.rs` and injected through `control_endpoint::start`. The 16 KiB default request cap, the endpoint bearer and the listener are unchanged; no new listener, token, process or config key is added. Gate: 985 workspace tests passed and 1 ignored on Linux, clippy `-D warnings` and fmt clean, and a check of `control`, `herdr` and `app` for `x86_64-pc-windows-gnu` clean; independent spec-compliance, adversarial and gate-rerun checks passed. At that step: local commit `1e9598c`, not pushed, released or installed live.
* Relay code: new `herdr` crate (`rust/crates/herdr`, package `ntfy-relay-herdr`), the thirteenth workspace member, depending on `serde_json` only: the `HerdrExecutor` trait and `Executor` in the crate root, the dispatch table for `status`, `ls`, `hc.ls`, `hc.get`, `hc.read` and generic dotted window commands run as `herdr-app do <method> <args JSON>` with non-empty method names of at most 64 characters and no control characters and args required to be a JSON object, so unknown or invalid methods are refused before any program starts; the runner seam with production `CommandRunner` (PATH programs `herdr-app` and `hc`, argv with no shell, null stdin, piped stdout and stderr drained on reader threads, combined 256 KiB output cap, 10 second default timeout with kill and reap, bounded 2 second reader join grace then detach answered `executor_failed`, `CREATE_NO_WINDOW` on Windows) and the `FakeRunner` test seam; typed error codes `invalid`, `executor_failed`, `spawn_failed`, `timeout` and `output_too_large` with messages clipped to 512 characters; `MAX_OUTPUT_BYTES` 256 KiB and `MAX_ANSWER_BYTES` 512 KiB; unit tests use `FakeRunner` only. The check-fix round bounded the reader joins, made the output cap combined and made the fake runner atomic. At that step: local commits `8c4d362` and `90dddb5`, not pushed, released or installed live.
* Herdr scope: `POST /v1/herdr` is a generic executor route for any manager holding the endpoint token, with the bridge allowed to call it as an ordinary relay control client; phone forwarding of herdr messages into the bridge lane as `bridge:herdr` entries, the bridge as middleman for herdr commands or results, and any bridge-specific herdr interface or fields are rejected and not built, and the build plan's phone-forwarding phases are dropped.
* Recorded keying as a far goal in spec 15: it sits behind the cross-repository build-out, and its scope may later be limited to cross-boundary, web, outgoing ntfy and incoming ntfy traffic only. Docs only; no code changed.
* Build plan for the relay Herdr action and phone forwarding to the bridge lane (board task #94, answering bridge message 93 and bridge tile 128): `HERDR-BUILD-PLAN.md` at the repo root and `docs/herdr-build-plan.md` settle the new `herdr` crate, `POST /v1/herdr` with the version-2 carrier, and phone forwarding into the lane inbox, with build phases for the next session.
  Plan only; no code changed and the route is not built. The bridge board accepted proposals D1-D4 with an output-cap correction (its message 95).
* Wording sweep: normative docs and their generated HTML now name the spec, the JSON fields and JSON files, the rule, the format, the scope and the behavior directly in place of vague substitute words; the hand-built diagram pages and `docs/index.html` already used those literal names. Released changelog entries below are unchanged. Docs only; no code changed.
* Docs scan: corrected the Ubuntu download version to 0.7.13, brought agent notes to the published 0.7.13 and hashing version 2 state, corrected the Linux test count to the `b843feb` gate, the conditional MCP tool listing, the spec 15 status header, the spec 00 MCP and HTTP API wording and the embedded `server.yml` comments, and verified that every markdown link, heading anchor and published HTML link resolves. Docs only; no code changed.
* Published 0.7.13: release workflow run `50425940860` passed, tag `v0.7.13` at `7084228`, eight assets, and the previous `v0.7.12` release and remote tag deleted by the workflow. The empty version input bumped the patch from 0.7.12 in a workflow bump commit. This publishes hashing version 2 (`b843feb`, already installed live) as downloadable assets for the first time, with spec 17 and the spec 16 phase 7 placeholder removal (`75a43f6`) in the tagged tree. The eight assets were downloaded to the local `release/` folder and every `SHA256SUMS` entry verifies. No live install change follows from this entry alone: the live relay already runs the v2 build.
* Published 0.7.12: release workflow run `50272317783` passed, tag `v0.7.12` at `cdda0b5`, eight assets, and the previous `v0.7.11` release and remote tag deleted by the workflow. The workflow now tags without a bump commit when the tree already carries the requested version, so an explicit version input publishes that version as-is. The published build was installed live at publication, with previous copies kept, configs, tokens and the native child unchanged, the relay restarted ready and front health passing; the deploy edge row awaited a VPN interface address.
* Fixed every item from the full docs and code scan: stale current claims corrected across the README, specs 00, 01, 03, 06, 08, 12 and 16, the manual index, agent notes and the hand-built diagrams (conditional MCP tool surface, live web route, 0.7.12 state, current test and crate counts, six flow diagrams); the 0.7.12 phase lines above are now past-tense phase history.
* Relay code: `web.defenceProfile` is no longer reported as an unknown key; ntfy transport errors and OpenCode event-stream errors drop the request URL at construction so no topic-bearing URL reaches a log line; the logger sink flattens newlines so a logged title or error cannot forge log lines; duplicated `without_url`, `now_ms`, `jitter` and port helpers are single-sourced and the auto-attach caps are named constants in core config; writer-thread spawns no longer panic.
* Tools and workflows: pin sync now covers the Dockerfile and `server.yml` copies, the docs-site converter path is supplied by environment with no machine default, malformed relay config and TLD ordering fail loudly, the e2e smoke scripts share one plumbing module, and CI checks the Cargo and package versions agree.
* Hashing version 2 on the loopback control endpoint: the `bodyHash` wrapper is required on `POST /v1/prompt`, `POST /v1/reply`, `POST /v1/wake/ack`, `POST /v1/bridge/ack`, `POST /v1/bridge` and `POST /v1/bridge/reply`, and bare JSON is refused `400 invalid` with `bodyHash required` in a verified response wrapper before parsing. Prompt files require the `{"path","bodyHash"}` object form and are always verified over the exact file bytes; a bare path string fails the body parse. Inbox entries always carry their sender hash beside the stored body bytes. The relay-to-OpenCode prompt JSON is unchanged and carries no hash. Gate: 944 workspace tests passed and 1 ignored on Linux, clippy `-D warnings` and fmt clean; links, secrets and site pass. Installed live from `b843feb` with CI run `50420105315` green on all jobs: previous executables, configs, tokens and native data kept by the installer, front health passes, bare JSON is refused on all six carrier POST routes in verified wrappers, wrapped unknown wake and bridge acks answer `404`, and the proof requests wrote no new log lines. No version bump, tag or release follows from this entry alone.
* Reboot and phone checks on the first reboot after the v2 live install: the logon task ran with result 0, `ntfy-deploy status` exited 0 and health answered 200, and a phone test message after the reboot was accepted and prompted the routed session.
* Gate: 943 workspace tests passed and 1 ignored on Linux, clippy `-D warnings` and fmt clean; links, secrets, action pins, TLD check and site regeneration pass.

* Recorded the built bridge prompt caller in spec 15: it always sends per-file `bodyHash` digests in object form and stops before relay contact on an unreadable attachment. Version 2 above now requires that object form on this relay. Docs only.
* Defined the relay-to-OpenCode prompt JSON format (spec 15 section 6): the JSON carries no `bodyHash` in any form and has no verification step, because the receiving session API defines the format and checks nothing custom; bridge JSON in `text` stays byte-exact as hashed bridge to relay, and prompt-attachment file digests stay relay-side checks. Answered on the bridge board. Spec only; no code change.
* Pinned relay file writes in new spec 17 (17, 00, tree, index, CHANGELOG): one inventory of every file the daemon, deploy, auth and installer create, rewrite, append, remove and temp-stage under the relay root and project inbox folders, the files they only read, and the per-event write counts, checked against the Rust writers (state, asks, forms, journal, logs, lock, endpoint file, config, token, install placement and the native child folder). Docs only; no code change.

## 0.7.12

### Changes

* Added `docs\specsheet\16-webstack-io.md`, the relay-to-webstack route spec: gatehouse MCP peer interface, strict `bodyHash` head-field carrier in both directions, the `web` crate and defence stage hooks, the `web` config section, app MCP parity, the enablement gate and repoint step. Spec only; at that step no route code was built or live yet.
* Built phase 2 of spec 16: the `web` crate (`rust\crates\web`) with the gatehouse MCP peer client (`ask` and `result`), the strict `bodyHash` head-field carrier in both directions, the `web` config section in core, defence stage hooks with the pass-through prompt slot, and fake-transport tests. At that step there was no MCP parity yet; the route was unreachable by the agent and carried no live traffic.
* Built phase 3 of spec 16: the app MCP parity tools `ask` and `result` in `ntfy-relay mcp`, listed only while the web route is active and passing the gatehouse reply text back unchanged. At that step the route stayed off by config until the defence tiers landed; no live traffic moved.
* Built phase 4 of spec 16: the prompt-defence tiers (`cheap`, `standard`, `max`, selected by the new `web.defenceProfile` config field, default `standard`) behind the defence stage in the `web` crate, screening the ask query and URL destinations before transport and refusing as `invalid` with reason `defence`. At that step the route stayed off by config until the enablement gate passed; no live traffic moved.
* Proved spec 16 enablement gate items one and two: the defence tiers have landed with passing tests, and the strict `bodyHash` head field is proven live against gatehouse with the relay probe (a correct field accepted through the relay client sequence, a tampered body refused, and a missing field refused for the client listed in `mcp.requireHashClients`). No live config changed at that step; the token mint, the relay client listing and the repoint stayed with phase 6.
* Enabled spec 16 phase 6 live: the relay client token is minted gatehouse-side and the client is listed for strict hash checking, the live relay config carries the `web` section (`enabled`, `gatehouseUrl`, `tokenFile`, `timeoutMs` 120000), a fresh 0.7.12 build is installed live, and one proof ask through the relay MCP server returned a screened record through gatehouse (record outcome `failed`, reason `no_model_key`, on the enablement host). No agent registration entry existed to repoint; the existing `ntfy` registration lists `ask` and `result` while the route is active, and rollback is `web.enabled` false.
* Added `docs\specsheet\15-traffic-hashing.md`, the relay's traffic-integrity hashing spec: the JSON `bodyHash` carriers on the loopback control endpoint, exact-byte BLAKE3 rule, in-memory storage, pinned vectors, tests and open relay items. It records the closed ten-input vector package, exact shared tile and envelope inputs, future bridge surfaces and the latest shared bridge decisions. Spec 12, `AGENT-NOTES-NTFY.md`, `docs\index.md`, `docs\tree.md` and `docs\open-work.md` point to it.
* Prompt-attachment file hashing on `POST /v1/prompt`: `files` entries accept a bare host path or `{"path":"<host path>","bodyHash":"blake3:<64 hex>"}` with both keys required. A supplied digest is verified over the exact file bytes read once in memory before delivery; a malformed or mismatching digest is `400 invalid`, an incomplete entry fails the body parse as `400 invalid`, and bare paths stay accepted in version 1. The relay mints and returns no file hash and writes no hash file.
* Outgoing bridge-lane answers are hash-wrapped: handler answers on `POST /v1/bridge` and `POST /v1/bridge/reply` and the `GET /v1/bridge/inbox` outer JSON are now `{"bodyHash":"blake3:<64 hex>","body":<response JSON>}` over the exact emitted bytes, with handler errors inside `body`. Inbox entries stay verbatim with their stored sender hash or bare, and incoming lane requests keep version 1 bare acceptance.
* Log output no longer includes topic names. Relay log lines carry ids, counts and byte sizes in place of topic values, including the control prompt line and the discovery duplicate and cap warnings.
* Deleted `BRIDGE-LANE-NOTE.md`. Spec 12 carries the normative bridge route fields and spec 15 the hashing; no contract content was unique to the note.

### Gate

* Fresh build installed live: 0.7.12 built from this source as windows-gnu release binaries, staged with the pinned ntfy 2.38.2 archive (checksum verified against the pin), and installed live with the four executables placed, configs and tokens kept, and the relay restarted ready. At that step no tag, push or GitHub release had been cut; publication followed later in the same version (see Unreleased above).
* Web route proof: `tools/list` on the live relay MCP server shows `send_file`, `ask` and `result`; one ask for the example domain returned a screened record through gatehouse (fetch 200, 2373 bytes) ending `failed` with reason `no_model_key` because the enablement host has no model key configured web-side. The appended relay log and MCP stderr bytes from the proof window contain no query, URL or token bytes.
* Tests: at that step no code had changed since the full workspace run at `e1f20a6` (942 passed, 1 ignored on Linux; clippy and fmt clean). The scan fixes in Unreleased landed in this version before publication and reran at 943 passed, 1 ignored. Links, secrets and site gates pass for the docs.

## 0.7.11

### Changes

* The control endpoint's bridge-mode actions gained the `bodyHash` carriers. `POST /v1/prompt`, `POST /v1/reply`, `POST /v1/wake/ack` and `POST /v1/bridge/ack` accept the request wrapper `{"bodyHash":"blake3:<64 hex>","body":{...request...}}` or the bare former request; the hash covers the exact `body` member bytes and is verified before parsing, and a lone key, a non-object body, a non-string hash, a missing value or a wrong hash is `400 invalid` before anything acts. Every answer on those four routes and on `GET /v1/sessions`, `GET /v1/stats` and `GET /v1/wake` is the wrapper with `ok` and `data` or `ok` and `error` inside `body`, hashed over the exact serialized bytes the relay emits without re-serialization. The lane routes keep their request and per-entry inbox carriers, `/v1/bridge/inbox` has no outer wrapper, and every other route stays bare.

### Gate

* `v0.7.11` at `aaf9a43`, eight assets; `v0.7.10` and its remote tag removed. Release workflow run `49299476457` passed.
* 905 workspace tests passed on Linux, one ignored; deploy 102; fmt and clippy pass; links, secrets, pins and site pass.
* Live install: the seven checksummed assets match `SHA256SUMS`, the four executables are hash-equal to the Windows archive and the relay is PE subsystem 2. `ntfy-deploy status` exits 0 and health answers 200. The live carrier proof passed 32/32: `stats`, `wake` and `sessions` answers wrapped with the hash verified over the exact bytes; wrapped and bare invalid `prompt` and `reply` bodies and wrong or lone carriers refused `400`; wrapped and bare unknown `wake/ack` and `bridge/ack` `404`; lane queue accepted bare and wrapped envelopes with bare answers, the inbox answered bare with both entries, both acks cleared, and the inbox was empty after. Smoke passes 10/10 with cleanup left=0 and front 2/2, with the front topic cleaned left=0.
* Reboot and phone checks: the logon task ran with result 0, the relay reached ready, the edge rebound on the VPN address, `ntfy-deploy status` exited 0 and health answered 200; a phone message before the reboot and one after it both prompted the routed session.
* Reboot and phone checks repeated after the docs syncs: the logon task result was 0, `ntfy-deploy status` exited 0 with health 200 and the edge listener up, and a phone test message was accepted and prompted.

## 0.7.10

### Changes

* Docs record the closed combined hashing set: the bridge hub published the ten-input re-verified vector set (five shared, two kanban surface, three web surface), and the relay side is unchanged. Web checkpoint 2 is recorded in the agent record: its loopback carrier is a `bodyHash` HTTP head field, wrapper examples withdrawn web-side, relay wrapper unchanged.
* The bridge lane gained per-transfer `bodyHash` hashing on the existing control endpoint: `POST /v1/bridge`, `POST /v1/bridge/reply` and inbox items accept the wrapper `{"bodyHash":"blake3:<64 hex>","body":{...envelope...}}` beside the bare envelope, which stays valid without a hash. The value is the unkeyed BLAKE3 digest over the exact body bytes, verified before the envelope is parsed; a wrong or malformed hash, or a lone `bodyHash` or `body` key, refuses `400 invalid` before delivery or queueing. The relay passes and returns the exact body bytes unchanged and mints no hash. The `control` crate carries the compute, format and verify helpers with the shared bridge vectors; the upstream `blake3` crate is the only new dependency.
* The container backend is Docker only: `ntfy-deploy apply` and `status`, `ntfy-auth`, `ntfy-relay status`, `tools\build-image.ps1` and `tools\rotate-token.ps1` drive the `docker` CLI, with `NTFY_DOCKER_BIN` as the CLI path override for the `ntfy-relay status` report and the image build. A container logs through the `json-file` driver capped at 10m. The Windows container page is `docs\windows-docker.md`, and the release image asset is `ntfy-server-<ntfy version>-x86_64-docker.tar`. `ntfy-relay status` rows are now `docker-binary` and `docker-daemon`. Historical entries below are unchanged.
* Wording correction: normative docs now name the OpenCode agent as the poster to `/v1/bridge/reply`, use the relay control client module name for the bridge caller, name the open hash wire fields, call bridge-lane inbox entries by that name, and replace `shape` with fields, structure or format where those meanings were meant. Historical entries below are unchanged. No code changed.
* Wording sweep: normative docs now name JSON fields, request bodies, routes, traits and files directly instead of wire/shape/surface/seam/lane/envelope wording; the decided hash value format is `blake3:` plus 64 lowercase hex. Code names and released entries below are unchanged.
* Docs scan correction: all 38 tracked markdown files checked against `rust\`, `container\` and `tools\`. Wrong-now claims corrected where source contradicts the doc: deploy status health verdict order, control-endpoint 405/503 code exceptions, the `partial` push tag, `ntfy-admin --json` surfaces, lock `started` handling, bridge envelope `v` validation, token length claims, bridge-lane log lines, the fourth flow diagram, install-time relay config writes, direct profiles on container roots, outbound overflow behaviour, the project-map comparison, `ensure` starting state, backfill session scope and cold-start source, spec 05 mitigations that the port did not keep, and tree omissions. External and live-evidence claims left alone. No code changed.
* Docs scan correction: all 38 tracked markdown files re-checked against `rust\`, `container\` and `tools\` after the Docker-only change. Wrong-now, stale and ambiguous claims corrected: the section 6.5 accept list, turn-cap truncation, the `preferRunning` tie condition, the `/answer` empty-text case, the 3400-byte inline boundary, confirm-grace timing, MCP test coverage, backfill retry wording, spec 08 GET rows, the mode 0600 scope, install-root resolution, the install `relay: started` report, CI Docker scope, the status print order and exit-3 meaning, the image tag source, the title cap unit, rotate-token dry-run and user scope, and the historical Podman record in operations. No code changed.
* Docs scan correction: all 38 tracked markdown files re-checked against `rust\`, `container\` and `tools\` for rules stated as current. Front and edge statements scoped to native roots; the container shape stated in spec 10 and spec 13 (no front or edge, Docker publish forms per platform, direct refused by deploy with exit 2 and the write-before-apply persistence of `active`); wrong-now items corrected in specs 00, 01, 02, 04, 06, 08, 09, 10, 12, 13 and 14, the chapters, compose and the release template. No code changed.

### Gate

* `v0.7.10` at `0cafd30`, eight assets; `v0.7.9` and its remote tag removed. Release workflow run `49291378112` passed.
* 901 workspace tests passed on Linux, one ignored; deploy 102; fmt and clippy pass; links, secrets, pins and site pass.
* Live install: the seven checksummed assets match `SHA256SUMS`, the four executables are hash-equal to the Windows archive and the relay is PE subsystem 2. `ntfy-deploy status` exits 0 and health answers 200. The live lane proves the wrapper: bare and wrapped queue accepted, duplicate `409`, the inbox returned both forms byte-exact with the stored hash, a wrong hash and each malformed carrier refused `400 invalid`, unknown ack `404`, ack cleared, `stats.frontAsleep` present and the inbox empty after. Smoke passes 10/10 with cleanup left=0 and front 2/2, with the front topic cleaned left=0.

## 0.7.9

### Changes

* The control endpoint gained the bridge lane: `POST /v1/bridge` (bridge-to-agent only, delivery through the prompt path), `POST /v1/bridge/reply` (agent-to-bridge only, queue only), `GET /v1/bridge/inbox` and `POST /v1/bridge/ack`, on the existing loopback listener and endpoint token, with a per-route 1 MiB body cap on the lane POST routes and 16 KiB unchanged elsewhere. Envelopes carry originator-generated 16-hex ids with `kind` and reply pointers validated by the relay and `action`/`args` passed unchanged; the inbox is in-memory until ack or relay restart. `stats` gained `frontAsleep`. The lane carries no hash fields in this build, and no wake producer is wired yet.

### Gate

* `v0.7.9` at `c66f1c8`, eight assets; `v0.7.8` and its remote tag removed. Release workflow run `48527877166` passed; an earlier dispatch was cancelled at the test step before any publish.
* 897 workspace tests passed on Linux, one ignored; deploy 102; fmt and clippy pass. A scratch lane smoke against real OpenCode passed before the release.
* Live install: the seven checksummed assets match `SHA256SUMS`, the four executables are hash-equal to the Windows archive and the relay is PE subsystem 2. `ntfy-deploy status` exits 0, health answers 200, the live lane checks pass (stats `frontAsleep`, queue, duplicate `409`, ack, refusals) with the inbox empty after, smoke passes 10/10 and front 2/2, each with cleanup left=0. A clean stop and start cycle through `ntfy-admin stop` and `ensure` returned phase ready on a new pid with health 200 and a passing lane queue and ack check. A phone message after the restart was accepted on the project topic and prompted the routed session, with no ack failure logged.

## 0.7.8

### Changes

* The control endpoint gained the bridge-mode OpenCode actions: `GET /v1/sessions`, `POST /v1/prompt`, `POST /v1/reply`, `GET /v1/stats`, `GET /v1/wake` and `POST /v1/wake/ack`, on the existing loopback listener and endpoint token. Prompts route, name or create a session through the same adapter and target selection as the phone path; replies carry explicit session and permission or form ids from `stats`; no wake producer is wired yet, so the wake list is empty until one is.

### Gate

* `v0.7.8` at `4e8009b`, eight assets; `v0.7.7` and its remote tag removed.
* 892 workspace tests passed on Linux, one ignored; deploy 102; fmt and clippy pass; the release workflow test, build and publish steps passed.
* Live install: the Windows archive matches `SHA256SUMS`, the four executables are hash-equal to it and the relay is PE subsystem 2. `ntfy-deploy status` exits 0, health 200, smoke 10/10 with cleanup left=0, and front 2/2 with cleanup left=0. Phone messages were accepted and delivered before and after a reboot; after the reboot the logon task ran with result 0 and the edge rebound on the VPN address.

## 0.7.7

### Changes

* `serde` is 1.0.230 and `serde_json` is 1.0.157, clearing the yanked `serde` family and the three `serde_json` advisories RUSTSEC-2026-0649, -0650 and -0659; the workspace tests pass with the new lock.

### Gate

* `v0.7.7` at `d7707b9`, eight assets; `v0.7.6` and its tag removed.
* `serde 1.0.230` and `serde_json 1.0.157`; 874 workspace tests passed on Linux, one ignored; deploy 102; fmt, clippy and `cargo audit` pass.
* Live install: the Windows archive matches `SHA256SUMS`, the four executables are hash-equal and the relay is PE subsystem 2. `ntfy-deploy status` exits 0, health 200, smoke 10/10 with cleanup left=0, and front 2/2 with cleanup left=0. A phone message was accepted and delivered.

## 0.7.6

### Changes

* `install` writes the bootstrap `native/data/server.yml` before it starts the relay, so a fresh native root can run `ntfy-auth apply`; the relay replaces the file at start with the active base URL.
* `front.listen` must be a loopback address; a non-loopback value is refused at config load, so the front cannot be published outside loopback.
* Permission asks and question forms pass their text through `core::link_safe`, so a file name such as `README.md` is not linkified on the phone.
* `install` and `remove` delete the pre-0.7.4 `ntfy-relay-watchdog` Windows task and the `ntfy-relay-watchdog.service` and `.timer` user units when their action or unit file names this root; a task or unit for another root is kept.
* The e2e smoke and front default base URL follows the platform loopback: `http://[::1]:8810` on Windows and `http://127.0.0.1:8810` on Linux; `--base-url` remains for a proxy name or another listener.

### Gate

* `v0.7.6` at `8566d28`, eight assets; `v0.7.5` and its tag removed.
* 874 workspace tests passed on Linux, one ignored; deploy tests 102; fmt and clippy clean.
* Live install: the Windows archive matches `SHA256SUMS`, the four executables are hash-equal to it, and the relay is PE subsystem 2. `ntfy-deploy status` exits 0, smoke 10/10 with cleanup left=0, and front 2/2.
* A scratch managed install wrote `native/data/server.yml` before any token, `ntfy-auth apply` created the token, and the relay child answered health 200; the scratch root was removed.

## 0.7.5

### Changes

* Network switching moved to `ntfy-deploy.json`: `version`, `active` and `profiles[]`. A `direct` profile stores the interface name and port; a `proxy` profile stores the public URL and a loopback target. `init` writes the record once and migrates the 0.7.4 shape, `mode` selects a profile, and `profile add|remove|list` edits the record.
* The relay front gained the interface edge. A direct profile binds every usable address of the active interface on the profile port and rebinds when the address changes or disappears; a proxy profile opens no interface listener. `ntfy.server` stays on loopback; the ntfy child restarts with the new derived base URL while the relay and front keep running.
* The Windows portproxy model, the mode enum, the `tailscale-serve` row and the elevated apply are removed. No switch writes host network state or needs elevation.
* `ntfy-deploy status` reports the active profile, URL, platform, backend, interface and its current addresses, or the proxy target and forwarder state, the listeners and health. `ntfy-relay status` reports the `edge` listener or the `forwarder` check.
* The lock image check falls back to the tool-help executable name for a protected pid. A managed test install keeps a task that points at another root.

### Gate

* `v0.7.5` at `b3a319a`, eight assets; `v0.7.4` and its tag removed.
* 859 workspace tests passed on Linux, one ignored; deploy tests 90; fmt and clippy clean.
* Live migration: the record moved to a direct profile on the VPN interface; the two retired portproxy rows were deleted once, elevated; the release archive was installed and the four executables are hash-equal. The edge bound the interface address; smoke 10 of 10 and front 2 of 2 passed.
* The OS firewall prompt was approved once; both `ntfy-relay.exe` rules were removed and a phone message was accepted with no relay rule. The switching manual, startup page and phone manual explain the prompt, and the site was rebuilt.

## 0.7.4

### Changes

* The Windows logon task runs `ntfy-relay.exe ensure` directly; the VBS launcher and the five-minute watchdog task are removed.
* `install` registers one startup task or unit. The legacy shortcut and script-folder cleanup and the 0.3 to 0.4 control-runtime shim are removed.
* The installer no longer writes external definition files; the managed marker is `{"version":1,"mode":"managed"}`.

### Gate

* `v0.7.4` at `3e4f302`, workflow run `47595769800`, eight assets; `v0.7.3` and its tag removed.
* Linux workspace tests: 917 passed, 1 ignored; CI run `47595760608` passes fmt, clippy, tests, audit, pins, links, secrets and container smoke.
* Windows archive `650eccd3...`; the four installed executables are hash-equal to it and `native/ntfy.exe` is kept; `ntfy-relay status` prints twelve rows with the four container rows SKIP, `tailscale-serve` SKIP in `vpn` mode, and the rest PASS; `ntfy-deploy status` exits 0 at health 200; smoke 10 of 10, front 2 of 2.

## 0.7.3

### Changes

* `@skill-id` in a phone prompt attaches a registered skill to the OpenCode prompt. The relay lists the project skills, matches the longest id, and sends `skills` with the UTF-16 mention range, so the desktop shows the chip; an unknown id stays text.
* `/compact` works from the phone: it resolves the routed session and posts `{"delivery": "steer"}` to `/api/session/<id>/compact`, then acks `compaction queued to <title>`.
* Desktop-only slash commands answer the unknown-action ack instead of becoming model turns. The set covers the OpenCode client commands and their aliases plus `/init`, `/review`, `/goal`, and `/automation`; the relay's own verbs still win, and paths such as `/usr/bin/env` remain prompts.

### Gate

* 928 workspace tests on Linux (927 run plus one ignored fixture); fmt and clippy clean. `v0.7.3` at `f365929`, workflow run `47525230978`, eight assets.
* Downloaded assets pass `SHA256SUMS` and `verify-release.sh`; the archives carry ntfy 2.38.2 under `native/`.
* Live install from the Windows archive: the four executables are hash-equal to it and `native/ntfy.exe` is kept; `ntfy-relay status` exits 0 with `SKIP tailscale-serve vpn mode` and every other row PASS, `ntfy-deploy status` exits 0 at health 200, smoke 10 of 10, front 2 of 2.

## 0.7.2

### Fixes

* `ntfy-deploy mode` offers the LAN path while a VPN is connected: detection skips VPN and virtual interfaces before it takes the first interface with a default gateway, so a Nord or Tailscale interface no longer hides the local network.

### Gate

* 913 workspace tests on Linux (912 run plus one ignored fixture) and the two Windows-only ensure probe tests; fmt and clippy clean. `v0.7.2` at `eb34822`, workflow run `47516331940`, eight assets.
* Downloaded assets pass `SHA256SUMS` and `verify-release.sh`; the archive carries ntfy 2.38.2.
* Live install from the Windows archive: the four executables are hash-equal to it and `native/ntfy.exe` is kept; `ntfy-relay status` exits 0 with `SKIP tailscale-serve vpn mode`, `ntfy-deploy status` exits 0 at health 200, smoke 10 of 10, front 2 of 2.
* With Nord connected, `mode lan --dry-run` detects the host LAN address and plans `<lan-ip>:8810 -> ::1:8810` beside the loopback row; it wrote nothing.

## 0.7.1

### Changes

* `lan` mode on Windows adds a portproxy row on the base URL host when it is a private IPv4 address, so a phone on the same network reaches the front or the container through the host. A host name, IPv6 host, or loopback base URL adds no row, and the loopback bridge remains in every mode.
* `ntfy-deploy mode` applies the new config together with the previous one, so a switch deletes the LAN or VPN row the old mode owned instead of leaving the listener behind.
* `ntfy-relay status` reads the deploy mode from `ntfy-deploy.json` and prints `SKIP tailscale-serve vpn mode` or `SKIP tailscale-serve lan mode`, so a Nord or LAN host no longer shows a failed Tailscale Serve row.

### Gate

* 912 workspace tests on Linux (911 run plus one ignored fixture) and the two Windows-only ensure probe tests; fmt and clippy clean. `v0.7.1` at `e8504f4`, workflow run `47514654694`, eight assets.
* Downloaded assets pass `SHA256SUMS` and `verify-release.sh`; the archive still carries ntfy 2.38.2 under `native/`.
* Live install from the Windows archive: the four executables are hash-equal to it and `native/ntfy.exe` is kept; `ntfy-relay status` exits 0 with `SKIP tailscale-serve vpn mode` and every other row PASS, `ntfy-deploy status` exits 0 at health 200, smoke 10 of 10, front 2 of 2.
* The first front run failed the 16 MiB upload with `41301` because six earlier runs had left 16 MiB files under the default 100M visitor attachment total. The smoke cleanup on the `e2e-front` topic removed 21 messages and 7 attachments, and the rerun passed; the e2e README records the cleanup.
* A LAN dry run on the live root planned `<lan-ip>:8810 -> ::1:8810` beside the loopback row and wrote nothing.

## 0.7.0

### Changes

* `ntfy-deploy status` probes the sockets listening on the deploy port on a Windows native root and compares them with the managed portproxy rows. A row whose listen address is on the host but has no listener prints `portproxy: <row> rule only, no listener`; an expected address the host does not have prints `portproxy: <row> address absent`; a missing row prints `portproxy: <row> rule missing`. Any of the three makes the route unhealthy with exit 3, so a Meshnet reconnect that leaves a stale row no longer passes.
* `ntfy-deploy apply` repairs a managed row whose listener is missing after the row reconcile: it deletes and adds the row, probes again, and prints `portproxy: re-added <row>`. A live route issues no portproxy command, a row for an address the host does not have is left for the VPN, and a listener still missing after the re-add exits 3.
* Tests cover the listener probe, the three row states, a wildcard listener, the re-add, the no-op and the dry run. The container shape is unchanged.

### Gate

* 904 workspace tests on Linux (903 run plus one ignored fixture) and the two Windows-only ensure probe tests; fmt and clippy clean. `v0.7.0` at `c697375`, workflow run `47512557118`, eight assets.
* Live install from the Windows archive: the four executables match the archive hashes, `ntfy-deploy status` exits 0, smoke 10 of 10, front 2 of 2, Meshnet health 200.
* Reconnect proof: the VPN adapter was disabled, `iphlpsvc` restarted without the mesh address, and the adapter re-enabled. With the address gone, `status` exited 3 with `address absent`. With the address back and the row still present, `status` exited 3 with `rule only, no listener`; `apply` printed `portproxy: re-added <row>` and returned 0; the listener returned and `status` exited 0 at Meshnet health 200.

## 0.6.17

### Fixes

* `ntfy-relay ensure` starts the Windows daemon with an explicit handle list (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`) carrying stdin and the two log files, so a shell that captures `ensure` or `ntfy-deploy install` sees EOF when the short-lived start process exits instead of staying blocked on a pipe the daemon inherited. The list owns its handle array until `CreateProcessW` returns; 0.6.16 passed a temporary pointer, so its start failed with `os error 87`, and that release is withdrawn. The daemon, arguments, working directory and logs are unchanged, and the Unix path is untouched. A Windows probe test opens an inheritable pipe, spawns through the same helper and asserts the child cannot hold it.

### Gate

* 891 workspace tests (890 run plus one ignored Linux fixture) and the two Windows-only probe tests; fmt and clippy clean; `v0.6.17` at `d22fdaf`, workflow run `47508177315`, eight assets.
* Live install from the Windows archive: the captured shell returns in 673 ms while the relay keeps running; the four executables and `native/ntfy.exe` match the archive and the pin; deploy status 0; smoke 10 of 10; front 2 of 2; Meshnet health 200.

## 0.6.16

Withdrawn: the handle-list start failed with `os error 87`; 0.6.17 carries the corrected start.

### Fixes

* `ntfy-relay ensure` starts the Windows daemon with an explicit handle list (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`) carrying stdin and the two log files, so a shell that captures `ensure` or `ntfy-deploy install` sees EOF when the short-lived start process exits instead of staying blocked on a pipe the daemon inherited. The daemon, its arguments, working directory and logs are unchanged, and the Unix path is untouched. A Windows probe test opens an inheritable pipe, spawns through the same helper and asserts the child cannot hold it.

## 0.6.15

### Changes

* The relay can own the ntfy process: `ntfy.native` in `ntfy-relay.json` names the pinned binary, the data folder and an idle window, and the relay writes the server config, starts, restarts and stops the child. `front` adds the phone-facing listener on the same port the phone already used; it tunnels while ntfy is up, answers 503 and never wakes on reads while it is down, and wakes on an authenticated write. Only a publish wakes ntfy; the SSE reader retries instead. Idle sleep stops ntfy after `idleMinutes` with no forwarded request and no publish, and 0 never sleeps. The relay's own publisher goes through the same wake gate.
* Each release archive carries the pinned ntfy 2.38.2 under `native/`, with its license. `ntfy-deploy install` verifies `rust/crates/native/ntfy-pin.json`, checks the archive and the extracted binary, places `native/ntfy.exe` or `native/ntfy` in the relay root and copies `LICENSE-ntfy`. Nothing is fetched at install or start; a release without the archive prints a warning and still installs.
* `remove` deletes the native binary and keeps the native data folder, so the auth database survives a reinstall.
* `ntfy-auth` accepts a `native` backend: a `native` block names the pinned binary and the `server.yml`, each CLI command runs that binary with `NTFY_CONFIG_FILE`, and `apply` starts the server once when `auth.db` is missing and stops it after the writes. `status` and `--dry-run` start nothing. The container backend is unchanged.
* A fresh `ntfy-deploy install` writes the native backend: `ntfy.server` on `127.0.0.1:8811`, an `ntfy.native` block, a `front` listener on the published port, and a native `ntfy-auth.json`. An existing root keeps its files; `install --migrate-native` moves a container root by rewriting only the backend keys.
* `ntfy-deploy apply`, `status` and `mode` read the native shape from `ntfy-relay.json`: they reconcile the Windows portproxy to `front.listen` on the deploy port, run no podman command, and count a 503 with `"healthy":false` as the front holding ntfy asleep. A front on another port, a non-loopback front, or an IPv4 front on Windows is refused with exit 2. The container shape is unchanged.
* `ntfy-relay status` reads the native shape: the four container rows are SKIP, `native` and `front` name the pinned binary and the listener, the Tailscale and portproxy rows use the front port, and an asleep front passes the health row with `asleep`. A sleeping front is not a subscription fault.
* `tools\rotate-token.ps1` reads the backend from `ntfy-auth.json`: a native root runs the pinned ntfy binary with `NTFY_CONFIG_FILE` for list, add, and remove, and the restart probe publishes through the front. The container path is unchanged.
* Native attachments are enabled: `server.yml` carries the deployment `baseUrl` and an `attachment-cache-dir` under `native/data/attachments`, with the 72 h, 1 GiB total and 40 MiB per-file limits. ntfy refuses an attachment directory without a base URL, so a root with no deploy config starts without attachments, and the relay restarts only its ntfy child when the deploy base URL changes.
* `e2e-smoke-tests/front.mjs` checks the native front: a raw WebSocket upgrade, a 16 MiB attachment round trip, and a second request answered while the first write wakes a sleeping ntfy.
* `node tools/update-ntfy-pin.mjs <version>` rewrites the pin from the upstream checksums and the extracted binaries; the release workflow uses it for the `ntfy_version` input and keeps the container image pin on the same version.
* `tools/stage-release.sh` and `tools/verify-release.sh` assemble and check the release archives; the new `Release check` workflow runs them on demand and uploads the archives without publishing.

### Fixes

* Audit round 2 re-read the code and every document claim against it: 40 of 42 findings are closed, and the two rejections are recorded in the plan. The fixes below carry the behaviour changes.
* `ntfy-relay mcp` re-reads `ntfy-relay.json` and the token on every `tools/call` and publishes to `http://<front.listen>` when a front exists, so a file send is an authenticated write that wakes ntfy, with no OpenCode reload.
* The ntfy child dies with the relay: a Windows job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` and `PR_SET_PDEATHSIG` SIGTERM on Unix; `stop` names the Windows `TerminateProcess` path, because the relay shares no console with the child.
* A native binary replacement hashes the new file at a temporary path, moves the current binary to `native/<binary>.previous`, renames the verified file into place and restores the previous copy if the rename fails; `remove` deletes it.
* The front caps open connections at 256 and refuses the next with 503 and `Retry-After`; an open tunnel holds the idle clock at zero, so the idle window starts when the last tunnel closes.
* The native health gate reads the JSON field, a lost health probe is retried before a second child starts, the pin carries one arch label, and the generated `server.yml` strips control characters.
* `run` exits 4 on a held lock; `ntfy-deploy status` probes by shape and counts the front's 503 with `"healthy":false` as asleep; the native auth path and behind-proxy follow the configured shape.
* Configuration reports a nested typo under `ntfy`, `opencode`, `adapter`, `adapter.model`, `routing`, `files` and `logging` by dotted name, and validates server URLs against the wire rules: whitespace, BOM, query, fragment and user info are refused.
* Asks and forms: a caller with no topic no longer matches a named record, a failed registry write is an error that keeps the record, registry writes are bounded by the read caps, and a repeated target id keeps one window slot.
* A long title is shortened before encoding, an attachment origin must match host and port, created files are owner-only, and the upload body is written back through `fs::write`.
* The Windows logon task names only the relay.

### Gate

* 891 workspace tests (890 run plus one ignored Linux fixture); fmt and clippy clean; `v0.6.15` at `a345eed`, workflow run `47503782636`, eight assets.
* Live install from the Windows archive: the four executables and `native/ntfy.exe` match the archive and the pin; `ntfy-deploy status` exits 0 with `status: ok` and both portproxy rows; smoke 10 of 10; front 2 of 2; Meshnet health 200.

## 0.6.14

### Changes

* Managed install: `ntfy-deploy install --no-autostart` removes both tasks and the startup script, writes `ntfy-relay-managed.json` as `{"version":1,"mode":"managed","by":"bridge"}`, stops a live relay and starts nothing; plain `install` deletes the marker and restores autostart. `ntfy-relay ensure` prints `managed` and starts nothing while the marker is present.
* `ntfy-relay run` exits 4 when another relay holds the lock, after logging `relay already running with pid N`.
* `ntfy-deploy status` is healthy only for HTTP 200 with `"healthy":true`, so a 200 with `healthy:false` exits 3.
* `ntfy-deploy install` writes the `relay` and `ntfy-container` bridge definitions under `<root>/bridge/`.
* The bridge relation page, the manual and the specsheet describe the managed shape, exit 4 and the health body check.

### Gate

* 760 workspace tests; `v0.6.14` tagged at `f8db7ad` on 2026-11-28.

## 0.6.13

### Changes

* `ntfy-auth` passes the bootstrap password to `ntfy user add` with `-e NTFY_PASSWORD` inside the container, so the password no longer appears on a host command line.
* The manual, the phone manual and the specsheet are corrected against the code: 79 claims in 23 files, including the C5 to C10 status rows, the stop envelope, MCP `isError`, the 741 test count, the build tools and the child log rotation. The site is rebuilt.

### Gate

* 741 workspace tests, fmt and clippy clean; `v0.6.13` at `e0c23ad`, workflow run `45718234515`, eight assets.
* Live install and smoke 8 of 8 after the cut.

## 0.6.12

### Changes

* Version-only cut: `package.json`, `rust/Cargo.toml` and the workspace member versions in `rust/Cargo.lock` move to 0.6.12; no source change.

### Gate

* Released as `v0.6.12`; the release was replaced by `v0.6.13` on the next cut.

## 0.6.11

### Changes

* Releases are cut by the `release` workflow. It bumps the patch version, optionally moves the ntfy pin and checksum, builds the windows-gnu, linux-gnu and linux-musl targets, builds the image, runs the workspace tests, commits and tags, publishes the one release with the binaries, the image tarball, `compose.yml`, `env.example`, `README-RELEASE.md` and `SHA256SUMS`, and deletes the previous release and tag. The fresh single-commit cut is dropped because the history is already public.
* ntfy moves to 2.38.2: the template amplification fix, the Go 1.27.4 security fixes, and the `X-Forwarded-For` rate-limit bypass fix. The image carries the stable `localhost/ntfy:server` tag, so a server change no longer touches the relay config.
* The image is built with Docker on the runner and saved as a compressed archive with both an OCI index and a docker manifest; `podman load` and `docker load` both restore `localhost/ntfy:server` and `latest`.
* The release `compose.yml` and `env.example` move into `container\`, and `release\README-RELEASE.md.in` holds the notes template.

### Gate

* 0.6.11 published by workflow run `45708812227` with eight assets; the Windows zip and image sums match a download.
* The released image loads in Podman, reports 2.38.2, and the live container was recreated from it; the live install moved to 0.6.11 (pid 17144, health 200); smoke 8 of 8.

## 0.6.10

### Changes

* `ntfy-deploy install` and `remove` probe the systemd user session with a second read-only call, `systemctl --user show-environment`, after `systemctl --version`. A host whose `systemctl` answers but whose user manager is not running now takes the no-autostart path: no unit is written, no enable or reload is run, the report carries `unit: skipped, no systemd user session (systemctl --user show-environment failed)` and the warning line, the relay still starts, and the last line reads `result: installed, without autostart`. Before this change the install failed at `daemon-reload` with exit 4 and left the relay stopped.
* The workspace and `package.json` move to 0.6.10.

### Gate

* 624 workspace tests, fmt and clippy clean; windows-gnu, linux-gnu and linux-musl release builds for all four binaries.
* glibc proof: the gnu install ran on Ubuntu with the normal uid and no user manager, printed the new skip line and warning, started the relay, and wrote no unit file; a dry run printed the same plan.
* Live install at 0.6.10 placed the four binaries, kept both configs, re-registered both tasks, and started pid 7460 with health 200 and 18 topics; the smoke suite passed 8 of 8.

## 0.6.9

### Changes

* The product icon is redrawn: 15 ten-pixel sky bands plus a thick horizon band, both hill ridges resampled with irregular relief, the upper hill graded through 8 bands into black, and the base graded through 6 bands from the hill brown to black. The moon carries a crescent shadow with blobs and outward tendrils, the sun sits behind the horizon band, and the frame radius drops from 10 to 6.
* `rust\assets\ntfy.ico` is re-cut from the art at 16, 24, 32, 48, 64, 128 and 256 px as PNG entries with transparent rounded corners, rendered headless by Firefox and masked in a build script.
* The workspace and `package.json` move to 0.6.9.

### Gate

* 622 workspace tests, fmt and clippy clean; windows-gnu, linux-gnu and linux-musl release builds for all four binaries.
* Released as `v0.6.9` on a fresh single-commit history (`4b78b94`) with eight assets; the live install re-registered both tasks with every startup row PASS, and a downloaded Windows zip matches its sum.

## 0.6.8

### Changes

* The published pages move to `docs\github-page-html-files\`: one themed HTML page per chapter and per specsheet page, generated by the markdown converter, with the three flow diagrams rebuilt on the current simpleflow template. `docs\index.html` is the site index in five sections (diagram pages, user manuals, setup, operation, reference), every link ends in `.html`, and the toolbar theme travels in every local link. `tools\build-docs-site.mjs` (`npm run site`) regenerates the set and fails on a missing link.
* The phone manual's tag table carries five columns, `tag`, `user`, `relay`, `opencode`, `effect`, so the rights of the three parties are read per tag.
* The workspace and `package.json` move to 0.6.8.

### Gate

* Linux workspace tests 622, fmt and clippy clean; windows-gnu and linux-musl builds for all four binaries.
* Live install at 0.6.8 started a relay with health 200 and 18 topics; CI and Pages green.

## 0.6.7

### Changes

* `ntfy-deploy install` and `remove` probe `systemctl` with a read-only `systemctl --version` and skip the systemd user units on a host without systemd, such as Alpine. The install writes no unit, runs no `systemctl`, reports `unit: skipped, no systemd (systemctl not found)` and `warning: no autostart and no watchdog, run ntfy-relay ensure after each boot`, still places the four binaries, and still starts the relay. Its last line reads `result: installed, without autostart`. `remove` skips the disable calls and the reload, deletes any unit file that is present, and keeps its other steps. A dry run runs the same read-only probe, so its plan matches the host. Spec 10.
* The workspace and `package.json` move to 0.6.7.

### Gate

* Linux workspace tests 622, fmt and clippy clean; windows-gnu and linux-musl release builds for all four binaries.
* Alpine 3.24.4 proof: the musl install reported the skip and warning lines and started the relay, `ntfy-relay status` read config, lock and state, and the MCP `send_file` published a file to the live server over TLS with the shared token.
* Live install at 0.6.7 placed four binaries, kept both configs, rewrote the script and both tasks, and started pid 14832 with health 200 and 18 topics.

## 0.6.6

### Changes

* Question form answers no longer pass through a relay grammar. `/answer` followed by any text cancels the newest pushed form with that text as its reason, through `DELETE /api/session/{session}/form/{form}?message=...` (`session.form.cancel`). The desktop form closes at once, the assistant reads the free text as the result of its question, and asks again when the text is not enough. No code, no field number, and no option mapping in the relay. The push keeps the question and its options and ends with `Reply with /answer and your answer in your own words.` Spec 09 section 14.
* `/answer` is a native verb beside `/allow`, `/always`, and `/deny`, listed in `/help`, and reserved against the control table.
* The workspace and `package.json` move to 0.6.6.

### Gate

* Linux workspace tests 620, fmt and clippy clean; windows-gnu release build for all four binaries.
* Live form round: `/answer 1 keep 2 any` cancelled a two-field form; the server state read `cancelled` with that message, the ack read `answer sent for Cancel probe`, and the push carried `Reply with /answer and your answer in your own words.`

## 0.6.5

### Changes

* Question forms can be answered from the phone. A pushed form is written to `ntfy-relay-forms.json` before its push and the push carries `Reply /answer <code> <field> <choice>, one message per field; /answer <code> send submits.` The field is the number the push printed; a choice field takes an option number, label, or value, a multiselect a comma list, a boolean yes or no, and a text field the rest of the message. Answers accumulate per form and are posted as `{"answer": {...}}` to `/api/session/{session}/form/{form}/reply`, which the live `/openapi.json` documents as `session.form.reply`. The form submits on the last field or on `send`; a 404 or 409 answers `already answered`, a 400 keeps the record and pushes the server reason. Spec 09 section 14; open work 10.12 closes.
* `/answer` is a native verb beside `/allow`, `/always`, and `/deny`, listed in `/help`, and reserved against the control table.
* The workspace and `package.json` move to 0.6.5.

### Gate

* Linux workspace tests 626, fmt and clippy clean; windows-gnu release build at 0.6.5.

## 0.6.4

### Changes

* The relay waits for its token file instead of exiting when the file is missing or shorter than ten characters. It logs one WARN, keeps its lock and its control endpoint, answers `stop`, and attaches the token within a second of the file appearing. A fresh root, `ntfy-deploy install`, and the logon chain therefore no longer end in `FAIL ntfy-relay: ensure exited 1`, and `ntfy-auth apply` reaches the running relay without a restart. Spec 10, spec 11, operations 7.2/7.8.
* `ntfy-deploy install` survives a previous name that a running MCP process holds as its own image. That file cannot be deleted, so the outgoing image moves to the next free `<stem>.previous.N.exe` and the report names it. `remove` deletes the numbered copies and reports a copy it cannot delete as `kept` instead of failing. Spec 10.
* The workspace and `package.json` move to 0.6.4.

### Gate

* Linux workspace tests 603, fmt and clippy clean; windows-gnu release build at 0.6.4 for all four binaries.
* Fresh-root proof in a scratch root with no token: `ensure` printed `started pid=4288` and exited 0, the log carried one WARN, the token file appeared and the relay logged `appeared, continuing` one second later without a restart, and `ntfy-admin stop` exited 0 and removed the endpoint file.
* Live install at 0.6.4 placed four binaries, used `ntfy-relay.previous.2.exe` because an MCP process held the canonical previous name, kept both configs, rewrote the script and both tasks, and started pid 9480 with health 200 and 18 topics. `ntfy-relay status` passed all eight rows; the smoke suite passed 8 of 8.

## 0.6.3

### Changes

* The logon chain no longer runs `ntfy-deploy apply`. The generated `ntfy-relay-startup.vbs` runs `podman machine start` and `ntfy-relay ensure`; the Linux startup unit runs `ensure`. The container returns through `unless-stopped` and `podman-restart.service`, so `apply` stays a deploy step and the boot path does not recreate the container. Spec 10, spec 06, operations 7.3.
* The workspace and `package.json` move to 0.6.3.

### Gate

* Linux workspace tests 597, fmt and clippy clean; windows-gnu release build at 0.6.3 for all four binaries.
* Live install at 0.6.3 placed all four executables, wrote the two-step VBS, registered both tasks with the new description, and restarted the relay as pid 6000; health 200 and 18 topics. A manual run through `wscript.exe` exited 0 with the relay already running.
* Linux proof on the 0.6.2 units: both units written and enabled, the watchdog and startup units exited 0, `ensure` stopped and restarted the relay, and `remove` kept the configs, token, state, journal and log.

## 0.6.2

### Changes

* The relay starts degraded when the OpenCode registration is missing or names a dead pid, instead of exiting 1. It logs one WARN, builds a placeholder client on `127.0.0.1:1` with a throwaway password, and the existing reload path picks up the registration when OpenCode appears. A logon start no longer fails while OpenCode is still booting, and the watchdog is no longer needed for that case.
* The workspace and `package.json` move to 0.6.2. Patches only: the second digit stays 6.

### Gate

* Linux workspace tests 597, fmt and clippy clean, windows-gnu release build; a dead and a missing registration both build the degraded client in the app tests.
* Live logon start at 10:47: the task exited 0 with no window; the relay started degraded on dead pid 4068, retried discovery and the event stream, rediscovered the service at 09:49:00Z, and subscribed 18 topics. Health 200 and the shortcut stayed absent; the 0.6.1 logon failure is fixed.

## 0.6.1

### Changes

* The Windows logon task no longer flashes two console windows. `ntfy-relay-startup` now runs the generated `ntfy-relay-startup.vbs` through `wscript.exe`; the script starts `podman machine start`, `ntfy-deploy apply`, and `ntfy-relay ensure` with hidden consoles, in that order. Podman's exit code is ignored because an already running machine reports an error; a deploy or ensure failure becomes the task result. The installer writes the script on install and deletes it on remove. Spec 10, operations 7.3.
* `ntfy-deploy remove --dry-run` reports `relay: would stop` instead of stopping the relay and exits 0 as a plan; it used to stop the live relay before printing the plan.
* The workspace and `package.json` move to 0.6.1.

### Gate

* Linux workspace tests 596, `cargo fmt --check` and `clippy --workspace --all-targets -D warnings` clean; windows-gnu release build at 0.6.1 for all four binaries.
* Live install at 0.6.1 placed all four executables, wrote `ntfy-relay-startup.vbs`, registered `ntfy-relay-startup` with one `wscript.exe` action, kept both configs and the variable, and restarted the relay as pid 13396 with health 200. A manual task run started the Podman, WSL, and deploy consoles hidden and exited 0; no visible window and no new Terminal window appeared. `remove --dry-run` lists the script deletion.

## 0.6.0

### Changes

* `ntfy-deploy install [--dry-run]` and `ntfy-deploy remove [--dry-run]` are the installer, a subcommand of the existing deploy binary rather than a fifth executable. Install copies the four release executables into the install root, skipping byte-identical files and keeping the outgoing image as `<stem>.previous.exe` (`.previous` on Linux); it sets `NTFY_RELAY_HOME` with `setx` when the value differs; and it writes `ntfy-relay.json` and `ntfy-auth.json` only when they are absent. `ntfy-deploy.json` stays with `mode`. Spec 10.
* The installer registers two Windows tasks from generated XML written as UTF-16 LE: `ntfy-relay-watchdog` runs `ntfy-relay.exe ensure` every five minutes, and `ntfy-relay-startup` runs at logon with `podman machine start`, `ntfy-deploy apply`, and `ntfy-relay ensure`. Both use the current account's interactive token, `IgnoreNew`, `StartWhenAvailable`, and a ten minute limit; `schtasks /Create /XML /F` makes a re-run the repair step. It deletes the old `ntfy startup check.lnk` and the installed script folder.
* On Linux the same command writes `ntfy-relay-watchdog.service` and its five-minute timer plus `ntfy-relay-startup.service` under `~/.config/systemd/user`, then enables both with `systemctl --user`.
* Install stops the relay through the installed `ntfy-admin stop`; exit 0, 1 (still running after the 15 s budget), and 3 (no relay) are accepted, and the pid named by the endpoint file is force-killed when it survives. `ensure` then runs with its output discarded, so a detached daemon cannot hold the installer's pipe. Remove stops the relay, deletes both tasks or disables both units, deletes the four executables and their `.previous` copies, and removes the variable; it keeps the configs, token, state, asks, journal, log, and `logs\`.
* The PowerShell launcher, watchdog, task setter, startup check, and the Linux shell scripts are deleted; `relay-windows-scripts` keeps the config examples and a README, `relay-linux-scripts` keeps a README. `tools\rotate-token.ps1` resolves the root, lock, config, server, and log itself and restarts through `ntfy-admin stop` and `ntfy-relay ensure`.
* The workspace and `package.json` move to 0.6.0.

### Gate

* Linux workspace tests 593, `cargo fmt --check` and `clippy --workspace --all-targets -D warnings` clean; windows-gnu release build at 0.6.0 for all four binaries.
* Live install from a staging folder: the four 0.6.0 executables placed, the 0.5.1 relay and admin kept as `ntfy-relay.previous.exe` and `ntfy-admin.previous.exe`, both tasks registered, the variable kept, the shortcut and the installed script folder removed, and the relay restarted as pid 11248 with health 200 and 18 topics. `ntfy-relay status` printed eight PASS rows. A dry run listed the planned placements and wrote nothing; unit tests cover the byte-identical path.

## 0.5.1

### Changes

* `ntfy-relay status` prints the startup-check rows after the relay rows: `podman-binary`, `podman-machine`, `container-present`, `container-health`, `tailscale-serve`, `loopback-portproxy`, `relay-root-clean`, and `https-health`, each PASS, FAIL, or SKIP in the startup log's shape. The command stays read-only: it starts and repairs nothing and exits 0 as a report. Spec 06.
* The rows live in `app\src\status_checks.rs` with a command seam for tests. `NTFY_PODMAN_BIN`, `NTFY_TAILSCALE_BIN`, and `NTFY_HEALTH_URL` are honored as in the startup check; the health probe is one GET with an 8 s timeout against the same URL the startup check uses. A dependent row reports SKIP when the podman binary or machine is unavailable; Linux reports the machine row as native and skips the portproxy.
* The startup check keeps its actions until the installer lands: it still starts the machine and the relay. `status` only reports.
* The workspace and `package.json` move to 0.5.1. Spec 06, `startup.md`, operations 7.9, the bridge chapter, and the tree follow.

### Gate

* Linux workspace tests 567, `cargo fmt --check` and `clippy --workspace --all-targets -D warnings` clean; windows-gnu release build at 0.5.1 for all four binaries.
* Windows: the 0.5.1 exe read the live config and reported `lock ... pid=2716 alive`, eight PASS rows, and exit 0. With `NTFY_PODMAN_BIN` pointing at a missing file and `NTFY_HEALTH_URL` at a closed port, the same run printed `FAIL podman-binary`, three SKIP rows, `FAIL https-health`, and still exited 0.

## 0.5.0

### Changes

* `ntfy-relay ensure` is the one-shot watchdog step. It prints `running pid=<n>` and exits 0 when the lock names a live relay image; otherwise it starts the daemon detached from itself, with stdout and stderr appended to `<root>\logs\relay-stdout.log` and `relay-stderr.log`, and waits up to 60 s for the lock. A child that exits first is reported at once, with the exit status. It writes one line to `<root>\logs\relay-ensure.log` per start or failure and nothing while the relay is alive. Spec 06.
* The scheduled task `ntfy-relay-watchdog` names `<root>\ntfy-relay.exe ensure` directly instead of `wscript.exe relay-watchdog.vbs`; the windowless binary needs no wrapper for a hidden start. `set-relay-watchdog.ps1` repoints the existing task in place and sets the working directory to the install root.
* The endpoint runtime file is named `ntfy-relay-endpoint.json`. It shared `ntfy-relay-control.json` with the command table, so a hard kill left a runtime file that the next start read as a table and refused; the relay now removes a legacy runtime file from the table path before it loads the table. The CLI and spec 12 follow the new name. Spec 12.
* The workspace and `package.json` move to 0.5.0.

### Gate

* Linux workspace tests 556, `cargo fmt --check` and `clippy --workspace --all-targets -D warnings` clean; windows-gnu release build at 0.5.0 for all four binaries.
* Live: 0.4.1 stopped and kept as `ntfy-relay.0401-live.exe`; relay and admin 0.5.0 installed. `ensure` started pid 4824 after retiring the legacy runtime file, then pid 2716 after the early-exit change; `ntfy-admin status` read the endpoint file with 18 topics; health 200. The task was repointed, enabled, and run once with the relay up: action `ntfy-relay.exe ensure`, result 0, no new ensure line. `relay-ensure.log` shows both starts; a failed start during the upgrade was reported after the full 60 s, which the early-exit change fixes.

## 0.4.1

### Changes

* Outbound scope follows a control root change without a restart. Discovery keeps the live `projectRoots` list in a shared `core::topic::ProjectRoots` with a change counter; the outbound session resolver drops its session cache when the counter moves, so a newly covered project stops being denied and a removed root stops publishing at once. Spec 12.
* `ntfy-relay mcp` re-reads the relay config on every `send_file` call and takes `projectRoots` from it, so a running MCP process follows a root change too; a config read failure refuses the send instead of using a stale list.
* `ProjectRoots` and its change test live in `core`; the resolver tests cover a root added after a cached denial and a root removed after a resolved topic. The workspace and `package.json` move to 0.4.1.

### Gate

* Linux workspace tests 548, `cargo fmt --check` and `clippy --workspace --all-targets -D warnings` clean; windows-gnu release build at 0.4.1 for all four binaries.
* Live: 0.4.1 replaced 0.3.0 as pid 9208, `ntfy-relay.0300-live.exe` kept as the rollback copy. `ntfy-admin remove` of the only root logged `topics now 0` and `control roots remove ... roots=0 topics=0`; the turn that ended after it logged `outbound skipped session ...: project is outside projectRoots`; `add` restored the root as `roots=1 topics=18` with `subscribed` in the same process, and health stayed 200. Watchdog was disabled for the install and is Ready again.

## 0.4.0

### Changes

* `ntfy-admin` is the console front end for the control endpoint: `topics`, `add <folder>`, `remove <folder>`, `status`, `stop`, and `mode <name>`, with `--json` for the raw envelope. It prints one `label: value` line per item and exits 0 ok, 1 refused or failed, 2 usage, 3 no running relay, 4 platform command failed. Spec 12.
* The CLI resolves the install root like the relay (`NTFY_RELAY_HOME`, else the binary directory), checks the control-file pid before a request, and repeats the request once on a 401 so a restarted relay is picked up. `stop` waits up to 15 s for the pid to exit. `add` and `remove` print the roots and topics the relay returns.
* `mode` asks the relay for the plan, prints it, and runs the returned deploy path in the current console; the portproxy step needs an elevated shell on Windows, and a refused run exits 4. `mode --json` stops at the plan and runs nothing.
* `control` gains `process::pid_alive`, shared by the lock, `status`, the OpenCode client, and the CLI; `app::lock` no longer carries its own copy. The response data types gain `Deserialize`, and `ModePlanData::mode` carries the typed `Mode`.
* The Windows version resource gains `CompanyName` and `LegalCopyright`, so the Details tab in file properties is complete on every binary.
* New crate `rust\crates\admin`, package `ntfy-relay-admin`, binary `ntfy-admin`, installed beside the relay. The workspace and `package.json` move to 0.4.0.

### Gate

* Linux workspace tests 545, `cargo fmt --check` and `clippy -D warnings` clean; windows-gnu release build at 0.4.0 for all four binaries. Live admin against the 0.3.0 relay: `status` and `topics` read pid 9120 and 18 topics, add and remove of a scratch folder moved the root count 1 to 2 to 1 with 18 topics, a covered add answered `FAIL covered` with exit 1, `mode tailscale --json` returned the plan, a bad mode exited 2, and an empty root exited 3 with `no running relay`. With the watchdog disabled, `stop` ended pid 9120 and removed the lock and control file; the wrapper then started 0.3.0 again as pid 16928 with 18 topics and health 200, and the watchdog was re-enabled. The relay was not rebuilt.

## 0.3.0

### Changes

* The daemon serves a loopback control endpoint on `127.0.0.1` with an OS-assigned port: `GET /v1/topics`, `POST /v1/topics/add` and `remove`, `GET /v1/status`, `POST /v1/stop`, and `POST /v1/mode/plan`. Every request carries the per-process bearer token from `ntfy-relay-control.json`; the header cap is 8 KiB and the body cap 16 KiB. Spec 12.
* A topic edit rewrites `projectRoots` through a temporary sibling, validates the whole document, and reruns discovery before it answers. Removing the last root is allowed, so `projectRoots` may be empty and the loader accepts that state.
* The `control` crate gains the listener and its framing tests; `app` gains the routing table, the call bridge, and the atomic config write. `ntfy-admin` is the next build.

### Gate

* Linux workspace tests 524, `cargo fmt --check` and `clippy -D warnings` clean; windows-gnu release build at 0.3.0.

## 0.2.0

The version line restarts at 0.2.0; earlier entries keep their numbers.

### Changes

* The Windows release binary is built windowless (`windows_subsystem`), so a scheduled start creates no console window. `mcp` stdio and `status` output work through inherited pipes; a foreground daemon receives no Ctrl+C. Spec 06 records the decision and the per-OS stop path; `docs\startup.md` gives the Windows pid stop and the Linux SIGTERM stop.
* Install root moved from the checkout to `%LOCALAPPDATA%\ntfy-relay` with the user variable `NTFY_RELAY_HOME`; the MCP registration, launcher fallback, smoke token lookup, and docs follow (`2fa1a98`).
* `relay-windows` renamed `relay-windows-scripts` with a README; `relay-linux-scripts` added; the scheduled task and the logon shortcut point into the install root (`5cd4ab8`).
* `e2e-smoke-tests\` adds a dependency-free Node suite with Windows and Linux wrappers, 8 checks against the live server (`ea38c2e`).
* `PLAN.md` is deleted; `audit\` stays local.

### Gate

* Binary built at 0.2.0, resource version 0.2.0, PE subsystem 2, MCP `serverInfo` 0.2.0. MCP `initialize` and `tools/list` answered over redirected stdio; `status` printed through a pipe. Live smoke 8 of 8 on Windows; startup check 10 of 10; health 200. No Rust logic change, so the workspace tests were not rerun.

## 0.14.11

### Changes

* `docs\bridge-relay-relation.md` is a new chapter: the division of work, the start and stop order, the routing choice, and the administrative state. It is linked from `docs\index.md`.
* The relay's observable surface is corrected in the chapter and in spec 00: `ntfy-relay status`, the lock file, the state file, the log, and the config. The relay serves no HTTP; `/v1/health` belongs to the ntfy container and `service.json` to OpenCode.
* `docs\operations.md` drops "provisional" for the division of work and limits the fixed stop order to the relay step.

### Gate

* Links and ASCII over 29 markdown files; secrets 0 over 171 files (2 binary skipped). No code change; no binary rebuilt.

## 0.14.10

### Changes

* The three flow pages are rebuilt on the current simple-flow shell: nine themes in two foldouts, the 108 px grid with baselines at +26, +44 and +59, one focus card per diagram, up to two accent connectors, loop lanes and the tag geometry.
* The inbound page now shares the same shell. Every diagram carries a rule line and a tag. The commands page keeps the command and tag tables below its two diagrams.

### Gate

* Flow validator: 375 checks on inbound, 356 on commands, 221 on ask, 0 failures. Links, ASCII, tlds, secrets pass. No code change.

## 0.14.9

### Changes

* `PLAN.md` and `audit\` are local only: added to `.gitignore` and removed from the index, with the files kept on disk.
* Docs references now say "the local audit"; the README layout and `docs\tree.md` no longer list the folder.

### Gate

* Links and ASCII over 28 markdown files; secrets 0 over 170 files (2 binary skipped). No code change.

## 0.14.8

### Changes

* README: the relay is named as the only holder of the ntfy token, in the intro, the runtime table and the boundary section.

### Gate

* Links, ASCII, tlds, secrets pass. No code change.

## 0.14.7

### Changes

* README: the phone question reply format is described as not yet implemented, in the intro and the phone commands section.

### Gate

* Links, ASCII, tlds, secrets pass. No code change.

## 0.14.6

### Changes

* README intro is a bullet list: push out, push back, commands, permission asks, questions, tags and the boundary. The two-way path is the lead.
* The runtime table holds the container, relay, phone and OpenCode; the one-shot table holds only `ntfy-deploy` and `ntfy-auth`, and names `ntfy-relay` as the only service binary.
* The boundary section states both directions: OpenCode has no ntfy token, and the relay drives OpenCode through the local API.

### Gate

* Links, ASCII, tlds, secrets pass. No code change.

## 0.14.5

### Changes

* README rewrite. The runtime elements and the three binaries come first, the OpenCode-to-ntfy boundary is stated, and install, phone commands and operations are separate from the development section.
* Repository layout, protocols and build commands moved to the end, before the license.

### Gate

* Links, ASCII, tlds, secrets pass. No code change.

## 0.14.4

### Changes

* New `docs\index.html`: the front page for the three flow pages. Three cards carry a title, one line of description and a small diagram glyph; each card opens its page. The top bar, the nine themes and the print view are the template's, unchanged.
* `docs\.nojekyll` keeps the branch site on the HTML page instead of the Jekyll build of `docs\index.md`.
* `docs\index.md` and `docs\tree.md` list the front page.
* `README.md` carries a 760 px screenshot of the front page under `Diagrams`, and it links the Pages site.
* The deploy mode tests build the meshnet example address from octets, and `tools\secret-scan.allow` no longer lists the phone address; the tree scan passes without it.
* Repository and package name: `ntfy-opencode-relay`. The public repository starts from the sanitized tree as a fresh history.
* Published as `chezhenkie/ntfy-opencode-relay`: one commit, `npm run secrets --history` 0 over 177 blobs, Pages live at https://chezhenkie.github.io/ntfy-opencode-relay/. The tag and the release assets stay open.

### Gate

* Shell style and both scripts byte-equal to the template; ASCII, LF, three resolving links; light and dark checked in a browser. No code change.

## 0.14.3

### Changes

* `docs\ntfy-flow.html` is now `docs\inbound-outbound-message-flow.html`, and its browser title and heading follow the name. The commands page carries the browser title `commands and tags flow`.
* The commands page puts the tag table beside the command table: seven tags, what each one means, and who can use it. `lock` and `question` name your part; the rest are relay-only.
* New `docs\ask-and-permission-flow.html`: the agent ask, the 15-second delay before the push with the desktop answer beside it, the lock-tagged push, the code reply, and the allowed or denied outcome. Linked from `docs\index.md` and listed in `docs\tree.md`.
* Flow page headings follow `subject: outcome`; the paired slogan under the slash diagram is gone.

### Gate

* Flow validator: commands 396 checks, ask 226 checks, 0 failures. Links and ASCII over 36 markdown files, tlds 1285, secrets 0 over 176 files (1 binary skipped).

## 0.14.2

### Changes

* New `docs\commands-and-tags-flow.html`: one page, two diagrams. The first runs a phone slash command through the project topic and the relay control table to OpenCode and back as a short ack; the second routes plain text to one chat and shows the tags on the reply. The command table and the tag explanation sit below both. Linked from `docs\index.md` and listed in `docs\tree.md`.
* No code change.

### Gate

* Local: flow validator 396 checks, 0 failures; links and ASCII over 36 markdown files, tlds 1285, secrets 0 over 175 files (1 binary skipped).

## 0.14.1

### Changes

* Audit: the permission matrix's last open row, a UI-driven ask, now has a live record. A TUI shell call for `net user` raised the ask, the relay pushed it after the 15 s grace as code `5db4`, the phone reply `/allow 5db4` was accepted, and the call completed. `audit\permission-case7-0.14.0.md` holds the `/api/event` frames, the register and reply lines, and the empty session permission list; `docs\open-work.md` 10.2 is marked complete.
* No code change.

### Gate

* Local: links and ASCII over 36 files, tlds 1285, secrets 0 over 174 files (1 binary skipped).

## 0.14.0

### Changes

* One credential: `phone` is the only principal, with one ACL row `*` rw. `system` and `admin` are removed, the per-topic rows are folded into the wildcard, and `bin\ntfy-relay\ntfy-token.txt` is the only token file. The relay and the MCP read it; the app keeps its copy. No password is used and the web UI has no login. A new subscription needs only a topic name.
* New `auth` crate, package `ntfy-relay-auth`, binary `ntfy-auth`: `apply` and `status` for the one principal, its `*` row, and the token file. The config is `ntfy-auth.json` in the relay root; unknown fields and bad values fail. `apply` is idempotent, writes the token `0600` on Unix, prints no secret, and never revokes; `--dry-run` changes nothing. Exit codes 0/2/3/4. `tools\rotate-token.ps1` is phone-only.
* Multi-root: `projectRoots` accepts several folders. Each folder name is a topic; discovery keeps the newest 150, and a duplicate folder name keeps the more recently active project with a warning. The outbound overflow notice no longer falls back to the first root when several are configured.
* Docs: operations 7.2 and the config table, spec 01 section 4 and the multi-root rule, spec 09 registry scope, and spec 11 for the auth bootstrap; the README, phone manual, troubleshooting, and the Ubuntu and Podman pages follow the single-token rule.

### Gate

* 485 tests, fmt and clippy clean. The auth crate carries 28 of them.
* New binary: `bin\ntfy-relay\ntfy-auth.exe`, 1,540,385 bytes, sha `a6b81ba8af094fa45506f60fdcdda16ec6e1a19ff31307bec8aaaa27b3c6671f`, reporting 0.14.0 with the icon and version block. Live `status` reports the user, the `*` row, and the token as listed; `apply` and `apply --dry-run` report kept only and change nothing.
* After one OpenCode reload, both project MCP clients are `connected`. A Foton `send_file` published `README.md` with the `oc-out,oc-manual` tags, and the phone-side ack read `Sent: README[.]md, 12785 bytes.` No auth error was logged.
* Live: relay 0.14.0 on roots `ntfy-proj` and a frontend project; two topics subscribed; three queued phone messages accepted and prompted within 80 ms; six recent turn messages backfilled; the replies reached the phone.

## 0.13.4

### Changes

* The image builds from the tracked context alone. A fetch stage in `container\Dockerfile` downloads the pinned ntfy release tarball, checks it against `NTFY_SHA256`, and copies the unpacked binary into the final stage. The hand-downloaded binary and tarball in `container\` are removed, their `.gitignore` entries along with them, and `.dockerignore` keeps a new hand download out of the context.
* `tools\build-image.ps1` reads `NTFY_VERSION` from the Dockerfile and derives the tag from it, so tag and pin cannot drift. It builds `container\` in place instead of copying a context to `temp\image-build`, and the `Get-FileHash` / `PSModulePath` step is gone.
* Image scheme recorded in spec 10: reference `localhost/ntfy:<ntfy version>` plus `latest`, no registry, a `podman save` archive per claimed architecture, and amd64 as the claimed architecture because the base digest and release checksum pin it. Docs: binaries 1.2 and 1.4, windows-podman 2.3 and 2.4, ubuntu 3.2, operations 7.1, the README license note, and 10.5 marked done.

### Gate

* Local: build from the tracked context, image `33df141d4f44`, arch amd64, user 1000:1000, healthcheck present, `ntfy --version` reports 2.37.2, 85,318,819 bytes.
* Clean-host path: `podman save --format docker-archive` produced `temp\image-release\ntfy-image-2.37.2-amd64.tar` (85,334,528 bytes, sha `08ec36d441aaa52586f3979480aa4479411c283ceda89b401496d92bf2493a85`); the container and every `localhost/ntfy` tag were removed; the archive was loaded; `ntfy-deploy apply` recreated the container; health 200 on loopback and HTTPS; a second `apply` reported `reused`; relay pid 8688 unchanged and resubscribed at 19:23:19.
* Links and ASCII over 33 files, tlds 1285, secrets 0 over 162 files (1 binary skipped).

## 0.13.3

### Changes

* README rewritten as an entry point: what the project is, the three runtime parts and the topic that links them, the route of a message, protocols, requirements, quick start, checks, layout, and license. Version history and crate-by-crate status moved out to specsheet 03 and 06, operations 7.9, and this file.
* Quick start publishes with `bin\ntfy-relay\ntfy-system-token.txt`. The earlier text read the phone token under a system-token comment.
* Layout names `audit\`, `docs\specsheet\`, and `e2e-smoke-tests\`, so it matches the tree after 10.8.
* Docs: 10.4 marked done in `docs\open-work.md`. No code change.

### Gate

* Links and ASCII over 33 files, tlds 1285, secrets 0 over 162 files (1 binary skipped).

## 0.13.2

### Changes

* The Windows binaries carry the product icon and a version block. `rust\assets\ntfy-icon.svg` is the art source; `rust\assets\ntfy.ico` holds 16, 24, 32, 48, 64, 128, and 256 px entries with slightly rounded corners. A shared build script, `rust\build\win-resource.rs`, writes the resource from that icon and the version in `package.json`, compiles it with `windres` for windows-gnu, and links it into `ntfy-relay.exe` and `ntfy-deploy.exe`, so every release build embeds both.
* File properties show FileDescription, FileVersion, ProductName, ProductVersion, InternalName, and OriginalFilename, and Explorer uses the icon for each binary. An MSVC build uses `rc.exe` when it is on PATH and otherwise builds without the resource, so CI test builds stay green; the release build is windows-gnu.
* Docs: the tree lists the assets, the shared build script, and both `build.rs` files.

### Gate

* Local: release build for `x86_64-pc-windows-gnu` in WSL; `ntfy-relay.exe` 11,552,611 bytes and `ntfy-deploy.exe` 1,740,620 bytes; both report version 0.13.2 and expose the icon through the shell.
* Checks: fmt, clippy, 457 tests, links and ASCII over 33 files, tlds 1285, secrets 0 over 162 files (the icon is the one binary skipped).

## 0.13.1

### Changes

* New `docs\switching-networks.md`, the operator manual for `ntfy-deploy mode`: what a switch changes, prerequisites, the menu and named targets, the phone URL per path, verification, rollback, a failure table, and exit codes. Linked from the manual index, spec 10, and operations 7.1.
* No code change.

### Gate

* Local: links and ASCII over 33 files, tlds 1285, secrets 0 over 158 files.

## 0.13.0

### Changes

* `ntfy-deploy mode` adds the one-command network switch. With no target it prints the detected paths as a numbered menu; `mode tailscale`, `mode nord`, and `mode lan` select directly; `--dry-run` prints the document and the plan and writes nothing. An unavailable target exits 2 and names what was detected.
* Detection reads interface addresses from `netsh interface ipv4 show addresses` on Windows, from `ip -4 -o addr show` plus the default route on Linux, and the node name and IPv4 from `tailscale status --json`. A stopped VPN or a missing tool removes its entry; it is not an error. A Nord address outside `100.64/10` is offered with a note that Meshnet peers use that range, and Tailscale plus Meshnet are flagged as sharing `100.64/10`.
* The command writes `ntfy-deploy.json` with the chosen mode, base URL, `behindProxy`, and `vpn.ip`, proves the exact text parses and validates, applies it through the existing path, and prints the phone server URL. `apply` and `status` still never write the config.
* `DeployConfig` gains a canonical serializer; the written document keeps the field order and shape of the example file.
* Docs: spec 10 commands, tests, acceptance, and non-goals; operations 7.1; network, https rollback, windows-podman, ubuntu, tree, README.

### Gate

* Local: fmt, clippy `-D warnings`, 457 tests on Linux (59 in `deploy`), links and ASCII pass, tlds, secrets 0.
* Live: deploy binary 1,687,368 bytes, sha `edb50c8d372d282f2ea40cef7f56d83a859afe2151f506e09ddf4d822fa7d82c`; `mode tailscale --dry-run` printed the document and plan; the interactive `mode` wrote a byte-identical config and reused the container at health 200; `mode nord` exits 2 while Meshnet is off; `status` reports ok.

## 0.12.1

### Changes

* `ntfy-deploy apply` now compares content, not just the tag. Before reusing a container it reads the container image ID from `podman inspect` and the local image ID for the configured reference, and recreates when they differ. A rebuild that keeps `localhost/ntfy:2.37.2` is therefore rolled out by the next `apply`; previously it reported `reused` and left the old image running. When either ID is unavailable the reference comparison alone decides, which keeps the old behaviour as a fallback. `--dry-run` prints the added `podman image inspect` line.
* `tools\build-image.ps1` resets `PSModulePath` to the machine and user values when `Get-FileHash` is not resolvable, so a Windows PowerShell 5.1 launch from a pwsh parent shell no longer fails on the checksum step.
* Docs: spec 10 and operations 7.1 describe the image ID rule. No relay code changed.

### Gate

* Local: fmt, clippy `-D warnings`, 447 tests on Linux (49 in `deploy`), links and ASCII pass, secrets 0.
* Live: deploy binary 1,628,720 bytes, sha `dd06212db5869587c8984b37b335697cced1fc15823f3ace95a84a17d90f56d0`; `apply` reports `reused` with container and tag both at `6c7427154d80`; `--dry-run` prints the image check; a direct launch of `build-image.ps1` from pwsh rebuilt the same image ID with no error. Relay binary unchanged.

## 0.12.0

### Changes

* New `deploy` crate, package `ntfy-relay-deploy`, binary `ntfy-deploy`: `apply` and `status` for modes `proxy`, `vpn`, and `lan`. The config is `ntfy-deploy.json` in the relay root; unknown fields and modes fail. `apply` validates, reuses a matching healthy container, otherwise recreates it with `NTFY_BASE_URL` and `NTFY_BEHIND_PROXY`, waits for loopback `/v1/health`, and reconciles the Windows portproxy. The Windows loopback bridge is ensured before the health wait; the VPN entry changes after it. `--dry-run` prints the plan and changes nothing. Exit codes are 0 ok, 2 invalid config, 3 unhealthy, 4 platform command failed.
* Relay contract: `ntfy.server` is `http://127.0.0.1:<port>` in every mode. A mode switch never edits the relay config, restarts the relay, or changes the token.
* Attachments: the relay accepts the deployment `baseUrl` host as well as the server host. It reads only `baseUrl` from `ntfy-deploy.json` at each attachment fetch and fetches that hop through the configured server base, so no plaintext connection goes to the mesh or LAN address and a switch needs no restart. A missing or invalid file leaves the server host only.
* Image contract: `container\server.yml` no longer bakes `base-url` or `behind-proxy`; `tools\build-image.ps1` builds the tracked context without rendering. Every deployment supplies both values at container creation.
* Windows: loopback portproxy in every mode, VPN entry added only in `vpn` and removed otherwise, `netsh` failure is exit 4. Linux: `proxy` publishes on loopback; `vpn` and `lan` publish on all interfaces so the relay's loopback path stays reachable.
* Docs: spec 10, spec 00, operations 7.1, windows-podman, ubuntu, network 4.5, https 5.4 and 5.8, tree, README, and open-work 10.5 describe the crate and the env-at-creation contract.

### Gate

* Local: fmt, clippy `-D warnings`, 443 tests on Linux (45 in `deploy`), links 32, secrets 0 over 146 files.
* Live: relay build 11,529,962 bytes, sha `5cbbdce662dc0a1410ab879b42a8b2e199ea5644a925dc6a6a2d85f1e5367ab5`, pid 8608, config `http://127.0.0.1:8810`, `subscribed`, MCP `connected`. `ntfy-deploy apply` recreated the container with the env pair and reported health 200; the second apply reused it; `status` is ok. HTTPS health 200 and a `ntfy-probe` publish 200. The VPN config reports the missing entry as unhealthy (exit 3), and the Windows and Linux dry-runs match the mode table.

## 0.11.0

### Changes

* Routing is derived, not stored. The per-topic pin is gone. `resolve_session` is replaced by a pure resolver in `rust\crates\inbound\src\routing.rs` that ranks a live snapshot: a one-shot pending target, then the previous target inside a 10-minute continuity window, then the session with the newest activity. Activity is the later of `time.viewed` (desktop use) and `time.updated` (any message). Child sessions are excluded. Ties break on running, then the previous target, then id, so one snapshot always resolves to one session.
* The failure this removes: a pin set on 2026-11-12 routed three phone texts on 2026-11-14 to that session while the desktop worked in a newer one, and only an `/auto` or an id-bearing `/to` could recover. A hint outside its window is now ignored, so no stored decision outlives the evidence.
* State: `pins` is replaced by `targets` with `last`, `lastAt`, `pending`, `pendingAt`. An old `pins` field is ignored and dropped on the first write; no migration step. Target rows are capped like topic rows.
* Commands: `/to` with no argument pushes numbered titles and keeps the list for 10 minutes; `/to 2` or `/to <title fragment>` sets the one-shot target. `/new` targets the session it creates. The pending target is consumed by the next accepted prompt or expires after 10 minutes. `/auto` clears it. No command takes a session id. `/sessions` prints numbers and titles; `/status` prints `target` instead of `pin`.
* Adapter: `SessionApi::session_signals` carries `time.viewed` and `parentID`; the default implementation keeps harnesses without those fields on `updated` only. `pin_session`, `get_session`, `PinRequest`, and `PinSink` are removed. The control capability names `session.pin` and `session.auto` stay as the command gates.
* Live-test fixes: continuity now yields when any other session was active after the previous prompt, so a 10-minute hint cannot hold a chat the desktop left. Hint timestamps come from the wall clock; the control engine's monotonic clock stays on confirm and cooldown arithmetic, so `pendingAt` is epoch milliseconds and the one-shot target actually fires. An opened-but-idle chat is not a target: OpenCode writes `time.viewed` on input, not on focus, and an empty TUI `/new` draft has no server session until its first prompt.
* Docs: specs 01, 02, 03, 04, 07, 09, and 10, operations, the phone manual, and troubleshooting describe the resolver and the bounded hints.

### Gate

* Local: fmt, clippy `-D warnings`, 394 tests on Linux, links and ASCII 32 files, secrets 0 over 146 files.
* Live: binary 11,499,238 bytes, sha `3e41408e2d899f36e0765a9d96c186f56d87b5dc53f73dfc4f888e008f101323`, pid 19448, loopback `/v1/health` 200, `subscribed`, MCP `connected` after reload, state `targets` written with epoch `pendingAt`. Phone matrix in `audit\relay-target-0.11.0.md`: plain text follows the last desktop message, `/new` from the phone creates the session and the next text arrives with `source=pending`.

## 0.10.0

### Changes

* Relay root: the daemon and the MCP server read and write only `bin\ntfy-relay\` on Windows. The config, the system and phone tokens, the state, the asks registry, the seen journal, and the log moved out of `~/.config/opencode` and `~/.local/state/opencode`. The stale lock, the corrupt state backup, and the dead plugin config `notification-ntfy-with-questions.json` were deleted.
* Resolution: `NTFY_RELAY_CONFIG`, else `<install root>/ntfy-relay.json`; the root is `NTFY_RELAY_HOME` or the directory that holds `ntfy-relay.exe`. The default token, state, log, and control-table names are plain files in that root. There is no fallback to the old paths.
* `relay-config.ps1` derives the root from `NTFY_RELAY_HOME`, `NTFY_RELAY_BIN`, or `bin\ntfy-relay\`; the `relay.binary` key is no longer read. `rotate-token.ps1` writes the consumer token into the root. `startup-check.ps1` adds `relay-root-clean`, which fails when an `ntfy*` file exists under the OpenCode config or state directory.
* Docs name the root. Spec 01 and spec 03 carry a path note for their older examples; spec 10 records the migration as executed. The spec 10 examples use a documentation VPN address instead of a host address.
* README states the runtime properties in ten bullets, starting with the relay boundary. Spec 00 adds the design rules: the framework never talks to ntfy, three runtime entities, one host-side publisher, framework access only through its API, and loopback on every mode switch. Spec 08 cites rule 1. Spec 10 names the deployment modes `proxy`, `vpn`, and `lan` and requires the inbound attachment host check to accept the deployment base URL.

### Gate

* Local: fmt, clippy `-D warnings`, 388 tests on Linux, TLD 1285, links 31, secrets 0 over 145 files.
* Live: binary 11,441,924 bytes, sha `8ba63a6fc6f2a56b7ffcf3dc9e6fc8bf4a4c28bbe2c445e2bcab55dbcb1950bd`, pid 7836, loopback `/v1/health` 200, MCP `connected`. `startup-check.ps1` passes process, heartbeat, container, loopback portproxy, and `relay-root-clean`. Tailscale reported `NoState` during the gate, so `tailscale-serve` and the HTTPS health check failed and were not verified; the same endpoint passed before the migration.

## 0.9.0

### Changes

* Permission replies are bound to the ask that was pushed. The relay writes a registry record with the session id, request id, session title, and push time before publishing the push, and appends a short code line: `Reply /allow <code>, /always <code>, or /deny <code>; with one ask, /allow is enough.` The code is the first 4 lowercase hex characters of the request id's sha256, extended to 5, 6, or 7 only on collision.
* `/allow`, `/always`, and `/deny` take an optional code, with or without `#` and in any case. Without one they answer the newest ask. The reply path no longer reads the pin, the routing preference, the active map, or session recency; the pin routes text prompts only. A successful ack names the session title and the code, for example `approved once in Fix links (3f2a), 2 more pending`.
* Registry `~/.local/state/opencode/ntfy-relay-asks.json`: compact JSON, version 1, mode 0600, 512 records, oldest pushed evicted. A persist failure suppresses the push and retries on the next tick; three failures drop the entry with one error line. A failed publish removes the record.
* A desktop answer (`permission.replied`) removes the record and keeps an in-memory tombstone for 15 minutes, so a late phone reply acks `already answered in <title> (<code>)`. A 404, 409, or an already-answered 400 removes the record too; other 4xx and 5xx keep it for a retry.
* `/status` adds `asks <n>` after the pin. The native help text names the optional code. A missing or corrupt registry file starts empty after quarantine and never blocks startup.

### Gate

* Local: fmt, clippy `-D warnings`, 387 tests on Linux (was 352), TLD 1285, links 30, secrets 0 over 143 files.
* Live: swapped to the 0.9.0 build (rollback `bin\ntfy-relay\ntfy-relay.080-live.exe`), MCP `connected`, `startup-check.ps1` all PASS. The seven-case matrix is in `audit\permission-reply-0.9.0.md`: cases 1 to 6 pass, including an unrelated pin, newest default, `#CODE` and uppercase, a desktop answer tombstone, restart persistence, and the empty registry message. The UI-driven ask case stays open.

## 0.8.1

### Changes

* Tooling: `tools\secret-scan.mjs` scans tracked files and reachable blobs for tokens, credentials, tailnet names, and real absolute paths; `npm run secrets` is the tree gate and CI runs it. `tools\secret-scan.allow` holds the example host and the fake test credentials.
* Fixtures and docs: the captured project list, session titles, tool command, and question are synthetic; paths use the example user, `docs\phone-app.md` uses the example host, and the loopback test uses a TEST-NET-3 address.
* Relay: the Windows binary was rebuilt from 0.8.0 and swapped live (11,217,442 bytes, `2da18a801fbeff6676aa183475cc1b4f1599ecfe5b08e735e3da53a27875a50b`); rollback is `bin\ntfy-relay\ntfy-relay.079-live.exe`. The source delta since 0.7.9 is one line: `bin` is excluded from auto-attach.

### Gate

* Local: fmt, clippy `-D warnings`, 352 tests, TLD 1285, links 28, secrets 0 over 138 files. History scan: 874 hits, all in pre-sanitization blobs, pending 10.3.
* CI run 43423678990 green: checks (TLD, links, secrets), 352 tests on ubuntu-26.04, 349 on windows-latest.
* Live: pid 11216, `subscribed`, cold backfill `published=0`, `status` reports the lock pid alive with `pins=1`, `/v1/health` 200, MCP `connected` through the API.

## 0.8.0

### Changes

* Node relay deleted: six `.mjs` modules, three test files, its README, and the implementation switch in the Windows wrappers. `start-relay.ps1` is the only launcher and merges the old `start-rust-relay.ps1`; `relay-config.ps1`, `relay-watchdog.ps1`, `startup-check.ps1`, and `rotate-token.ps1` no longer resolve Node. A `relay.implementation` key in an existing config is ignored.
* Folder `ntfy-opencode-incoming-relay\` renamed to `relay-windows\`. It keeps the launcher, the config helpers, the watchdog script and VBS, the task registration, and the control table example.
* Runtime moved out of user scratch: `resources\ntfy-relay\` to `bin\ntfy-relay\`, live exe plus rollback builds. `bin\` is gitignored; `resources\` stays user scratch for downloads. The MCP registration, the wrapper default, and `startup-check.ps1` follow the new path.
* Auto-attach also excludes `bin`, next to `resources`.
* `tools\link-safety\build-tlds.mjs` writes and checks only the Rust table. `npm test` and the CI Node test step are gone; `npm run tlds` and `npm run links` stay.

### Gate

* Local: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` 352 passed on Linux, `npm run tlds` 1285, `npm run links` 28 files. Windows tests not run locally; CI covers them.
* Live: relay pid 15660 from `bin\ntfy-relay\ntfy-relay.exe`, `subscribed`, cold backfill `published=6`, `/status` accepted with `control status ok`, watchdog task repointed to `relay-windows\relay-watchdog.vbs` and fired once with result 0 and no restart, `opencode reload` then `mcp list` reported `ntfy connected` from the new path, and `tools\startup-check.ps1` passed all checks.

## 0.7.11

### Changes

* CI: the Rust matrix pins `ubuntu-26.04`. `ubuntu-latest` still resolved to `ubuntu-24.04`, so the gate now runs on the same LTS as the development machine; `windows-latest` stays floating.

### Gate

* Run 43387519047 green on checks, `rust (ubuntu-26.04)`, and `rust (windows-latest)`: 352 tests on Linux, 349 on Windows, Node 94, TLD 1285, links 27. CI-only change; the live binary is unchanged.

## 0.7.10

### Changes

* Tokens: `tools\rotate-token.ps1 -Expires` issues a temporary token for a test device, a demo, or a one-off client. It writes no consumer file and refuses `-RestartRelay`, `-RevokeOld`, and either live consumer path, so the relay and phone tokens stay non-expiring.
* Tokens: the issue phase reads `ntfy token list` back and fails when the server did not apply the requested expiry, or when a plain issue comes back with one; `-Expires` takes `Nm`, `Nh`, `Nd`, or `Nw` and prints the computed UTC end.
* Docs: spec 01 records the expiry rule and the destructive-handler boundary (own user, token, topic, and local activation; registry closed); the operations runbook carries the temporary-token commands.
* Docs tooling: `tools\check-doc-links.mjs` builds its file list from `git ls-files`, so it checks exactly the tracked markdown it claims; an untracked scratch note no longer fails the gate.

### Gate

* 14 checks: five rejected forms (bad format, relay restart, revoke mix, consumer path, zero), the dry-run plan, a temporary issue, the list expiry, publish `200`, revoke by prefix, the token gone, `401` afterwards, and both consumer files unchanged.
* Live path: a plain issue to an explicit non-consumer file, `never expires` in the list, publish `200`, revoke, and the phone consumer file unchanged. No relay restart was needed; the live token is untouched.

## 0.7.9

### Changes

* Start, stop, and memory audit: `audit/startstop-memory.md` records eight disk findings, three fix rows, and the start/stop rows that belong to the bridge.
* Logs: the four wrappers share one rotating writer. `relay-start.log`, `relay-watchdog.log`, and `startup-check.log` rotate at 1 MiB into one `.1` copy instead of appending forever; a failed rotate still writes the line.
* State: `core::state::prune_corrupt_backups` removes `<state>.corrupt-*` backups older than 7 days at startup and logs the count once. A fresh quarantine is inside the TTL and is never pruned; a name that does not parse as a timestamp is left alone.
* Ownership, reconcile, and the reboot race are unchanged: no job object or cgroup owner exists until the bridge, so the watchdog and the lock pid remain the restart and adoption path.

### Rust port

* Two core tests: an 8-day backup is removed while a fresh one and a non-numeric name survive; a missing parent directory returns zero instead of an error.
* Gate: 352 tests on Linux, 349 on Windows; Node 94, TLD 1285, links 27; CI run 43380558860 green on checks, rust Ubuntu, and rust Windows. The live binary is the 0.7.9 build (11,217,414 bytes). After the swap the start log shows `state pruned corrupt backups=1`, a `/status` ack returned with uptime 42 s, and the cold backfill recovered the one turn text whose debounce raced the stop (74 messages scanned, 1 published). MCP reconnected after `opencode reload`.

## 0.7.8

### Changes

* Docs only: the 13 doc rows and 3 accepted costs from `audit/r3-plan.md`; no code change.
* Commands: `/new [title]` and `/status` are in the spec command table, the new-session out-of-scope line is gone, and the deleted plugin paths are removed from the deliverables and rollout text.
* Limits: the fixed 0.7.7 values are recorded: 30 prompts per minute per topic with a burst of 10, the 200 MB inbox budget, the 256-state turn cap, the 90 s stream idle deadline, the attachment host rule, and exactly one `projectRoots` entry.
* Link safety: the manual and the spec carry the 68-entry allowlist, including `lu`.
* Accuracy: rustls public roots only, trusted local registration without owner or mode checks, the prompt-retry duplicate risk, the failed-publish path, the Rust stderr log name, untested macOS, and WebSocket or JSON-stream delivery.
* `audit/` is committed and added to the directory tree.

### Rust port

* Docs-only release; the live 0.7.7 binary is unchanged. `npm run links` passes over 26 markdown files with all ASCII; `npm run tlds` reports 1285 identical entries. CI run 43378278836 green on checks, rust Ubuntu, and rust Windows.

## 0.7.7

### Changes

* Round 4 wave 2: the 13 runtime, turn, and fixed-value fixes from `audit/r3-plan.md`; no new config keys.
* Turn text: a new execution start flushes buffered text that has no terminal instead of discarding it. The tracker caps at 256 states, publishes the oldest buffered text as a partial, and logs every drop.
* Target resolution: an event whose session or project lookup fails transiently stays unmarked and is recoverable by backfill, which ignores the negative cache. At zero permission delay, the duplicate and reply-before-ask checks still run.
* Send file: the inspected file is opened once, stat'ed and read through the same handle, and the read stops at the cap, so a symlink swap cannot redirect it.
* Inbound: one drain pass handles at most 8 messages and re-arms itself. Prompts are limited to 30 per minute per topic with a burst of 10, `/steer` included. The per-project inbox holds a 200 MB budget; older files are pruned oldest-first to make room, and a message that still does not fit gets one error push and no prompt.
* Runtime: state writes, seen-journal compaction, inbox prune, and log rotation run off the runtime thread. A 10 s timeout bounds both error-body reads, and both event streams reconnect after 90 s of silence.
* Topic ownership: discovery publishes one owner per topic to a map shared with outbound; a losing canonical gets no route and no publish. More than one `projectRoots` entry fails at start.
* Attachments: the URL host must equal the `ntfy.server` host on every hop.

### Rust port

* 350 tests on Linux, 347 on Windows. CI run 43373965388 green on checks, rust Ubuntu, and rust Windows. Node 94, TLD 1285, links 26. The live binary is the 0.7.7 build (11,204,680 bytes); the live turn, ack, and restart-dedupe smoke passed.

## 0.7.6

### Changes

* Round 4 wave 1: the 21 config, wire, and parse fixes from `audit/r3-plan.md`.
* Config: `ntfy.server` accepts `http://` only on a loopback host and `https://` everywhere else. `USERPROFILE` is read on Windows only. Every boolean, `enabled` included, must be a JSON boolean. Bounded counts are integers: `0.5`, `0`, and `1e300` fail, as do out-of-range values. `heartbeatMinutes` is capped at 1440 so the timer cannot panic. `files.inboxDir` must be a plain relative path, so `C:foo`, `/abs`, `.`, and `..` fail on both platforms.
* Wire: one transport rule for publish and attachment fetch, HTTPS except on loopback. SSE lines cap at 1 MiB and a joined data frame at 8 MiB; an oversize frame is dropped and the connection logs once. Publish response bodies cap at 8 KiB. State and seen writes call `sync_all` before the rename and fsync the parent on Unix. State loads cap at 500 ids and 512 topic rows; an unknown version is quarantined. Attachment names fall through `<seconds>-`, `<millis>-`, then a counter. State, journal, log, and attachment files are 0600 on Unix.
* Parse: a permission reply takes the first request in server order, not the smallest id. Non-2xx API bodies clip at 200 characters. Inbound metadata caps at 32 tags of 64 bytes, a 255-byte attachment name, and a 2048-byte URL. A message more than 60 s in the future is rejected. Control parsing and header trimming use the JavaScript whitespace set, so U+0085 is not a separator. An ack is link-safe first, then clamped to 3400 bytes on a character boundary. The MCP stdio line caps at 1 MiB: one error frame, then exit.
* Test hygiene: the inbound control suite writes under the workspace `temp/` tree, and both no-op-waker loops fail after 5 s instead of spinning.

### Rust port

* 319 tests on Linux, 320 on Windows. CI: fmt, clippy `-D warnings`, Node 94, TLD 1285, links 26. The live binary stays the 0.7.4 build; 0.7.7 builds and swaps it with the live smoke.

## 0.7.5

### Changes

* Docs only. Doc and code drift corrected: the Rust daemon replaces plugin wording in the request path and rollback notes, startup order is relay then Podman machine, the workspace counts read 295/296, `projectRoots` replaces `projects`, the `app` dependency list includes `ntfy`, `inbound` depends on `core` only, the fixture count is seven, and `/status` reads topics, queue, pin, and uptime.
* Server examples: the Ubuntu config gains the deny-all auth block and the user provisioning step; the Windows snippet gains `enable-signup: false`.
* `docs\audit\` is deleted: the round 1 and round 2 audits, the outgoing audit pair, the compliance record, and the security pass. They cover the Node relay and the deleted plugin and verifier; the Rust audit is planned after the build is final. Git history keeps them.

### Rust port

* No Rust change. 295 tests on Linux, 296 on Windows.

## 0.7.4

### Changes

* Reconnect backfill: outbound reads completed assistant messages from `GET /api/session/{id}/message` after a stream reconnect or a start and publishes text the live stream missed. Assistant message ids join event ids in one seen journal, so a live part and a backfilled message publish once. Reconnect scope is the open turns, the session that published last, and pinned sessions; a cold start reads the newest 20 sessions per project root inside the 15-minute window, capped at 200 messages. Permission asks and question forms have no history endpoint and stay uncovered.
* Tree cleanup: the project-local `ntfy-forwarder` plugin, the loopback ingest, its registration file, and its bearer token are deleted. `/api/event` is the only event feed; `.opencode\` is gone.

### Rust port

* `crates\opencode` adds the assistant message API (`messages`, `MessageInfo`, `MessagePage`, `decode_messages`) with a captured `messages.json` fixture. Cursor pages omit `order`; the server rejects the combination with `InvalidCursorError`.
* `crates\outbound` adds `FeedState`, gap tracking, the backfill pass, message-id marking, `turn::compose_body`, `turn::recovered_body`, and `seen::contains`. The ingest, the hyper stack, and `reqwest` leave the crate. 295 tests on Linux, 296 on Windows.
* Live gate 2026-11-12: the plugin was moved out and the relay stopped for 41 s while a three-line gate turn completed. The start logged `backfill cold=true sessions=20 messages=111 published=1`; the phone received `GATE-A`, `GATE-B`, `GATE-C` once. A restart logged `published=0`.

### Documentation

* README, specs 00, 03, 04, 06, and 07, operations 7.4 and 7.9, and the tree drop the forwarder and the ingest. Spec 04 row 12 is implemented and row 1 is marked superseded. The Node suite drops the forwarder tests (94).

## 0.7.3

### Changes

* Repository layout: the Rust workspace moved to `rust-src\` with `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, and `crates\`. CI runs the Rust job from that directory, `npm run tlds` writes `rust-src\crates\core\src\tlds.rs`, and the docs and tree list the new paths. No code or binary change.

### Rust port

* No Rust change. 286 tests on Linux, 287 on Windows.

## 0.7.2

### Changes

* Docs only. The relay docs record the process-manager boundary: a future per-environment bridge owns process lifecycle and cross-environment routing, the relay keeps ntfy semantics, start order is container, OpenCode registration, relay, and stop order is the reverse. The division is provisional; no code or binary change.

### Rust port

* No Rust change. 286 tests on Linux, 287 on Windows.

### Documentation

* Spec 00 gains a process supervision section and corrected test counts and dependencies; operations 7.3 records the implicit start order and the target order; troubleshooting covers the reboot race where a stale `service.json` pid makes the daemon exit and the watchdog restarts it; the phone auth path is recorded as a custom Bearer header, and operations 7.2 records the phone rotation rehearsal; a root user manual covers phone setup, commands, and tags.

## 0.7.1

### Changes

* Token rotation: `tools\rotate-token.ps1` issues a token, writes the consumer file, optionally restarts the relay and requires a probe publish, then revokes the old token by prefix. Two phases keep the old token valid until the new one is in use. The revoke phase refuses the token in the consumer file.

### Rust port

* No Rust change. 286 tests on Linux, 287 on Windows.

### Documentation

* Operations 7.2 gains the rotation procedure and the rehearsal evidence; the tree lists the new tool.

## 0.7.0

### Changes

* Tree cleanup: the patched publisher plugin `opencode-ntfy-with-questions@0.2.1`, its patch script, vendored `dist`, and the local-only verifier are deleted. The Rust outbound is the only publisher; rollback is a previous `ntfy-relay.exe` build or the last known good commit. The Node relay stays as the inbound rollback.
* Link safety maintains two copies: `ntfy-opencode-incoming-relay\link-safe.mjs` and the generated Rust table. `npm run tlds` fails on drift between them.

### Rust port

* No Rust change. 286 tests on Linux, 287 on Windows.

### Documentation

* README, tree, operations, troubleshooting, and specs 00, 01, 03, and 05 drop the plugin rollback and record the cleanup. Audits stay as dated findings.

## 0.6.1

### Changes

* Restart dedupe: the outbound worker journals each handled event id to `ntfy-relay-seen.jsonl` next to the state file and reloads the 15-minute, 8192-id window on start, so a forwarder replay after a relay restart no longer republishes the last turns. An id is written after its effects, so a crash can repeat an effect but never skip one. A journal that cannot be read or written logs once and leaves the in-memory window running.
* Lock recovery: on Windows a killed relay can keep its pid reachable while a parent still holds the process object, so a restart reported `relay already running` until the lock was removed. The liveness check now reads the exit code and treats a terminated process as dead; a failed query still reports alive, so a second relay never starts.

### Rust port

* `crates\outbound` adds `seen`; 57 to 63 tests. The journal compacts on load and at 1 MiB or 16384 lines.
* `crates\app` adds one Windows-only terminated-pid lock test. The workspace totals 286 on Linux and 287 on Windows.

## 0.6.0

### Changes

* Task supervision: a failed inbound SSE or outbound task restarts in place with 1 s to 60 s backoff instead of ending the daemon. A panicking outbound worker aborts its reader.
* Event gap: the project-local `ntfy-forwarder` OpenCode plugin forwards raw envelopes from the in-process stream to a `127.0.0.1` ingest with a bearer token. The ingest and `/api/event` share one worker and an 8192-id dedupe window; the plugin retains 10 minutes, 2048 events, or 8 MiB and replays after a failed POST. It holds no ntfy token and never publishes.
* Live gate: the relay was stopped for 31 s mid-turn. Without the forwarder the push held only part 3; with it the single push held parts 1, 2, and 3 and no duplicate.

### Rust port

* `crates\outbound` adds `ingest`, the event-id dedupe window, and the reader abort guard; 48 to 57 tests. `crates\app` adds the supervisor; 45 to 49 tests. The workspace totals 280.
* The ingest writes `~/.local/state/opencode/ntfy-relay-forward.json` and removes it on a graceful stop. The loopback listener accepts a 4 MiB JSON body and 64 concurrent connections.

### Node

* The forwarder adds 9 tests; the suite totals 103.

### Documentation

* Specs 00, 03, 04, 05, and 06 record row 1 as decided, the forwarder capture, and the new counts. `docs\operations.md` 7.4 and 7.9 cover the ingest, the registration file, and the gate.

## 0.5.0

### Changes

* Outbound cutover: the Rust daemon is the only publisher. `outbound.enabled: true`; the patched plugin is removed from `opencode.jsonc` and kept as rollback. One relay process owns inbound and outbound.
* `ntfy_send_file` moves to `ntfy-relay mcp`: one `send_file` tool over stdio, registered as `mcp.servers.ntfy` with `codemode: false`. The tool is project-confined from the process working directory and publishes `oc-out,oc-manual`.
* Live gate on `ntfy-proj`: turn text, a long turn with a 11361-byte `.md` attachment, a three-file auto-attach set, a permission ask with the 15 s grace, a question form, child-session suppression, and one agent call to the MCP tool.

### Rust port

* `crates\app` grows from 42 to 45 tests, including a spawned stdio server test; the workspace totals 267.
* The MCP loop answers `initialize`, `ping`, `tools/list`, and `tools/call`, echoes a known protocol revision, and returns the plugin's refusal text as a normal result.
* Question asks map from `form.created` with `metadata.kind = "question"`; permission replies use `once`, `always`, or `reject`.

### Documentation

* Specs 00, 03, 04, and 06 record the live Rust path, the MCP decision, and child suppression; `docs\operations.md` 7.4 and 7.9 describe the outbound cutover and the rollback order.

## 0.4.2

### Changes

* Inbound cutover: the Rust daemon is the live relay on `ntfy-proj`. `relay.implementation` in `~/.config/opencode/ntfy-relay.json` reads `rust`; set it back to `node` to roll back.
* `start-relay.ps1` dispatches to `start-rust-relay.ps1`. The hidden WMI spawn and the 30 s lock wait are proven end to end (`PASS relay-started`).
* `startup-check.ps1` reports the implementation and passes under Rust: `relay-process pid=... impl=rust`, heartbeat, container, Serve, portproxy, HTTPS.

### Rust port

* Rediscovery: the client re-reads `~/.local/state/opencode/service.json` after a transport error or HTTP 401 and swaps only when the URL or password changed. GETs retry once inline; writes refresh and let the caller retry.
* The relay lock compares the executable image name, so a reused pid no longer blocks startup.
* `crates\app` grows from 32 to 42 tests; the workspace totals 210.

### Documentation

* `docs\tree.md` section 9.1 records the crate boundaries, the inward dependency direction, and the one-way adapter seam. The patched plugin stays until `outbound` replaces it.

## 0.4.1

### Changes

* Server base is Alpine 3.24.4, pinned by the linux/amd64 manifest digest `sha256:0f49f331...`. The 3.20 tag was past end of support.
* The image installs no packages. BusyBox `wget` and `grep` run the healthcheck, and the static binary needs no ca-certificates or tzdata.
* `COPY --chmod=0755` removes the duplicate 76.6 MB binary layer. The image drops from 166 MB to 85 MB.
* The server runs as uid 1000 with a read-only root, tmpfs `/tmp`, `--cap-drop=ALL`, and `no-new-privileges`. An existing cache volume needs a one-time chown.

### Rust port

* `crates\ntfy` is the wire client: JSON and header publish, file PUT, SSE parsing, a streaming response seam, and bounded attachment fetch, with 40 tests over the Node fixtures.
* `crates\opencode` is the local API client, the native event types, and the `SessionApi` implementation, with 45 tests. Service discovery reads `~/.local/state/opencode/service.json` (`url`, `pid`, `password`); `opencode.baseUrl` is an optional override. Fixtures are captured `/api/project`, `/api/session`, and `/api/session/active` responses plus one recorded `/api/event` stream.
* `crates\core` owns config loading, the state file (pins, replay cursor, 500-id window, atomic rename, quarantine), the byte budgets used by acks, and the link-safe filter, with 31 tests.
* `crates\app` is the daemon composition root: config gate, lock, rotating log, project discovery, SSE resubscribe, one-writer state, serial queue drain, control and native commands, attachment download, and link-safe acks and error pushes, with 32 tests. `ntfy-relay run` and `status` ship; `mcp` waits for `outbound`. `relay.implementation` selects Node or Rust behind the existing launcher, and `start-rust-relay.ps1` starts the Rust binary hidden.
* `crates\inbound` adds the message filter, dedupe cursor, 1000-entry queue, pin-and-running routing, prompt delivery, native permission replies, and inbox retention against the Node suite, with 52 tests.
* `SessionApi` gains `get_session` and `prompt`. Permission replies are a second `PermissionApi` trait, because the adapter contract names only create, list, pin, and prompt. The OpenCode adapter retries a prompt twice on network errors and 5xx, and keeps the HTTP status on the error.

### Infrastructure

* CI runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on Ubuntu and Windows.

### Documentation

* `docs\windows-podman.md`, `docs\ubuntu.md`, `docs\https.md`, `docs\operations.md`, `docs\binaries.md`, and `docs\tree.md` carry the new base, size, and run flags.
* Rust daemon status, build, smoke, and rollback are documented in `README.md`, `docs\operations.md`, and `specsheet\03-rust-relay-merge.md`; `docs\index.md` and `docs\troubleshooting.md` carry the uid 1000 container posture.

## 0.4.0

### Features

* Inbox retention: `<project>\.ntfy-inbox` is pruned at relay startup and every 6 hours. Only regular files named `<epoch>-<name>` older than 7 days are deleted; symlinks, directories, and unmatched names are left alone. Each run logs one `inbox-prune` line, and a per-root failure is logged without stopping the relay.
* `ntfy_send_file` stays project-confined. An absolute path outside the project canonical is refused, with no override; recorded in the security pass and the phone continuation spec.

### Documentation

* `specsheet\05-js-to-rust-pitfalls.md`: behavioral pitfalls for the Rust port, tied to the module that carries each one, with a per-module risk table and an evidence-gaps section.

## 0.3.0

### Features

* Command and control is data, not code: the action table is JSON at `~/.config/opencode/ntfy-relay-control.json`. Prefixes `/` and `hey relay`, case-insensitive, aliases, one argument string, and a closed handler set (`session.create`, `session.list`, `session.pin`, `session.auto`, `relay.help`, `relay.status`).
* Built-in `new`, `sessions`, `to`, `auto`, `help`, and `status` actions when the control file is missing; the relay logs the expected path once and never writes the file. Invalid content stops the relay at startup. `ntfy-relay-control.example.json` is committed.
* `/new [title]` creates a session in the project, pins it, and acks the short id and title. `adapter.agent` and `adapter.model` in `ntfy-relay.json` are required; the capability list omits `session.create` when either is absent.
* Actions declare `requires` capabilities. An unmet requirement disables that action, logs once, and answers with one error ack naming the missing capability; the rest of the table keeps working.
* Confirmable actions hold for 60 seconds and accept `/yes` or `/no`; one confirmation per topic, and a late `/yes` reports expiry. Cooldowns are per topic and verb. Commands with an attachment are rejected.
* `/steer`, `/allow`, `/always`, and `/deny` stay native. Free text still never creates a session.

### Fixes

* Server signup is disabled in the baked image (`enable-signup: false`); anonymous access stays denied and the admin user holds no token.
* The control file is capped at 64 KiB and must be a regular file. Created session titles are cleaned of control characters and capped at 200 characters.
* Relay acks and error pushes for control actions use the same link filter and 3400-byte clamp.

## 0.2.0

### Changes

* Relay lock is created atomically. A live pid exits clean, an unreadable lock fails closed, and a readable lock with a dead pid is replaced once.
* Replay cursor is split from delivery state and advances only after a message is handled, so a dropped queue entry can no longer skip a message.
* Delivery is at-most-once. State is written before delivery, every failure produces one error push and one log line with the message id, and there is no outbox.
* Publish calls abort after 10 seconds. Attachment URLs must be HTTPS, redirects are manual, capped at three hops, and every hop is checked.
* Command set is exact and case-insensitive: `/help`, `/sessions`, `/to`, `/auto`, `/steer`, `/allow`, `/always`, `/deny`. Any other leading-slash text is delivered as a prompt.
* Topic discovery keeps the 150 most recently active topics and logs every skipped topic on each warning-set change. Duplicate folder names keep the newest and warn once.
* Full map refresh runs every 60 seconds, so project ids and duplicate winners do not go stale.
* Logging defaults to `info` with echo off, never logs prompt text, rotates at 5 MB with one old file, and writes a heartbeat with `topics=`, `lastEventAge=`, and `queue=`.
* Shutdown aborts the SSE stream, waits up to 10 seconds for the drain, logs dropped queued messages, and releases the lock last.
* Relay dependencies are injected, so drain, delivery, commands, discovery, rotation, and shutdown run under test without network or filesystem state.
* `start-relay.ps1` shares node, config, state, lock, log, and server resolution with the watchdog through `relay-config.ps1`.

### Fixes

* A corrupt state file is renamed to `.corrupt-<unix>` and the relay starts empty instead of refusing to start.
* Relay acks and error pushes pass through the link filter and are clamped at 3400 bytes.

## 0.1.0

### Features

* ntfy 2.37.2 image on Podman, host port 8810 bound to `[::1]`, HTTPS served by Tailscale Serve, deny-all auth with per-user read-write grants and an anonymous health endpoint.
* Patched `opencode-ntfy-with-questions@0.2.1`, patches 1 to 7: location-less terminal frames, completion mapping, one push per event across loaded instances, project folder as topic, turn text buffering and debounce, long text as `.md` attachment, new-file auto-attach, `ntfy_send_file`, and link safety on every outgoing body.
* Inbound relay on one SSE connection: replay window, bounded queue, jittered reconnect, pinned and automatic session routing, `/help`, `/sessions`, `/to`, `/auto`, `/steer`, `/allow`, `/always`, `/deny`.
* Attachment download to `<project>\.ntfy-inbox\<unix>-<name>` and delivery as `file:///` URIs.
* Startup wrapper with a single-instance lock, watchdog task every five minutes, and a startup check covering relay process, heartbeat, Podman machine, container health, Serve, loopback portproxy, and HTTPS health.
