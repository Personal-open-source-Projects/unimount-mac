# 0004 — Small privileged helper behind a narrow RPC surface

**Status:** accepted (2026-11-10)

## Context

Claiming a block device exclusively and writing to raw sectors needs root (or an equivalent
capability). Granting that to a GUI process — and to anything it loads, renders, or embeds — is
the largest attack surface in the product.

## Decision

One small privileged macOS component, with a minimal, typed command set:

```
preflight(identity) -> DeviceFacts + CapabilitySet
mount(identity, MountRequest) -> SessionHandle
unmount(session_id, UnmountMode)
format(preflight) -> FormatPlanToken          // no destructive work
format_execute(token, consent_nonce) -> JobId // destructive, audited
job_status(job_id) / cancel(job_id)
subscribe_events() -> EventStream
```

Hardening requirements (normative):

- No shell-outs, no dynamic command execution, no network access, no config-file parsing that
  can redirect paths.
- Peer validation: code-signature and team-ID validation of the connecting client via the XPC
  audit token, plus a bundle-ID allow-list; re-checked before any destructive operation.
- Every command validates a typed `DeviceIdentity`, never a raw path.
- Rate limits and a single concurrent destructive job per device.
- Full audit log of destructive operations (who, what identity, when, result), append-only.
- Runs as a separate signed binary/bundle, updates atomically with the app.

## Consequences

- The UI degrades gracefully when the helper is missing/denied (read-only discovery still works).
- Helper must be fuzzed (IPC decoder) and reviewed with the same rigour as the drivers.
- More packaging complexity: `SMAppService` registration and launchd lifecycle.

## Alternatives

- **`sudo` prompts per operation** — rejected: poor UX, shell injection risk, no persistent claim.
- **Launch the whole app as root** — rejected: unacceptable exposure.
- **AuthorizationExecuteWithPrivileges** — rejected: deprecated and unsafe.
