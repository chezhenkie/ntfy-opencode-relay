# Managed root

A root is standalone by default: one logon task or systemd user unit runs `ntfy-relay ensure` at start, and the relay owns its ntfy child on a native root.

A root can instead be managed by an external process. `ntfy-deploy install --no-autostart` removes the startup entry, writes `ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, stops a live relay and does not start one. Plain `install` deletes the marker and restores the startup entry.

In a managed root the manager starts `<root>\ntfy-relay.exe run` (or `<root>/ntfy-relay run`) directly and stops it with `ntfy-admin stop` and a 15 second grace. It may read `ntfy-relay status`, the lock, the state file, the log and the config; it never reads the ntfy token. The relay side of the bridge-mode actions on the control endpoint is implemented: a manager that uses it reads the endpoint token for its own requests (`sessions`, `prompt`, `reply`, `stats` and `wake`) on the existing endpoint, and the /v1/bridge routes (`/v1/bridge`, `/v1/bridge/reply`, `/v1/bridge/inbox`, `/v1/bridge/ack`) are implemented and live in 0.7.11 on the same endpoint, with `frontAsleep` on `stats`; see spec 12 and the bridge-mode section in the README. The relay control client module itself is built in its own project. On a native root the relay owns the ntfy child and the manager starts only the relay. In a managed container root the manager also owns the container; the Docker daemon is the host's service, and a manager that starts only the relay covers native roots.

No manager code or definition files are written by this repository; the only managed file is `ntfy-relay-managed.json`. The manager's contract and build plan live in its own project. Standalone is the live path.
