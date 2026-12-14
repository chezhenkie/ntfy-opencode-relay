# Auth bootstrap

Status: implemented. `ntfy-auth apply|status` creates the one principal, its wildcard row, and the token file, and changes nothing on a second run. The specsheet is binding; operations 7.2 is the operator page.

## Why it exists

Per-topic ACL rows made every new subscription a host step: a topic that was never granted returned `403`. The wildcard row removes that step, and one principal with one token replaces the three users and two token files. Auth state lives in `auth.db` and changes only through the server CLI, so the bootstrap needs a small tool that runs those commands in order and writes the token once.

## Files

- `ntfy-auth.json`: config, in the relay install root, never in the OpenCode directories.
- `ntfy-token.txt`: the only token, written `0600` on Unix. The relay and each MCP process read it; the app keeps its copy.
- The relay start does not require the file. A missing or short file logs one WARN, the daemon keeps its lock and its control endpoint, and it attaches the token within a second of the file appearing, without a restart.
- No password file. `phone` receives a random password at creation that is never stored, printed, or used. The web UI has no login.

## Config

A container backend:

```json
{
  "version": 1,
  "container": "ntfy",
  "user": "phone",
  "topic": "*",
  "permission": "rw",
  "tokenLabel": "owner",
  "tokenFile": "ntfy-token.txt"
}
```

A native backend:

```json
{
  "version": 1,
  "native": {
    "binary": "native/ntfy.exe",
    "config": "native/data/server.yml"
  },
  "user": "phone",
  "topic": "*",
  "permission": "rw",
  "tokenLabel": "owner",
  "tokenFile": "ntfy-token.txt"
}
```

`ntfy-deploy install` writes the native backend on a fresh root, and `install --migrate-native` moves an existing container file to it. Spec 10 carries the installer rules.

- Strict JSON: unknown fields, another version, and a missing field fail with exit 2.
- Exactly one of `container` and `native` is required; both or neither is exit 2.
- `container`: the running container name, 1 to 64 characters of letters, digits, dot, dash, or underscore. The first character must be alphanumeric.
- `native.binary`: the pinned ntfy binary. `native.config`: the server config the relay writes. Each is an absolute path or a path under the install root, without a `..` segment. `install` writes the bootstrap config before it starts the relay, so a missing config fails with `start the relay once` only when the file was removed or the root was not installed; a missing binary fails with `run ntfy-deploy install`.
- `user`: 1 to 64 characters of letters, digits, dash, or underscore. A wildcard user is rejected.
- `topic`: 1 to 64 characters of letters, digits, dash, underscore, or `*`. `*` grants every topic, including one that does not exist yet.
- `permission`: `rw`, `read`, or `write`. `deny` is rejected: bootstrap with deny is a mistake, not a policy.
- `tokenLabel`: the label shown by `ntfy token list`, 1 to 64 characters of letters, digits, dot, dash, or underscore.
- `tokenFile`: a bare file name in the install root. Path separators, `..`, and a drive prefix are rejected, so the file cannot leave the root.

Default path: `NTFY_RELAY_HOME`, else the directory holding `ntfy-auth.exe`, plus `ntfy-auth.json`. No home-directory fallback.

## CLI

```powershell
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" apply
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" apply --dry-run
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" status
& "$env:NTFY_RELAY_HOME\ntfy-auth.exe" apply --config C:\path\to\ntfy-auth.json
```

- `apply` reads the state, then runs only the commands whose result is absent.
- `--dry-run` prints `plan:` lines for the commands it would run and changes nothing.
- `--config <path>` selects another auth config for either command; `--dry-run` is accepted by `apply` only.
- `status` reads the same state and creates nothing.
- Exit codes: 0 ok, 2 invalid config, 3 incomplete, 4 platform command or file failure.

Output never contains a token, only the file name. The first lines name the backend: `container: <name>`, or `backend: native` with the resolved `binary:` and `server:` paths.

## Commands

The tool runs exactly these forms, directly, never through a shell.

Container:

```text
docker exec <container> ntfy user list
docker exec -e NTFY_PASSWORD <container> ntfy user add --role=user <user>
docker exec <container> ntfy access <user>
docker exec <container> ntfy access <user> <topic> <permission>
docker exec <container> ntfy token list <user>
docker exec <container> ntfy token add --label=<label> <user>
```

Native:

```text
ntfy user list
NTFY_PASSWORD=... ntfy user add --role=user <user>
ntfy access <user>
ntfy access <user> <topic> <permission>
ntfy token list <user>
ntfy token add --label=<label> <user>
```

Every native command runs the configured binary with `NTFY_CONFIG_FILE` set to the configured server config, so the CLI reads the same `auth-file` the server uses. The password is generated in the tool and passed through the child environment, so it never appears in a command line. The string is 32 hex characters from `RandomState`, which is seeded from OS entropy, and it is dropped after the call.

## Apply sequence

1. Native whose `auth.db` does not exist yet (the config names `auth-file`; the file is absent): start `ntfy serve --config <config>` once, wait up to 15 seconds for the server to create the file, and stop the child after the run. ntfy creates `auth.db` on its first start and its CLI refuses every command until the file exists. An existing file starts nothing; a server this call started is stopped when `apply` returns, including after a failed command.
2. `user list` and match the configured user exactly. `*` in that table is the anonymous principal, not a user.
3. If the user is absent, `user add`; nothing else can run yet.
4. `access <user>` and look for the exact permission and topic pair. If absent, `access <user> <topic> <permission>`.
5. `token list <user>` and read the token file.
6. Replace the token when the file is missing, empty, malformed, or holds a value the server does not list; an unreadable file fails the run with exit 4. Write the returned token plus a newline to the file, `0600` on Unix; the bootstrap accepts a `tk_` token with 8 to 64 alphanumerics and does not enforce a fixed length.
7. A valid file token that the server lists is kept and no command writes.

A wiped token file is restored by one run. A stale file is replaced by a new token; old tokens stay until `tools\rotate-token.ps1 -User phone -RevokeOld <prefix>` removes them. The tool never revokes.

## Status

`status` prints the backend, the user, the access pair, and the token state, then `result: ok` or `result: incomplete`. The token state is `listed`, `file token not listed`, or `file missing`. Incomplete exits 3 and writes nothing. Native whose `auth.db` is absent reports the user and access as missing and the token file as missing or not listed, without starting the server.

## Dry run

A native dry run whose `auth.db` is absent starts nothing and reports the plan against an empty database. It prints the binary calls with the `NTFY_CONFIG_FILE` value and never writes the token file.

## Boundaries

- `auth.db` is never edited on the host, and no second server is started on the cache volume.
- The native start uses the relay's own server config and data folder; the tool writes no server config and no cache file.
- The tool reads no relay config, deploy config, or OpenCode file, and never restarts the relay. The relay does not run this tool either: it waits for the token file and attaches it on its own.
- It does not create a user with a password that anything uses, and it does not print a secret.
- Rotation, expiry, and revocation stay in `tools\rotate-token.ps1`, which rotates the configured user (phone in the shipped config) since 0.14.0. It reads `container` or `native` from `ntfy-auth.json`: a container runs the CLI through `docker exec`, a native root runs the pinned binary with `NTFY_CONFIG_FILE`. The native remove passes the token as an argument because that CLI has no stdin form; the container path keeps it off the host command line. A native root must have started once so `server.yml` and `auth.db` exist.
- The relay stays the only publisher; this tool writes auth state and the token file, nothing else.

## Tests

The crate tests use a fake `CommandRunner` and a fake server bootstrap, so they run no docker and no ntfy; the CI container job builds and runs the image separately. The suite covers config parsing and every rejected malformed config, exactly one backend, native path resolution, a first apply that creates all three, a second apply with no mutating command, a kept token file, a restored missing file, a replaced stale file, dry run, status in each token state, a command failure, missing token output, an unwritable file, `0600` on Unix, the CLI table parsers, the password format, the native binary and `NTFY_CONFIG_FILE` calls, the native bootstrap start and guard drop, and a native dry run and status that start nothing. The server module covers the `auth-file` line in single quotes, double quotes, bare and escaped, a relative path, a missing key, missing binary and config, and a real one-shot start on Unix.
