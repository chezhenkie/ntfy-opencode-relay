# Android app: server profiles

Status: planned, not started. The WSL Android toolchain (JDK 17, SDK 36, build-tools 36.0.0) and the upstream clone are ready; the fdroid baseline build has not run. Upstream is `binwiederhier/ntfy-android`; an issue comes before the PR. The fork is only the PR source, not a maintained app.

## Problem

The app stores the server URL in every subscription. `Subscription` is unique on `(baseUrl, topic)`, and the default server setting only applies to new subscriptions. A VPN switch changes the host address, so every topic must be removed and re-added; with tens of topics the switch is impractical. Two subscriptions per topic would duplicate notifications and split read state.

## Goal

Named server profiles with one active profile. Switching re-binds every subscription to the selected profile in one action, keeping topic names, read state and local history. No server change; both URLs can point at the same ntfy instance on different addresses.

## Upstream

- `binwiederhier/ntfy-android`, default branch `main`, one code maintainer (Philipp C. Heckel); 192 contributors are mostly translations.
- Open account-sync PRs #196 (sync planner), #197 (account login/logout) and #157 (sync subscriptions with the account). They change subscription storage and the account-to-server relation; agree the rule before coding.
- Kotlin, about 60 source files and 16k lines including tests, XML layouts, Room, OkHttp, one foreground service.
- Precedent: VoxCtrl PR #206 from the `chezhenkie` fork; same fork, branch and PR mechanics.

## Process

1. Open an issue with the problem, the profile model and the account-sync rule, linking #157, #196 and #197. Wait for the maintainer's direction.
2. Fork `binwiederhier/ntfy-android` under `chezhenkie`; branch off `main`; one PR to `binwiederhier/ntfy-android:main`. The fork hosts the branch only.
3. The PR names the issue, the files, the tests and the account-sync interaction. Answer review; no force-push without asking.

## App behavior

- Settings gains a "Server profiles" list. A profile is a name plus a base URL; the user, custom headers and certificates already keyed by that URL belong to it. The active profile is ticked and is the default for new subscriptions.
- Add and edit a profile: name, URL, optional credentials; validate the URL. The existing base URLs in the database can seed the list.
- Switch: confirmation "Move all N topics to <profile>?". On confirm, update every subscription's `baseUrl` in one Room transaction, restart the foreground service and WebSocket, and show the connection state. Local notifications and read state stay; the old profile stays for switching back.
- Conflict: if the target already has a subscription for a topic, stop and list the conflicts; do not merge silently.
- Unreachable target: validate `/v1/health` first and offer to switch anyway; the switch itself is local.
- Account sync: an ntfy account belongs to one server. While logged in, a switch must either disable sync, move to the profile's account, or be blocked. The first PR states the rule; this is the issue's main question.
- Backup and restore include profiles; a restored backup must not leave subscriptions on an unknown URL.

## Data

- First cut needs no new table: a profile is a name for an existing base URL, and `User`, `CustomHeader`, `TrustedCertificate` and `ClientCertificate` are already keyed by that URL. Names can live beside the existing default-server setting.
- If profiles need persistence beyond names, add `ServerProfile(name, baseUrl)` with a Room migration.
- The switch is one transaction over `Subscription` rows. Account-sync tables are untouched, but the rule above still applies.

## Tests

- Repository: all subscriptions move; a conflict stops the switch; the transaction rolls back on failure.
- Service: the connection ID changes and the WebSocket restarts.
- Backup and restore: profiles and base URLs survive.
- UI: active profile, confirmation count, conflict list.
- No server or token change.

## Open

- Account-sync interaction: disable sync, per-profile account, or block the switch while logged in.
- Delete a profile: what happens to subscriptions still on it.
- Health check before switching, and whether an unreachable target can be saved.
- Feature name: "Server profiles" against extending the existing "Default server" screen.
- Upstream acceptance; a fork is the fallback, not the default.

## Files

- `app/src/main/java/io/heckel/ntfy/db/Database.kt`
- `app/src/main/java/io/heckel/ntfy/db/Repository.kt`
- `app/src/main/java/io/heckel/ntfy/ui/DefaultServerFragment.kt` or a new profile screen
- `app/src/main/java/io/heckel/ntfy/service/SubscriberService.kt`
- `app/src/main/java/io/heckel/ntfy/backup/Backuper.kt`
- tests under `app/src/test`
