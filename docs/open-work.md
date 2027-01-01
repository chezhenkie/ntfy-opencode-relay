# 10. Open work

What remains and what is deferred. No order is implied. Items name the artifact rather than a path, except where the path is stable.

## 10.10 Installer CLI

A small interactive installer for Linux and Windows can remove the remaining manual steps: load the bundled images, write the env file, create the systemd unit or the scheduled task, register the MCP server with OpenCode, start the stack, and run the health and phone checks. It drives the same compose file and env format as the manual path, never a second config source, and stays optional. One static binary per target, no PowerShell or Node for the end user: on Linux it writes a systemd user unit or drives compose, on Windows a per-user scheduled task. Windows is one target, not the default, and containers are a Linux option. The install sits outside the checkout, one runtime tree in `%LOCALAPPDATA%\ntfy-relay\` on Windows (`NTFY_RELAY_HOME`) or `~/.local/share` on Linux, and the repo stays the source. The installer would take over that tree, not copy an install out of the checkout.

Engine: Docker only. The installer drives the `docker` CLI and needs a running Docker daemon; it detects and installs no other container engine. The CLI interface comes first; the manual Docker route is documented while this is deferred.

## 10.11 Post-publication audit

Not part of the publication gate. When the project is complete and published, one full audit runs over the published tree, the stack, and the release assets, and records fresh findings in a new round rather than reopening the old reports.

## 10.17 Phone server profiles

The Android client stores the server URL in every subscription, and Settings -> General -> Default server applies only to new subscriptions and sharing. A host profile switch is workable today with one custom `Authorization` header per server URL and the same topic subscribed twice, once per URL, then setting Default server to the active URL on a switch; the phone manual section "Two server URLs and switching VPN" covers it. That doubles subscriptions per topic and still needs the default server change. Candidate: an upstream PR to `binwiederhier/ntfy-android` adding named server profiles plus a switch that re-binds all active subscriptions to the selected profile, keeping topic names, notification settings and read state; a fork only if upstream declines. The open account-sync PRs #157, #196 and #197 touch the same subscription storage, so coordinate before opening the PR. A stable DNS name updated by `mode` is the alternative without an app change. Deferred.

## 10.18 Message storage at rest

Message bodies are stored in clear text: the native ntfy cache <root>/native/data/cache.db (SQLite, with its -wal and -shm siblings), attachments under <root>/native/data/attachments/, and the phone's local database. The relay's own stores hold ids, routing state and reply text, not the message archive. Explore encryption options before deciding anything: an encrypted volume or container for the native data directory (BitLocker, LUKS, VeraCrypt, a WSL-mounted encrypted image), since ntfy needs plaintext at runtime and has no at-rest encryption or SQLCipher support; a server-side wrapper would break ntfy's cache, attachment serving and search; client-side encryption (an encrypted message body plus a separate app) moves the problem to every client and to search. Compare key custody (a key on the same host only protects a stolen disk), unlock at boot versus on first use, the sleeper front waiting for an unlock, attachment streaming, and the phone side. Also cover the log: ntfy.log and the relay log must not print bodies. Done when the chosen option is recorded here with its threat model, or the clear-text choice is recorded as accepted.

## 10.21 Relay command topic

A reserved topic carries commands for the relay and for a user-supplied external manager, and it is the only route from the phone to an external manager. It is never a project topic: discovery skips the name, so a message on it never routes to a desktop chat. The relay publishes every reply, so the daemon stays the one publisher, and the external manager chooses the reply fields. The Android client reads the topic as an ordinary subscription; its server handling and subscription storage still follow 10.17.

The relay repository stays generic. No manager name, verb or definition is compiled in, and a user must be able to add user-supplied software that answers commands and manages the relay the way the managed root already allows. Open: how a command is handed to that software, how its reply gets back to the relay, and how a long-running command is bounded. The relay has no call into the manager today and the manager does not push, so the reply path is part of this item.

If this path is built, toward the program behind the suffix the relay only carries and publishes JSON objects and validates the JSON fields, resolves the delivery target and refuses an undeliverable target, and nothing more. It does not interpret that program's commands or request body content and makes no allow, deny, gate or policy decision for it; the program behind the suffix interprets and decides. Until it is built, no phone path through ntfy to the bridge or another program behind a `bridge:` suffix exists, and the phone path ends at OpenCode through the relay's existing phone handling, which is unchanged.

Done when a phone command reaches user-supplied software and its reply arrives on the topic, with no external manager name or verb in this repository. Deferred.

## 10.23 Config value references

Config values take one full-value reference, `{env:NAME}` or `{file:path}`, with nothing else in the string. Interpolation, more than one reference, and an empty reference are rejected at load. A file reference resolves against the config directory, and `~/` is expanded. The resolved value is capped at 1 MiB and the config document at 8 MiB; a failure names the key, the path, and the limit, never the resolved value. Neither cap applies to a push: message and attachment size stay with `maxMessageBytes` and `maxFileBytes`. Designed, not built: the loader reads every value as a plain string and caps neither the value nor the document.

## 10.24 Android notification TTS

Text-to-speech for ntfy notifications on the phone. Upstream `binwiederhier/ntfy-android` has no built-in TTS (`binwiederhier/ntfy#871` is open with no implementation PR), and it posts standard notifications on per-priority channels, so a system notification reader can speak them without an app change; it also emits the `io.heckel.ntfy.MESSAGE_RECEIVED` broadcast for automation apps. Forking the app is a last resort. A candidate fork design: the relay marks speakable messages by priority or tag; the app adds a speak toggle, a speakable or minimum-priority check and a call to the local TTS API at notification time. With several active projects turning and one live conversation, only asks, replies to the user or flagged turn-completes speak, not every notification or full output; the spoken line is short, project or topic name first, plus title or first sentence; one queue serializes speech, a newer message from the same project replaces a stale queued one, and each utterance has a length cap. Deferred until a self-owned voice stack exists; STT remains the priority.
