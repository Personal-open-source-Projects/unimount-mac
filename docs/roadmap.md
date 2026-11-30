# Roadmap and Phase Gates

**Last reviewed:** 2026-11-10 · Update this file and `README.md` status at every gate.

## Phase 0 — Architecture baseline (current)

Deliverables: this skeleton, HLD/LLD, ADRs, contracts, threat model, TDD and test strategy.

Gate: design reviewed; no code exists; every folder has a purpose and an owner.

## Phase 1 — Read-only mount on macOS (universal2)

Scope:

- Cargo workspace manifests; `unimount-types`, `unimount-block` (macOS + `MemDevice`),
  `unimount-partition`, `unimount-fs`, `unimount-fs-ntfs`/`fat`/`exfat`/`ext` probe + read.
- FFI crate with `AbiVersion`, handle registry, event polling; UniFFI Swift wrapper.
- SwiftUI device list; FSKit extension that publishes a read-only NTFS/ext4 volume.
- TDD harness from day one; fuzz smoke per driver.

Gate: mount a real NTFS and ext4 USB drive read-only on both an M-series and an Intel Mac;
`lipo -archs` gate in CI; zero writes to the device (verified by checksum).

## Phase 2 — Read-write and formatting

Scope:

- `unimount-integrity` journal + barrier ordering; RW for NTFS, exFAT, FAT32, ext2/3/4.
- `unimount-format` with preflight/plan-token/consent, verification read-back.
- Privileged helper, `SMAppService`, IPC contract + fuzzed decoder, audit log.
- Fault-injection matrix and soak suite green; Windows/Linux read-back verification.

Gate: create/write/delete data, detach at random points 1,000 times with no unmountable volume;
`ntfs-3g`/`e2fsck`/`fsck.exfat` clean afterwards; format round-trips on Windows and Linux.

## Phase 3 — Format coverage and release hardening

Scope:

- macOS only; Windows/Linux host applications are out of scope (see ADR-0001). The product
  reads and writes Windows/Linux filesystem *formats*.
- Btrfs read-only; ext4 feature coverage gaps; performance budgets enforced on the slowest
  supported Intel Mac as well as Apple Silicon.
- Tier 2 FUSE-T provider shipped and tested; accessibility and localisation pass.
- SBOM + signed, notarised packages; security review of the helper IPC and format pipeline.

Gate: release matrix green on macOS 15.6+ arm64, macOS 15.6+ Intel, and macOS 13 Intel (Tier 2);
security review signed off; performance budgets met on the slowest supported hardware.

## Future (explicitly unscheduled)

- Btrfs writes, snapshots, subvolume management; RAID/LVM assembly.
- Host support beyond macOS is **not** on the roadmap.

## Backlog (not committed)

- APFS/HFS+ interop experiments; ext4 bigalloc/inline_data writes; Btrfs writes; snapshot browsing.
- Translated UI strings for a first non-English locale.
