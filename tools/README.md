# Developer Tooling

Scripts and fixtures that make the repo workable. Nothing here ships.

```
tools/
├── scripts/    bootstrap, build, test, lint, bindings, universal2 and DMG steps
├── fixtures/   generators for golden disk images (real mkfs/mkntfs invocations)
└── ci/         CI helpers: path filters, cache keys, release gates
```

## Planned scripts (Phase 1)

| Script | Purpose |
| --- | --- |
| `bootstrap.sh` | Verify toolchains, install pinned cargo tools, fetch fixtures |
| `fetch-fixtures.sh` | Restore compressed golden images |
| `gen-bindings.sh` | cbindgen + uniffi-bindgen into the build directory |
| `build-xcframework.sh` | lipo arm64 + x86_64 static libs into one xcframework |
| `check-universal.sh` | Fail if any shipped binary lacks `x86_64` or `arm64` |
| `make-dmg.sh` | Package an existing signed Release `.app` into a DMG (no rebuild) |
| `test-fast.sh` | fmt + clippy + unit/integration (no privileges, no real disks) |
| `test-nightly.sh` | Compatibility, fault matrix, fuzz smoke, perf |
| `render-diagrams.sh` | Mermaid → SVG for release notes |

## Conventions

All scripts are bash with `set -euo pipefail`, safe to re-run, and print what they will do. Exit
non-zero with a one-line cause on failure; no silent fallbacks. Anything that touches a real device
requires an explicit argument, prints the resolved identity (serial + size) first, and needs
`UNIMOUNT_ALLOW_REAL_DEVICE=1`.

## Fixture generators (`tools/fixtures/`)

`make-ntfs.sh` (32/64 MiB, Windows-created copies + `mkntfs -F`), `make-ext.sh` (ext2/3/4 with
64-bit + metadata_csum), `make-fat.sh` (FAT12 floppy, FAT16, FAT32 4 KiB), `make-exfat.sh` (512 and
4096-byte sectors), `make-btrfs.sh` (single-device, zstd, subvolume), `make-dirty.sh` (interrupted
variants), `tree-manifest.sh` (`tree.json` with names/sizes/sha256). Fixed `SOURCE_DATE_EPOCH`
where supported; every image synthetic, checksummed and reproducible.

## CI helpers (`tools/ci/`)

`changed-areas.sh` (path filters), `cache-key.sh` (toolchain + lockfile), `check-docs-links.sh`,
`check-arch.sh` (lipo gate), `assert-no-unsafe.sh` (only `unimount-block`). Deterministic, runnable
locally, and they print the offending file/line on failure.
