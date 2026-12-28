# 17-files-and-writes.md - files and writes

## Header

- Scope: every file the relay binaries create, rewrite, append, remove or stage as a temp file; where it lives; when it is written and how often; the files they only read; and the per-event write counts. One inventory, so write volume is checkable instead of assumed.
- Status: built state, pinned from the Rust writers. Daemon registry writes are whole-file atomic rewrites or single-line appends on writer threads; temp staging is a sibling rename. The deploy record, install default configs, the managed marker and the Linux unit are validated direct writes with no temp file. Lane bodies, inbox entries, wake records and every `bodyHash` stay in memory only (12, 15).
- Related: 10 deploy mode and the relay root, 11 auth bootstrap and the token file, 12 control path endpoint file and config rewrite, 15 traffic hashing (in memory only).

## Principle

- The relay writes regular files only under the relay root, in the project inbox folders when a phone attachment is fetched, and the one Linux unit file under the user unit directory at install. Folders are created only as parents of the files below. Everything else is memory or HTTP to the ntfy child and the OpenCode session API.
- Saves happen per operation, never on a timer. State rewrites ride the one writer thread per accepted inbound message and per routing-hint change; the seen journal appends once per committed outbound event; asks and forms rewrite once per register or remove; the relay config rewrites once per accepted topics edit. An idle relay writes no state, journal, asks, forms or config file, however often its loops tick.
- Atomic rewrites stage through a temp file beside the target: write, sync, rename over the target, sync the parent folder on Unix. State, asks, forms, the seen journal and its compaction, and the token file are owner-only (0600) on Unix. The exceptions are pinned per file below: direct writes for the deploy record, install default configs and migration rewrites, the managed marker and the Linux unit, and a change-gated direct write for `server.yml` at child start.
- A corrupt state, asks or forms file is quarantined beside the original as `<file>.corrupt-<epoch-ms>` (a numeric suffix when the stamp is taken) and that registry starts empty. Quarantines older than seven days are pruned at startup.
- Logs are append-only. `relay.log` takes one writer-thread append per line and rotates at 5 MiB to `<file>.1`. The ensure log and the child log rotate at 1 MiB. Detail is in Logs below.

## Files written

| file | written when |
|---|---|
| `<stateFile>` (default `ntfy-relay-state.json`) | routing hints and replay cursors; one whole-file rewrite per accepted inbound message and per hint change; read capped at 1 MiB, a corrupt file quarantined |
| `<state stem>.lock` (default `ntfy-relay-state.lock`) | create-new at start (pid, start stamp, phase `starting`, exe path); one phase rewrite when ready; removed at clean exit while it still names this pid |
| `ntfy-relay-endpoint.json` | once at control endpoint start (pid, port, per-process token); removed at stop; a crash leaves it for the next start to replace |
| `ntfy-relay-asks.json` | one whole-file rewrite per ask register (before its push) with a newer push stamp, and per remove; caps 512 records and 1 MiB, oldest evicted before the write |
| `ntfy-relay-forms.json` | one whole-file rewrite per form register (before its push) and per remove; caps 64 records and 512 KiB, oldest evicted before the write |
| `ntfy-relay-seen.jsonl` | one append per committed outbound event id; one compaction rewrite at journal open and when the file passes 1 MiB or 16,384 lines; window 8,192 ids over 15 minutes |
| `<logging.file>` (default `ntfy-relay.log`) | one append per log line on the writer thread; rotation in Logs below |
| `ntfy-relay.json` (`projectRoots` only) | one atomic rewrite per accepted control topics add or remove, validated before the swap; refused edits write 0 |
| `<project>/<files.inboxDir>/<epoch>-<name>` (default `.ntfy-inbox`) | one created-new file per fetched phone attachment; matching files older than seven days pruned at start and every six hours; oldest matching files deleted to fit the 200 MiB budget before and after a fetch |
| `<file>.corrupt-<epoch-ms>` beside state, asks and forms | rename target only, when a file cannot be parsed; removed at startup past seven days |
| the four relay binaries in the root | install only: a byte-equal binary writes 0; a changed binary moves the outgoing image to `.previous` (numbered `.2` to `.9` when the name is held) and renames the staged copy over the target |
| `native/<binary>` and `native/<binary>.previous` | install only: the verified archive binary is swapped in and the outgoing binary kept as the one previous generation; an already current binary writes 0 |
| `native/LICENSE-ntfy` | install only, when the release folder carries it and its bytes differ from the placed copy |
| `ntfy-relay.json` and `ntfy-auth.json` defaults | install only when absent, one direct write each; `--migrate-native` rewrites the backend keys of existing files instead |
| `native/data/server.yml` | install bootstrap: one temp-staged rewrite per install on a native root; at relay child start: one direct rewrite only when the rendered text differs |
| `ntfy-relay-managed.json` | managed install only, one direct write; plain install removes it |
| `ntfy-deploy.json` | `init` creates it once with create-new (an existing record refuses and writes 0); `mode` and profile commands rewrite it once per accepted change after validation; a native relay start rewrites only `active` once when the first available stored profile differs from it; the installer never writes it |
| `ntfy-token.txt` | `ntfy-auth apply` only, when it mints a token that is not listed: temp sibling synced and renamed over; an already listed token writes 0 |
| Linux unit `ntfy-relay-startup.service` | standalone install only, one direct write in the user unit directory; removed by `remove` |
| Windows task XML `<task>.xml` in the root | one write per task registration at install, removed after the registration call returns |

Registry writes are capped in their stores before the file is touched (state read 1 MiB with 500 ids per topic and 512 topic rows; asks 512 records and 1 MiB; forms 64 records and 512 KiB; seen window 8,192 ids), and a single asks or forms record that alone exceeds its cap refuses the registration instead of writing. `ntfy-deploy remove` deletes staged images, the binaries, their previous and numbered copies, and the native binary with its previous (a previous image held by a running process stays); configs, token, state, asks, forms, journal, logs and the native data folder are kept.

## Temp writes

- `<path>.<pid>.tmp` appended to the full file name: state, asks, forms and seen-journal compaction staging. Each lives only for its write: owner-only on Unix, synced, renamed over the target, parent synced on Unix.
- `ntfy-relay-endpoint.json.tmp` and the relay config `.json.tmp` sibling: endpoint file and `projectRoots` staging, synced and renamed. The config writer removes its temp on error and restores the original file permissions on Unix before the swap.
- `<state stem>.lock.tmp`: lock phase rewrite staging, synced and renamed over the lock.
- `ntfy-token.txt.tmp`: token staging appended to the token file name, synced and renamed over.
- `server.yml.tmp` in the native data folder: install bootstrap staging, synced and renamed; removed on error.
- `<binary>.new` beside each relay binary: install staging copy, renamed over the target; removed on failure after the outgoing image is restored. A stale staged file from a crashed install is overwritten by the next staged copy.
- `.<native-binary>.<pid>.tmp` beside the native binary: extracted archive staging, checksum-verified before the swap; removed on any mismatch or failed swap, the current binary untouched.
- `<task>.xml` in the root: Windows registration staging (Files written, above), removed after the registration call.
- Error cleanup differs by writer and is pinned: asks, forms, config, token, bootstrap and archive writers remove their temp on error. State, seen compaction, endpoint and lock phase writers return the error and can leave the temp beside the target. No startup sweep removes daemon temp files; a leftover `<pid>.tmp` from a crashed write stays until an operator deletes it.

No other temp file exists in the code: no spool, no staging folder, no per-message file. Lane bodies, hashes and response bytes stay in memory on both hops (12, 15).

## Per-event write counts

| event | relay file writes |
|---|---|
| idle loop tick (SSE open, no events) | 0. State, journal, asks, forms and config writes happen only on the operations below; the ensure watcher writes nothing on a healthy tick. |
| inbound message accepted (passes the filter) | 1 state rewrite, awaited before delivery. A filtered duplicate or replay writes 0. |
| routing hint change (a prompt lands, `/new`, `/to`) | 1 state rewrite. One prompted message can therefore write state twice (the record, then the hint). |
| outbound event committed | 1 seen-journal append. At journal open and past 1 MiB or 16,384 lines: 1 compaction rewrite instead. |
| phone attachment fetched | 1 reserved inbox file, plus any oldest matching deletions `make_room` needed for the 200 MiB budget. A failed body write removes the reserved file again. |
| ask or form pushed | 1 registry rewrite before the push. Answer or remove: 1. Removing an absent id: 0. |
| control topics add or remove | 1 config rewrite when accepted; a refused edit writes 0. |
| bridge lane delivery or queue, inbox poll, wake poll and ack, control prompt and reply | 0 bridge files, in memory only. A landed prompt adds only its routing-hint state rewrite above. |
| relay start | 1 lock create-new, 1 lock phase rewrite at ready, 1 endpoint write, 1 journal open compaction; `server.yml` 1 direct rewrite only when its text differs; `ntfy-deploy.json` 1 direct rewrite only when the startup auto-switch picks a different `active`. Clean state, asks and forms files write 0 at open; a corrupt one is renamed aside instead. |
| clean relay stop | `ntfy-relay-endpoint.json` removed and the lock removed; 0 writes. |
| log line | 1 append on the writer thread, with no sync per line. At 5 MiB the next line first rotates the file to `.1` (previous `.1` removed first). |
| ensure tick, start or failure | healthy tick 0; a start or failure flush appends 1 line to `logs/relay-ensure.log`. A Linux spawn also opens `logs/relay-stdout.log` and `logs/relay-stderr.log` for the daemon. |
| `ntfy-deploy init` | 1 create-new record write; an existing record refuses and writes 0. |
| mode or profile change | 1 deploy record rewrite. |
| install | per changed binary: 1 previous rename and 1 staged copy with rename; unchanged binary 0. Each absent config 1 direct write; bootstrap `server.yml` 1 temp-staged rewrite; native binary 0 when current, else 1 extract, 1 previous rename and 1 commit rename; license 1 copy only when its bytes differ. |
| `ntfy-auth apply` | 1 token temp write and rename only when a new token is minted and written; an already listed token 0. |
| `ntfy-deploy remove` | deletions only, per Files written above; 0 writes to configs, token, state, asks, forms, journal, logs or native data. |

## Logs and repeated-failure gating

- `relay.log` lines carry a timestamp, a level and a message: ids, counts and byte sizes only, never message bodies, topic names, request URLs, hashes or tokens. Newlines inside a message are flattened, so a title or an error cannot forge a log line.
- One writer thread owns the append handle. Callers enqueue formatted lines, so a slow disk or a rotation cannot stall the runtime loop; a failed write drops the line and reopens on the next line, and no line is synced per write. Lines below the configured level are dropped before any file write.
- Rotation keeps one copy. `relay.log` rotates at 5 MiB before the next line; the ensure log, the Linux spawn stdout and stderr logs, and the child log rotate at open when already at least 1 MiB. In every case the previous `.1` copy is removed first.
- There is no relay-wide stuck-report rule. Gating is per producer: discovery warnings and detail lines print only when their signature changes; outbound overflow and drop notices print at most once per 60 s; a failed seen journal closes its handle, warns once, and retries no oftener than every 60 s, warning again per failed retry.
- `native/data/ntfy.log` is the ntfy child's own stdout and stderr plus one relay start header line per child start. The content rule above binds relay lines, not what the child prints.

## Files only read

- `ntfy-auth.json` at `ntfy-auth apply` and `status`. Written only as an install default or a `--migrate-native` rewrite; the daemon never reads it.
- `ntfy-token.txt` at daemon start and at auth status. Rewritten only by `ntfy-auth apply`, above.
- `ntfy-deploy.json` by the daemon edge, by the native startup auto-switch for the active profile, and by `ntfy-deploy status`. Written by `init`, `mode`, the profile commands and the native startup auto-switch (only `active`, one direct write when the choice differs); the installer never writes it.
- `ntfy-relay-endpoint.json` before every control client call, re-read on the one 401 retry. Written and removed by the daemon.
- The lock file by `ensure` and by status reads. Written and removed by the daemon.
- `ntfy-relay-managed.json` existence by `ensure` at logon. Written and removed only by install.
- `ntfy-relay.json` at daemon start and by status and install reads. Rewritten only as pinned above: install default or migration, and control topics edits.
- The native binary and `native/LICENSE-ntfy` by install byte compares and by the daemon's child start check. Placed only by install.
- Every project folder under a served root, for discovery scans. Inside a project folder the relay writes only `<files.inboxDir>` attachment files and their prune deletions.
- Container definition files an operator places for a container root, to plan and apply. The daemon writes none of them.

## Native child files

The relay creates the native data folder (default `native/data`) as a parent of the files below, at install and at child start. The folder holds `server.yml`, `ntfy.log` and the child's own storage.

- `server.yml`: install writes the bootstrap copy (listen and data folder, no base URL) through `server.yml.tmp`; the relay rewrites it directly at child start only when the rendered text differs, and only the child restarts when the active base URL changes (10, 13).
- `ntfy.log`: append handle opened per child start with one relay header line; rotated to `ntfy.log.1` at open past 1 MiB.
- Everything else in the data folder (the child cache, attachments and auth store) is written by the ntfy child itself. The relay never writes those files, and `remove` deletes only the binary and its previous copy; the data folder stays.

## Not written

- Lane bodies, inbox entries, wake records, control prompt and reply JSON, response bytes and every `bodyHash`: in memory only on every hop (12, 15). Prompt-attachment digests are verified in memory at the relay and forwarded nowhere (15).
- Turn text and message bodies: never to a relay file. State and journal hold ids and cursors only; asks and forms hold their registry records (ids, topics, clamped titles and form fields, by design); fetched attachment bytes go to the project inbox file pinned above.
- Hash files, persisted digests and config-carried hashes: none anywhere (15). Web route ask and result records stay in memory through the gatehouse carrier (16); no result file is written.
- Host routes, firewall rules, DNS records and scheduled-task state beyond the one install-owned startup entry: the daemon writes none of them (10, 13, 14).
- OpenCode config or state files: none written and none needed; the relay reaches the session API over HTTP only (00).
