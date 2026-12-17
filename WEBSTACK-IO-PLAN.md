# Build plan: OC - relay - web route

Next session builds this. Read this plan first, then work the phases in order.
Spec before code. Docs, commit and handoff at the end of the build, not before.

## Goal

OpenCode web tasks route through relay instead of direct to gatehouse:

agent ask -> relay webstack IO crate -> gatehouse -> webmoat, and back.

The route works end to end before anything else. Bridge control over the
route (permissions, stats) is filled in later at leisure. Bridge is informed
when the route works.

## Locked decisions (owner)

- New crate in this workspace carries all relay-to-webstack traffic IO.
- Outbound payloads are hashed. Inbound payloads are hash-checked before
  parsing. Mismatch or malformed fails closed. No bare acceptance on this
  route from day one; it is greenfield, unlike the bridge lane v1 rule.
- The crate owns transport, hashing, log sanitizing and the defence hook.
  It carries no session or prompt meaning; that stays in `app`.
- Web keeps prompt defence at its edge now. Relay gets the same 3-tier
  defence machinery soon; it is almost finished in web. The crate exposes
  named defence stages where those tiers plug in later.
- Bridge does not use this route directly. Bridge gets control over the
  route later through the existing loopback control endpoint (permissions
  now, stats as future actions). Inform bridge when the route works.
- Ntfy traffic stays unhashed and untouched. The new crate changes nothing
  in `inbound`, `outbound` or the ntfy path.
- Logs follow the standing rule: never messages, bodies or topic names,
  and never request URLs inside error strings. Ids, counts and byte sizes
  only. Reuse the `without_url` pattern in `sse.rs` and outbound `runner.rs`.
- No shared code across repositories. Port web defence tiers by reading
  web specs and reimplementing here. Read-only on other repos.

## Open decisions for the build session

1. Carrier form on the relay-to-gatehouse hop. Recommendation: match the
   receiver. Web verifies a head-field hash on gatehouse-to-webmoat today,
   so relay-to-gatehouse should carry the same head field, set by relay and
   verified by gatehouse. Relay JSON wrapper is the alternative; pick one
   in the spec and pin vectors either way.
2. Gatehouse submit interface relay must speak. Read the web specs first:
   the MCP ask shape the agent uses today, or the HTTP task submit shape.
   Relay must present the same ask interface to the agent either way.
3. Defence gating. Recommendation: ship the route disabled by config until
   the ported defence tiers land. A hash-checked but undefended prompt path
   stays off.
4. Web-initiated incoming tasks. Phase 2 unless trivial: hash-check at the
   crate, then deliver through the existing prompt path (`control_prompt`
   in `runner.rs`). Agent-issued asks and their replies are phase 1.

## Phases

1. Spec first. Add `docs/specsheet/16-webstack-io.md`: route, carrier and
   vectors, defence stages mapped against the web tiers, log rules, failure
   codes, bridge-control future actions (marked future, not built), and the
   config repoint step. Wire it into spec 00 index and `docs/tree.md`.
2. Crate skeleton. New crate `rust/crates/web` (name is owner's call at
   build time): Cargo manifest depending on `core` and `control` hash
   helpers only, transport client for the gatehouse submit interface, hash
   out over exact bytes, hash-check in before parsing, `without_url` log
   sanitizing, defence stage hooks (transport and hash stages active,
   prompt stage a named pass-through slot until the port lands).
3. Fake-transport tests. Pattern from the `control_endpoint` tests: valid
   hash passes, wrong hash refuses before parsing, bare payload refuses
   (mandatory here), malformed hash refuses, and captured log lines contain
   no body, no topic name and no URL. Five shared vectors still pin the
   digest computation in `control`.
4. MCP parity in `app`. Relay exposes the same ask interface the agent
   calls today. Receive ask, forward through the crate, return the reply
   as the tool response. No agent code change; session logic stays in
   `app` and calls the crate.
5. Wiring behind config. Route off by default. Enable only after phase 2
   defence stages pass their tests. Direct agent-to-gatehouse path remains
   the fallback until the repoint is proven.
6. Config repoint (machine step, owner present). Point the agent web MCP
   entry at relay instead of gatehouse. Prove one ask end to end: agent to
   relay to gatehouse to webmoat and back. Rollback is pointing the entry
   back at gatehouse.
7. Incoming web-initiated tasks (phase 2). Hash-check at the crate, then
   deliver via the existing prompt path. No new agent-side channel.

## Docs, commit, handoff (end of build)

- Update spec 12 only when bridge control actions for this route are built;
  until then spec 16 marks them future. Refresh the crate map page
  (`relay-crates-map.html`) with the new crate box and edges. Changelog
  entry under Unreleased. No dates, no decision narrative.
- Gates: `cargo test --workspace`, `cargo clippy --workspace --all-targets
  -- -D warnings`, `cargo fmt --check`, `npm run links`, `npm run secrets`,
  `npm run site`. All must pass before commit.
- Commit per phase locally. Push only when told. Live repoint and install
  only on explicit instruction naming the exact path and action.
- Inform bridge board when the route works: one message naming the commit,
  the carrier, and that bridge permissions/stats follow later.
- Finish with a handoff write: route state, spec 16 pointer, unpushed
  commits, next steps. Dry-run first, then write, then remove the temp file.

## Boundaries

- No hash field on the relay-to-OpenCode prompt JSON. That path is
  unchanged by this build.
- No bridge lane changes in phase 1. Bridge control actions come later.
- No new log files, no message/body/topic/URL content in any log line.
- Fail closed on every hash problem. Refusals carry ids and counts only.
