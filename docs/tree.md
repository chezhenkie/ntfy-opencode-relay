# 9. Directory tree

```
ntfy-opencode-relay\
  README.md                       entry point: parts, quick start, checks
  CHANGELOG.md                    change list, versioned
  requirements.md                 host, network and client requirements
  AGENT-NOTES-NTFY.md             accepted decision record: standalone and managed install states
  LICENSE                         MIT
  package.json                    type module, Node >= 20, pins, tlds, links, secrets and site scripts
  .gitignore                      ignored local files and build output
  .gitattributes                  line-ending rules
  rust\                           Rust workspace root
    Cargo.toml                    Rust workspace, resolver 2
    Cargo.lock                    pinned Rust dependency graph
    rust-toolchain.toml           stable toolchain with rustfmt and clippy
    assets\
      ntfy-icon.svg               icon source, square with slightly rounded corners
      ntfy.ico                    multi-size icon embedded in every Windows binary
    build\
      win-resource.rs             shared build script: icon and version strings
    crates\
      core\
        Cargo.toml
        src\lib.rs, topic.rs, clock.rs, adapter.rs, test_support.rs     topic rule, clock, SessionApi and PermissionApi
        src\fsutil.rs                                  temp-sibling write and rename helpers
        src\config.rs, net.rs                         defaults, validation, path resolution, transport rule
        src\state.rs, asks.rs, forms.rs, text.rs       state file, ask and form registries, byte budgets
        src\link_safe.rs, tlds.rs                      link rewrite, generated IANA table
        tests\state.rs, asks.rs                        atomic write, quarantine, cursor window, ask codes
      inbound\
        Cargo.toml
        src\control\                                  mod.rs, table, parse, load, engine
        src\lib.rs                                      crate root
        src\rate.rs                                   prompt rate cap per topic
        src\filter.rs, queue.rs, routing.rs           acceptance, bounded queue, target choice
        src\prompting.rs, mention.rs                  prompt delivery, skill mentions
        src\permission.rs, prune.rs                   native replies, inbox retention
        src\form_reply.rs                             /answer cancel pass-through
        src\session.rs                                title and short-id display
        tests\                                        control table, engine, delivery, permission reply flows
      ntfy\
        Cargo.toml
        src\                                          header, http, publish, sse, stream, attach
        tests\                                        byte parity and attachment fixtures
      opencode\
        Cargo.toml
        src\                                          api client, event types, SessionApi and PermissionApi impl
        tests\fixtures\                               captured project, session, event, question form, and message data
      herdr\
        Cargo.toml
        src\lib.rs                                    crate root, HerdrExecutor trait, Executor
        src\dispatch.rs                               method table and validation
        src\runner.rs                                 runner seam, capped production runner, fake runner
        src\error.rs                                  typed codes, clip, limits
      outbound\
        Cargo.toml
        src\lib.rs                                      crate root
        src\runner.rs                                 event subscription, bounded channel, backfill, push worker
        src\turn.rs, files.rs, topic.rs               turn buffering and recovery, auto-attach and send_file, session topic
        src\format.rs, permission.rs, publish.rs, lane.rs  push text, grace scheduling, publish style selection, background backfill and auto-attach tasks
        src\scope.rs, log.rs                          project containment, Log trait
        src\seen.rs                                   durable event-id and message-id window across restarts
      control\
        Cargo.toml
        src\lib.rs                                      crate root
        src\types.rs                                  response body format, error codes, mode names, reply bodies
        src\policy.rs                                 root add, remove, containment, platform case rule
        src\runtime.rs                                endpoint file with pid, port, per-process token
        src\process.rs                                pid liveness for the lock and the endpoint file
        src\server.rs                                 loopback listener, framing, caps, bearer check
        src\client.rs                                 blocking loopback client for ntfy-admin
        src\test_support.rs                           temp root for tests
      web\
        Cargo.toml
        src\lib.rs                                      crate root
        src\client.rs                                  gatehouse MCP peer client: ask and result, strict bodyHash carrier
        src\transport.rs, defence.rs, log.rs           transport seam, defence and hash stages, Log trait
      native\
        Cargo.toml
        ntfy-pin.json                               pinned ntfy version and archive checksums
        src\lib.rs, pin.rs, archive.rs, fetch.rs              ntfy pin, archive verify and extract
        src\server_config.rs                          server.yml renderer, base URL, attachment dir
        src\child.rs, front.rs, network.rs            child supervisor, front listener, idle clock,
                                                      profile record and interface resolution
      app\
        Cargo.toml
        build.rs                  embeds the Windows icon and version strings
        src\main.rs, runner.rs, relay.rs              CLI, run loop, message handler
        src\supervisor.rs                             restart policy for the SSE and outbound tasks
        src\native.rs                                 native supervisor, wake gate, idle sleep, base-url watcher
        src\edge.rs                                   interface-bound edge listener, follows the record
        src\autoswitch.rs                             startup auto-switch among stored profiles
        src\mcp.rs                                    stdio MCP server: send_file, ask and result tools
        tests\mcp.rs                                  spawned stdio handshake, tool behavior, fake publish
        tests\main.rs                                 CLI behavior: usage text and exit codes
        src\api_client.rs                             rediscovering OpenCode client
        src\sse.rs, discovery.rs                      subscription loop, project map
        src\store.rs, lock.rs, logger.rs, status.rs, status_checks.rs   state writer, lock, rotating log, status rows
        src\ensure.rs                                 one-shot start: running check, detached start
        src\control_endpoint.rs                       routing and call handler for the control listener
        src\config_write.rs                           atomic projectRoots rewrite
        src\util.rs                                   clock, clip, jitter, name helpers
      deploy\
        Cargo.toml
        build.rs                  embeds the Windows icon and version strings
        src\lib.rs                                      crate root
        src\test_support.rs                           fake runners and temp root for tests
        src\main.rs                                   ntfy-deploy apply|status|mode|profile|init|install|remove CLI
        src\config.rs                                 profile record plus container block
        src\deploy.rs, status.rs, runner.rs           apply, health wait, profile status, command runner trait
        src\mode.rs                                   init, profile menu, switch, profile edits
        src\platform.rs                               Windows and Linux target names
        src\install.rs                                release placement, config defaults, tasks, units
        src\backend.rs                                native or container backend of the install root
      auth\
        Cargo.toml
        build.rs                  embeds the Windows icon and version strings
        src\lib.rs                                      crate root
        src\main.rs                                   ntfy-auth apply|status CLI
        src\config.rs, auth.rs, runner.rs             config rules, bootstrap sequence, command runner trait
        src\server.rs                                 native binary, server config, one-shot start
        src\test_support.rs                           fake container CLI, fake server and temp root
      admin\
        Cargo.toml
        build.rs                  embeds the Windows icon and version strings
        src\lib.rs                                      crate root
        src\main.rs, cli.rs                           ntfy-admin topics|add|remove|status|stop|mode
        src\endpoint.rs, run.rs                       live endpoint client, dispatch, one line per item
  .github\
    workflows\ci.yml              Node checks on windows; Rust matrix on ubuntu and windows; audit, container and weekly secret-history jobs
    workflows\release.yml         patch bump, three targets, image, release, cleanup
    workflows\release-check.yml   stage and verify the archives without publishing
  release\
    .gitignore                  downloaded archives and generated release files stay untracked
    README-RELEASE.md.in          release notes template: changes, assets, install, phone, checks
  docs\
    index.md                manual contents and scope
    .nojekyll                 disables Jekyll processing on Pages
    index.html              site front page: diagram cards and a document table
    managed-root.md         standalone start and the external manager marker
    github-page-html-files\
      the converted chapter and specsheet pages, and the six hand-built flow diagrams
    assets\front-page.png   front page screenshot used by the README
    phone-app-user-manual.md phone setup, commands, tags
    switching-networks-user-manual.md  switching Tailscale, Nord Meshnet, and LAN
    zero-google.md          the three leak paths, and how each is disabled
    binaries.md             ntfy binaries and checksums
    windows-docker.md       optional Windows container route: daemon, image, run
    ubuntu.md               relay install, and the optional container root on Ubuntu
    network.md              private network, loopback binding, TLS terminator, base-url matrix
    https.md                HTTPS switch, forwarder check, firewall, rollback
    android.md              F-Droid client, WebSockets, battery, tests
    operations.md           lifecycle, tokens, startup check, notifications, relay, Rust smoke
    startup.md              check, start, stop and restart the relay, child and container
    troubleshooting.md      symptom, cause, fix
    open-work.md            remaining work and deferred items
    firewall.md             host firewall boundary and the tight rule
    tree.md                 this file
    specsheet\
      00-overview.md              system overview and part index
      01-phone-continuation.md    phone continuation design
      02-message-routes.md        both message routes, explained
      03-rust-relay-merge.md      Rust merge plan, phase status, cutover
      04-rust-relay-decisions.md  decision log for the merge
      05-js-to-rust-pitfalls.md   behavioral pitfalls for the port
      06-rust-crate-split.md      agreed process and crate split
      07-reconnect-backfill.md    Rust-only event gap recovery
      08-comms-and-mcp.md         interfaces between programs, MCP topology, shared crates
      09-permission-reply-routing.md  phone permission replies bound to the ask
      10-deploy-mode.md               file ownership, relay root, profile record, container backend
      11-auth-bootstrap.md            one principal, wildcard row, token file
      12-control-path.md              loopback endpoint, topic edits, stop, ntfy-admin
      13-network-vpn-switching.md     no-entanglement standard: profiles, direct and proxy, no elevation
      14-security-firewall.md         host firewall and security boundary
      15-traffic-hashing.md          traffic-integrity hashing: BLAKE3 value, JSON bodyHash carriers, vectors, open items
      16-webstack-io.md            relay-to-webstack route: gatehouse peer, strict head field, defence stages, repoint
      17-files-and-writes.md       every file the relay writes, temp-stages, appends or only reads, with per-event counts
  container\
    Dockerfile                    alpine 3.24.4, non-root, baked server.yml, fetch stage for ntfy
    server.yml                    container config; base-url and behind-proxy come from ntfy-deploy
                                  (a native root writes its own with behind-proxy off)
    compose.yml                   container definition for the released image
    env.example                   values for compose.yml
    .dockerignore                 excludes hand-downloaded ntfy copies
  tools\
    build-image.ps1               builds the image from the tracked context
    rotate-token.ps1              two-phase token rotation, probe publish, temporary expiry
    check-action-pins.mjs         Actions pinned to a commit SHA in every workflow
    check-doc-links.mjs           relative links and ASCII over every tracked markdown file
    build-docs-site.mjs           regenerates the published pages and checks their links
    update-ntfy-pin.mjs           rewrites the ntfy version and checksums in the native pin
    stage-release.sh              stages the three archives with the pinned ntfy archive and its license
    verify-release.sh             checks archive members and checksums
    secret-scan.mjs               scans tracked files for tokens, hosts, and absolute paths
    secret-scan.allow             allowlisted fixture matches
    link-safety\build-tlds.mjs    checks or writes the Rust TLD table
    link-safety\tlds.txt          IANA TLD source list
  e2e-smoke-tests\
    smoke.mjs                     live ntfy smoke: health, auth, publish, SSE, attachment
    front.mjs                     native front: WebSocket, 16 MiB attachment, wake concurrency
    shared.mjs                    shared helpers for smoke.mjs and front.mjs: token file, formatting, HTTP wrapper
    run-windows.ps1, run-linux.sh  platform wrappers
    README.md                     usage, checks, options
  resources\                      local artifacts, gitignored
  logs\                           local logs, gitignored
  temp\                           local scratch, gitignored
  rust\target\                    Rust build output, gitignored
```

## 9.1 Crate boundaries

The workspace separates the harness-neutral relay from the OpenCode integration. Dependencies point inward: `inbound`, `opencode`, and `ntfy` depend on `core`; `native` is standalone; `herdr` depends on no workspace crate; `app` depends on all of them, including `herdr`. Only `app` and `outbound` name a concrete harness; `outbound` is the documented exception noted below.

- `core`: `SessionApi` and `PermissionApi`, the topic rule, config parsing, the state file, text budgets, and link safety. The traits, topic rule, state, budgets, and link safety know no product name; config parsing names the adapter `opencode` (`adapter.name`, `opencode.baseUrl`). It knows no HTTP route or session id format.
- `ntfy`: requests to the ntfy server: header and JSON publish, file upload, SSE parsing, attachment streaming. It carries bytes and headers, not routing policy.
- `native`: the pinned ntfy binary, its archive pin and extraction, the rendered `server.yml`, the child supervisor, the front listener, and the network profile record and interface resolution. It depends on no workspace crate.
- `inbound`: filter, dedupe, queue, routing, control engine, prompts, permission replies, inbox retention. It depends on the `core` traits, never on `opencode`.
- `opencode`: the only harness crate today: API client, service registration and auth, event types, and the trait implementations. It is OpenCode-specific by design.
- `herdr`: the relay's only Herdr client, executor only with no Herdr policy or state: the method table, the capped subprocess runner, and typed errors. It runs one method and returns data or a typed error; `app` exposes it on the control route. It depends on no workspace crate.
- `app`: composition root: config gate, lock, log, discovery, SSE task, queue drain, CLI, `status`. It builds the OpenCode adapter and injects it into `inbound`.

Dependencies go one direction: `inbound` calls the traits, `app` selects the implementation. A second harness adds its own crate implementing the same traits and a registry entry in `app`; `core`, `ntfy`, and `inbound` do not change. Its discovery and auth stay in that crate, because those are the least portable parts. `outbound` is the documented exception: turn tracking, file scan, and publish policy are neutral, while event mapping follows the harness event JSON fields and moves into the harness crate when a second one exists.

Today the boundary is narrow on purpose: `adapter.name` must be `opencode`, and discovery reads the OpenCode service registration. OpenCode is the only supported harness; the pi/omp traits are kept open, not implemented. The Rust outbound is the publisher; text missed during an event gap is recovered from the message API.
