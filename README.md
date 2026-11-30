# UniMount

Native macOS utility for **mounting and formatting external drives** whose filesystems macOS does
not support natively — Windows NTFS, Linux ext2/3/4 and Btrfs, plus FAT32/exFAT for interchange.

| Area | Planned for v1 |
| --- | --- |
| Formats | NTFS (rw), ext4/ext3/ext2 (rw), FAT32, exFAT; Btrfs read-only |
| Host | macOS only — one universal2 build for Apple Silicon **and** Intel |
| Volume provider | FSKit on macOS 15.6+; kext-free FUSE fallback for older Intel Macs |
| Core | Pure Rust workspace (`crates/`), no `unsafe` outside the block-device boundary |
| UI | SwiftUI app + FSKit extension + privileged helper (all universal2) |

Current state: the Rust backend is implemented and tested. The macOS FSKit app/extension and
privileged helper are not built yet, so volumes are read/written through the backend CLI rather
than appearing in Finder.

## Status

| Phase | Scope | Code |
| --- | --- | --- |
| 0 | Architecture, contracts, ADRs, repo layout | done |
| 1 | Rust core, block layer, FAT32 probe/mount/format, NTFS probe | **done** (Finder integration next) |
| 2 | macOS app: drive detection, mount/unmount/eject; FAT32 read-write; NTFS read-write engine; helper + FSKit extension | in progress |
| 3 | Btrfs (ro), Intel/universal2 validation, release hardening | not started |

## Working today

```bash
cargo test --workspace                     # 18 tests, no root, no real disk
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p unimount-cli -- probe  disk.img     # identify FAT32
cargo run -p unimount-cli -- ls     disk.img
cargo run -p unimount-cli -- cat    disk.img NOTES.TXT
cargo run -p unimount-cli -- put    disk.img local.txt NOTES.TXT   # read-write
cargo run -p unimount-cli -- rm     disk.img NOTES.TXT
cargo run -p unimount-cli -- format disk.img --fs fat --label BACKUP --yes --force
```

Implemented: FAT12/16/32 mount (read-only or read-write), LFN create/read/write/delete, FAT32
format with verification, bounded/bounds-checked parsing, path-traversal rejection, read-only
mount default, format guard requiring `--force` on an existing filesystem. Validated against
`newfs_msdos`/`hdiutil` images and a macOS `fsck_msdos`-clean volume.

### macOS app

A native AppKit window lists external volumes with filesystem, size and mount state. Select a
volume to **Mount**, **Unmount** or **Eject**; the footer reports whether the Rust backend was found
(bundled in `Contents/Resources` or on `PATH`). No Xcode or Swift toolchain is required — the app is
Objective‑C built with the Command Line Tools, and the Rust CLI is embedded as a universal binary.

```bash
tools/scripts/test-macos-app.sh          # 19 unit checks + real mount/unmount E2E
tools/scripts/build-macos-app.sh arm64   # dist/UniMount-0.2.0-arm64.dmg
tools/scripts/build-macos-app.sh x86_64
tools/scripts/build-macos-app.sh universal
```

All DMGs are ad-hoc signed (not notarised); right-click → Open on first launch. Headless modes:
`UniMount --list`, `--mount <diskNsM>`, `--unmount <diskNsM>`, `--eject <diskNsM>`.

Not implemented yet: NTFS mount/format (probe only), FAT mkdir/rename/truncate, ext/exFAT/Btrfs
(boot parsing only in docs), and the FSKit extension that exposes backend-owned mounts in Finder.

See [`docs/roadmap.md`](docs/roadmap.md) for the phase gates.

> **README maintenance:** this file is updated at every phase gate — status table, capability
> matrix, compatibility tiers, and quick-start commands. Until code exists for a feature it stays
> marked "not started" here. Design detail lives in `docs/`, not in this file.

## Repository map

```
docs/            HLD, LLD, ADRs, interface contracts, filesystem and security specs
apps/macos/      AppKit app, FSKit extension, privileged helper, menu-bar agent
crates/          Rust workspace: core domain, filesystem drivers, platform adapters
platform/        macOS packaging inputs: entitlements, launchd plists, notarisation, Info.plist
proto/           Interface definition sources (UniFFI UDL, XPC protocol)
tests/           Cross-crate suites: integration, e2e, compatibility, fuzz, soak, perf
tools/           Developer scripts, disk-image fixtures, CI helpers
packaging/       Release recipes (DMG/PKG)
config/          Default configuration and JSON schemas
third_party/     Vendored sources, patches, and license inventory
.github/         CI/CD workflow definitions
```

## Documentation

- [High-level design](docs/hld.md) and [low-level design](docs/lld.md)
- [Crate catalog](crates/README.md) and [data flows](docs/data-flows.md)
- [Filesystem support](docs/filesystems.md) and [interface contracts](docs/api-contracts.md)
- [macOS platform](docs/macos-platform.md) and [application layout](apps/macos/README.md)
- [Security](docs/security.md) and [quality/TDD](docs/quality.md)
- [Build and release](docs/operations.md), [roadmap](docs/roadmap.md), [glossary](docs/glossary.md), [ADRs](docs/adr/README.md)

## Ground rules

1. **No `unsafe` outside `unimount-block`.** Raw sector I/O is the only place that needs it.
2. **Tests precede code.** Every module lands with a failing test in the same commit (see TDD workflow).
3. **Data integrity beats features.** No write path ships without a crash-consistency test.
4. **Least privilege.** The UI never touches `/dev/*`; only the signed helper does.
5. **Every filesystem driver is optional.** A driver that fails to load must degrade to read-only,
   never to a mount that silently corrupts data.

## License

MIT — see [LICENSE](LICENSE).
