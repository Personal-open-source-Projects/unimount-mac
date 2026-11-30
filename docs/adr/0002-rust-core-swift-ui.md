# 0002 — Rust domain core, host-native UI over a versioned FFI

**Status:** accepted (2026-11-10)

## Context

Filesystem parsing is memory-unsafe territory if written in C or C++;the product must handle malicious or corrupt external media. The UI, however, must feel native on
macOS and needs platform APIs (DiskArbitration, FSKit, SMAppService).

## Decision

- All filesystem knowledge, policy, and lifecycle live in Rust.
- The macOS app has a thin native UI + volume provider that talks to the core over a C ABI with
  a UniFFI-generated Swift binding. The same C ABI is what a future host would consume; no other
  host is built in v1.
- The FFI is explicit and versioned (`AbiVersion`), with `#[non_exhaustive]` option structs and
  opaque handles.

## Consequences

- Memory safety for the parsing surface; fuzzing is practical.
- Two build systems in play (Cargo + Xcode/SwiftPM), orchestrated by `tools/scripts`.
- The FFI is a first-class reviewed artifact: [../api-contracts.md](../api-contracts.md).
- Panics must be caught at the boundary; no `unwrap` in library crates.

## Alternatives considered

- **Pure Swift** — rejected: would require re-implementing NTFS/ext4 parsing three times and
  loses the Rust ecosystem crates.
- **C++ core with FFI** — rejected: memory-safety and fuzzing costs.
