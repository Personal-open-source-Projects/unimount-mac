# 0005 — One crate per filesystem behind a single driver trait

**Status:** accepted (2026-11-10)

## Context

Each filesystem has different on-disk structures, feature sets, and maturity. Some (NTFS, ext4)
are read-write from day one; others (Btrfs) are read-only until journaling is trustworthy. The
product must ship partial support without forking.

## Decision

- `unimount-fs` defines `FilesystemDriver` plus `ProbeReport`/`CapabilitySet` and a registry
  with deterministic match priority.
- Each filesystem is its own crate: `unimount-fs-{ntfs,fat,exfat,ext,btrfs}`, each with its own
  fuzz target, fixtures, and optional Cargo feature for read-write.
- Capabilities are data, not `if fs == ntfs` branches in the core. Formatting goes through the
  same driver, so "can format" and "can mount" stay consistent.
- Drivers never depend on each other or on `unimount-core`.

## Consequences

- Adding a filesystem = new crate + registry entry + capability metadata + fixtures. No core edits.
- Read-only drivers can ship early with `CapabilitySet { rw: false }`; the UI reflects it.
- Slight duplication of common B-tree/journal helpers; mitigated by `unimount-integrity` and a
  future shared `unimount-fs-util` crate (deliberately deferred until two drivers need it).
- MSRV and dependency policy apply per crate; a driver can be pulled from a release via a
  compile-time feature flag if a defect is found.

## Alternatives

- **Single `unimount-fs` crate with modules** — rejected: compile times, feature-flag tangles,
  harder to review or disable one driver.
- **Wrap existing C libraries (ntfs-3g, libext2fs)** — rejected for the default build: memory
  safety and licence surface. Permitted only as test oracles in `tests/compatibility`.
