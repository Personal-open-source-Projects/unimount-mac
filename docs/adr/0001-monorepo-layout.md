# 0001 — Single monorepo with a Rust workspace and host-native app targets

**Status:** accepted (2026-11-10)

## Context

The product ships one Rust core used by a macOS host integration (Swift/FSKit). Core and host
layers must version together: a helper/extension built against an older ABI than the app is a
data-corruption risk, not just an incompatibility. The product is macOS-only; there are no other
host targets.

## Decision

One repository containing:

- `crates/` — a Cargo workspace, one crate per bounded module, one per filesystem driver.
- `apps/` — the single host-native project (`apps/macos`: app, FSKit extension, helper).
- `proto/` — the single source of truth for FFI and IPC definitions, consumed by both sides.
- `platform/`, `packaging/`, `tools/` — build and release inputs.

CI builds all targets from the same commit and enforces the ABI version constant.

## Consequences

- Atomic cross-language changes; one PR can update core, UDL, Swift and tests.
- Repo grows large; mitigated by path-filtered CI and per-area CODEOWNERS.
- Requires a polyglot build driver (`tools/scripts`) rather than one package manager.

## Alternatives considered

- **Separate core repo consumed as a binary artifact** — rejected: ABI drift, slow iteration,
  no atomic test of host adapter against core.
- **Swift-first core with Rust only for raw I/O** — rejected: filesystem logic would need
  duplicating per host.
