# 0003 — FSKit user-space extension instead of a kernel extension or micro-VM

**Status:** accepted (2026-11-10) — macOS floor and Intel fallback amended by [ADR-0007](0007-universal-macos-support.md)

## Context

macOS before 15 shipped no way to add read-write filesystem support without a kernel extension
(kext) or running a micro-VM. Kexts require reduced boot security and are being deprecated; a VM
costs hundreds of MB of RAM and adds a copy on every I/O.

## Decision

Target **FSKit** with a user-space app extension on macOS 15.6+, which receives VFS callbacks
and is backed by the Rust core. FSKit is 15.4+ but 15.4/15.5 have mount defects, hence 15.6.
Older Intel Macs that cannot run 15.6 use a kext-free FUSE fallback instead of a kext
(see ADR-0007, `docs/macos-platform.md`).

## Consequences

- No SIP disable, no boot-security changes, manageable blast radius: a driver crash kills the
  extension, not the kernel.
- Performance is bounded by the extension boundary; measure with the budget in
  [../quality.md](../quality.md).
- Requires Developer ID signing, notarisation, and explicit user approval of the extension.
- FSKit API churn is a schedule risk; the host adapter is isolated in `apps/macos` so a
  fallback (FUSE via macFUSE) remains swappable.

## Alternatives considered

- **Kext (macFUSE-style)** — rejected: security posture, deprecation, notarisation friction.
- **Micro-VM (e.g. virtio-fs)** — rejected: memory footprint and I/O copy cost.
