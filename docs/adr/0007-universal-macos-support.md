# 0007 — Universal binaries: FSKit on macOS 15.6+, FUSE fallback for older Intel

**Status:** accepted (2026-11-10)

## Context

The app must run on the latest Apple Silicon Macs **and** on older Intel Macs.

- FSKit (the only kext-free, notarisation-friendly way to publish a user-space filesystem)
  is **macOS 15.4+**, and 15.4/15.5 shipped with FSKit defects that made mounts unreliable
  (Apple FB17772372). Our practical floor is **macOS 15.6**.
- macOS 15.6 runs on Apple Silicon and on Intel Macs from ~2018 onward. Intel Macs from 2017
  and earlier are capped at macOS 12–14 and can never use FSKit.
- Therefore "support older Intel Macs" cannot be solved by code signing alone; it needs a
  second volume-provider backend.

## Decision

1. **Ship one universal binary** (`arm64` + `x86_64`) for every macOS artifact: app, FSKit
   extension, menu-bar agent, and privileged helper. No separate Intel download.
2. **Primary provider:** FSKit extension, used on macOS 15.6+ (both architectures).
3. **Fallback provider:** kext-free FUSE via **FUSE-T** (user-space NFS shim) on macOS 11–15.5,
   selected at runtime when FSKit is unavailable. macFUSE is *not* used: on Intel it installs a
   kext and demands reduced boot security, which contradicts our security posture.
4. **Tier 3:** macOS < 11 unsupported (documented, installer refuses).
5. The core is arch-agnostic and built with baseline target features (x86_64: SSE2 only,
   arm64: NEON baseline). No `target-cpu=native`; SIMD paths use runtime feature detection.

## Consequences

- Compatibility matrix, CI matrix, and acceptance tests must cover both architectures:
  [../macos-platform.md](../macos-platform.md).
- Two provider backends behind one Swift `VolumeProvider` protocol; both are thin, and all
  filesystem logic stays in Rust, so the fallback cannot diverge semantically by much.
- FUSE-T is a runtime dependency for Tier 2 only; install flow and degraded-capability badges
  (slower metadata, limited xattr fidelity) must be visible in the UI.
- Universal builds double build time and artifact size; CI caches per-arch artifacts and lipos
  at packaging time.
- Intel testing needs real hardware or a VM; CI keeps one Intel runner class for smoke tests
  and runs the full suite on Apple Silicon.

## Alternatives considered

- **FSKit only, Intel users on macOS 15.6+ only** — rejected: excludes the requested older
  Intel hardware.
- **macFUSE on Intel** — rejected: kext + reduced boot security; conflicts with ADR-0003.
- **Separate Intel build** — rejected: doubles release surface and support matrix for no gain.
- **Lower FSKit floor to 15.4** — rejected: known mount defects in 15.4/15.5.
