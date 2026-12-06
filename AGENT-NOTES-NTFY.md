# Relay deployment shapes: standalone and managed

Status: current. The old relay-side manager decision record was removed from the public tree; the external manager's contract and build plan live with that project, not here.

- Standalone is the live path: one logon task or systemd user unit runs `ntfy-relay ensure` at start. The task action is the relay binary directly; there is no VBS, no watchdog and no resident script.
- Managed roots are supported and described in `docs/managed-root.md`. `install --no-autostart` removes the startup entry, writes `ntfy-relay-managed.json` with `{"version":1,"mode":"managed"}`, stops a live relay and does not start one. Plain `install` restores the startup entry.
- The manager is external: no manager code or definition files are written by this repository. The relay exposes `run`, `ensure`, `status`, the lock, state, log and config; start and stop are `run` and `ntfy-admin stop` with a 15 second grace. A manager that starts only the relay covers native roots; a managed container root needs a manager that also owns the Podman machine and the container.
- The native backend, front and edge are built and live. The relay keeps `ntfy.server` on loopback and the front on loopback; the edge binds the active `direct` profile's interface address on the profile port, and a `proxy` profile leaves the forwarder to the VPN client. `ntfy-deploy.json` holds `version`, `active` and `profiles`; the portproxy route is retired, and a switch needs no elevation and writes no host network state. The container shape remains supported and is proxy-only.
