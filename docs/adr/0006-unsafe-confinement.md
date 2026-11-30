# 0006 — `unsafe` confined to `unimount-block`

**Status:** accepted (2026-11-10)

## Context

Filesystem drivers parse untrusted, possibly malicious block content. Rust's guarantees only
hold if parsing stays in safe code. Raw device access, however, needs platform syscalls, and the
device path and buffer-alignment rules are awkward.

## Decision

- `unimount-block` is the only crate permitted `#![allow(unsafe_code)]`, and it must document
  every `unsafe` block with a `// SAFETY:` justification.
- Drivers consume `&dyn BlockDevice` (safe trait). No driver opens files, mmaps, or casts
  buffers.
- Parsing APIs take `&[u8]` and use explicit endian conversion; no `transmute`, no
  `bytemuck::cast` of on-disk structs, no unaligned struct overlay.
- Workspace lints deny `unsafe_code`, `unwrap_used`, `expect_used` in non-test code, and
  `clippy::indexing_slicing` where a slice index could panic on hostile input.

## Consequences

- All memory-safety risk is reviewable in one crate (~a few hundred lines per host backend).
- Slightly more copying when parsing headers; measured against the performance budget and
  accepted (headers are small relative to data I/O).
- Fuzzing is straightforward and is a release gate for every driver.

## Alternatives

- **Allow `unsafe` per crate** — rejected: unauditable surface.
- **Zero-copy struct overlay for speed** — rejected: unaligned/UB hazards from hostile media.
