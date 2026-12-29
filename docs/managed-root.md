# Managed root

A root is standalone by default: one logon task or systemd user unit runs `ntfy-relay ensure` at start, and the relay owns its ntfy child on a native root.

A root can instead be managed by an external process. `ntfy-deploy install --no-autostart` removes the startup entry, writes `ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, stops a live relay and does not start one. Plain `install` deletes the marker and restores the startup entry.

In a managed root the manager starts `<root>\ntfy-relay.exe run` (or `<root>/ntfy-relay run`) directly and stops it with `ntfy-admin stop` and a 15 second grace. It may read `ntfy-relay status`, the lock, the state file, the log and the config; it never reads the ntfy token. A manager that uses the control endpoint reads the endpoint token from `ntfy-relay-endpoint.json` for its own requests: the OpenCode actions (`sessions`, `prompt`, `reply`, `stats` and `wake`), the /v1/bridge routes (`/v1/bridge`, `/v1/bridge/reply`, `/v1/bridge/inbox`, `/v1/bridge/ack`) and the generic `POST /v1/herdr` executor, with `frontAsleep` on `stats`; the carrier POST routes take a `bodyHash` wrapper and answer wrapped. Spec 12 defines the routes; the relay control client module is built in its own project. On a native root the relay owns the ntfy child and the manager starts only the relay. In a managed container root the manager also owns the container; the Docker daemon is the host's service, and a manager that starts only the relay covers native roots.

No manager code or definition files are written by this repository; the only managed file is `ntfy-relay-managed.json`. The manager's spec and build plan live in its own project. Standalone is the default install state.
