# ntfy over a private network - setup manual

Self-hosted ntfy 2.38.2 without Google, reachable only over a private network, on Windows or Ubuntu, native by default with an optional container route under Docker. A Rust relay carries OpenCode turns and files to the phone and phone replies back to the session.

## Start

- [Zero Google baseline](zero-google.md): the three paths that can leak to Google or ntfy.sh, and how each is disabled. Read it before installing anything.
- [Windows path: Docker](windows-docker.md): the optional container route: Docker daemon, image build, container, local verification.
- [Ubuntu/Xubuntu path](ubuntu.md): the relay install with one systemd user unit, or the optional container root.
- Container engine: the image builds from one standard Dockerfile and the release tarball is a docker-archive; `docker load` restores the image. For a container root the deploy CLI drives Docker; a native root runs no container command.
- [Startup, stop and restart](startup.md): one page for the check, the start, the stop, the restart, and the logs.

## Network and TLS

- [Private network](network.md): the private network, the loopback binding, the TLS terminator, the base URL matrix.
- [TLS front listener and firewall rules](https.md): the HTTPS switch, forwarder check, firewall rules, rollback.
- [Firewall and the relay](firewall.md): the Windows prompt, the tightest Windows and Linux rule, and the LAN exposure.
- [Network and VPN switching standard](specsheet/13-network-vpn-switching.md): the no-entanglement design: profile record, direct and proxy profiles, Tailscale, Nord Meshnet and LAN.
- [Host firewall and security boundary](specsheet/14-security-firewall.md): the Windows prompt, the optional tight rule, the exposure and the threat model.

## Client

- [Android transport and battery](android.md): F-Droid build, WebSockets, battery, test procedure.
- [ntfy on Android - user manual](phone-app-user-manual.md): the app from the phone side, subscriptions, and replies.
- [Switching networks - user manual](switching-networks-user-manual.md): what changes, and what does not, when the host moves.

## Run and repair

- [Operations](operations.md): lifecycle, tokens, notifications, the relay, the Rust smoke check, sleep.
- [Troubleshooting](troubleshooting.md): symptom to cause to fix.
- [Binaries and checksums](binaries.md): ntfy 2.38.2 downloads for Windows and Linux, with sums.
- [Directory tree](tree.md): repository layout and crate boundaries.
- [Open work](open-work.md): what remains and what is deferred.

## Reference

- [Specsheet](specsheet/00-overview.md): the design record, 00 to 17, covering the phone continuation, message routes, the relay merge and its decisions, JS to Rust pitfalls, the crate split, backfill, MCP and the command layer, permission replies, deployment, the network switching standard, the auth bootstrap, the control path, the host firewall and security boundary, traffic-integrity hashing, the relay-to-webstack route, and every file write.
- [Traffic-integrity hashing](specsheet/15-traffic-hashing.md): the JSON `bodyHash` carriers on the loopback control endpoint, pinned vectors, tests and open relay hashing items.
- [Relay-to-webstack route](specsheet/16-webstack-io.md): the gatehouse MCP peer route, strict `bodyHash` head field, defence tiers, config and enablement.
- [Files and writes](specsheet/17-files-and-writes.md): every file the relay creates, rewrites, appends and temp-stages, the files it only reads, and the per-event write counts.
- [Managed root](managed-root.md): standalone start, and the marker for an external manager.

## Flow diagrams

- [Inbound and outbound](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/inbound-outbound-message-flow.html)
- [Commands and tags](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/commands-and-tags-flow.html)
- [Ask and permission](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/ask-and-permission-flow.html)
- [Relay control line, manager and OpenCode](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/bridge-relay-flow.html)
- [Hashing and keying](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/hashing-flow.html)
- [Relay crates](https://chezhenkie.github.io/ntfy-opencode-relay/github-page-html-files/relay-crates-map.html)
