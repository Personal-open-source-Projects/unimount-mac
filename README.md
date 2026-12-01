# UniMount

Native macOS utility for **mounting and formatting external drives** whose filesystems macOS does
not support natively — Windows NTFS, Linux ext2/3/4 and Btrfs, plus FAT32/exFAT for interchange.

| Area | Planned for v1 |
| --- | --- |
| Formats | NTFS (rw), ext4/ext3/ext2 (rw), FAT32, exFAT; Btrfs read-only |
| Host | macOS only — one universal2 build for Apple Silicon **and** Intel |
| Volume provider | NFS loopback today; FSKit extension on macOS 15.6+ planned (kext-free) |
| Core | Pure Rust workspace (`crates/`), no `unsafe` outside the block-device boundary |
| UI | AppKit app + FSKit extension + privileged helper (all universal2) |

Current state: the Rust core mounts and edits FAT12/16/32, NTFS and ext2/3/4 volumes, and formats
FAT32, through the `unimount` CLI. `unimount serve` publishes a mounted volume in Finder over an NFS
loopback, so drives are usable without the FSKit extension. The native app lists external volumes
and mounts, unmounts and ejects them through DiskArbitration. The FSKit extension and privileged
helper are not built yet.

## Status

| Phase | Scope | Code |
| --- | --- | --- |
| 0 | Architecture, contracts, ADRs, repo layout | done |
| 1 | Rust core, block layer, FAT/NTFS/ext drivers, FAT32 format, CLI | **done** |
| 2 | macOS app: drive detection, mount/unmount/eject; FAT32 read-write; NTFS read-write engine; helper + FSKit extension | in progress (app and drivers done; helper + FSKit next) |
| 3 | Btrfs (ro), Intel/universal2 validation, release hardening | not started |

## Working today

```bash
cargo test --workspace                     # 52 tests, no root, no real disk
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p unimount-cli -- probe  disk.img     # identify FAT, NTFS or ext
cargo run -p unimount-cli -- info   disk.img     # filesystem, label, size, root listing
cargo run -p unimount-cli -- ls     disk.img
cargo run -p unimount-cli -- cat    disk.img NOTES.TXT
cargo run -p unimount-cli -- put    disk.img local.txt NOTES.TXT   # read-write
cargo run -p unimount-cli -- rm     disk.img NOTES.TXT
cargo run -p unimount-cli -- format disk.img --fs fat --label BACKUP --yes --force
cargo run -p unimount-cli -- serve  disk.img --mountpoint /tmp/volume  # appears in Finder
```

Implemented: FAT12/16/32 mount (read-only or read-write) with LFN create/read/write/delete and
FAT32 format with verification; NTFS read-write through `rust-fs-ntfs` (MFT, indexes, `$Bitmap`
allocation, journal replay) which refuses read-write on a dirty volume; ext2/3/4 read-write through
the vendored `rust-fs-ext4` engine. All of it sits behind bounded, bounds-checked parsing,
path-traversal rejection, a read-only mount default and a format guard requiring `--force` on an
existing filesystem. `unimount serve` exposes a mounted volume to Finder through an NFS loopback
(needs root without `--mountpoint`). Validated against `newfs_msdos`/`hdiutil` images and a macOS
`fsck_msdos`-clean volume.

## Requirements

| Requirement | Needed for | Notes |
| --- | --- | --- |
| macOS 12.0 or later | running the app | Apple Silicon and Intel |
| Rust 1.83+ (stable, via `rustup`) | backend, CLI and tests | `rustup target add aarch64-apple-darwin x86_64-apple-darwin` for universal builds |
| Xcode Command Line Tools | app bundle and DMG | `xcode-select --install`; provides `clang`, `codesign`, `lipo`, `hdiutil`. No Xcode project or Swift toolchain is used. |

No root access, developer certificate or notarisation account is needed to build or run locally.

## Installation

### From a DMG

1. Build the DMG (or download a release asset): `dist/UniMount-0.3.0-universal.dmg`.
2. Open the DMG and drag **UniMount** into **Applications**.
3. On first launch, right-click the app and choose **Open** — the DMGs are ad-hoc signed, not
   notarised. Alternatively clear the quarantine flag:
   ```bash
   xattr -dr com.apple.quarantine /Applications/UniMount.app
   ```

Mount, unmount and eject go through DiskArbitration, so no privileged helper or admin password is
required. Formatting still runs through the bundled `unimount` CLI
(`/Applications/UniMount.app/Contents/Resources/unimount`).

### From source

```bash
cargo build --release -p unimount-cli          # backend CLI
tools/scripts/build-macos-app.sh universal     # dist/UniMount.app + DMG
open dist/UniMount.app
```

Copy `dist/UniMount.app` to `/Applications` if you want it to survive cleaning the build output. The
app looks for the backend at `Contents/Resources/unimount` first, then on `PATH`, and shows which one
it found in the window footer.

## Building the DMG

```bash
tools/scripts/build-macos-app.sh            # universal (default)
tools/scripts/build-macos-app.sh arm64      # Apple Silicon only
tools/scripts/build-macos-app.sh x86_64     # Intel only
```

Artifacts:

| Path | Contents |
| --- | --- |
| `dist/UniMount.app` | App bundle with the `unimount` backend in `Contents/Resources` |
| `dist/UniMount-0.3.0-<arch>.dmg` | Compressed HFS+ DMG with the app and an `/Applications` symlink |

The script clang-compiles the Objective‑C sources (deployment target macOS 12.0), builds the release
CLI for each installed Rust target and `lipo`s the slices into the bundle, ad-hoc signs the app, then
verifies the bundle and creates the DMG with `hdiutil`. If a Rust target is not installed it is
skipped with a warning, so a `universal` DMG can still end up with a single slice — check with
`lipo -archs dist/UniMount.app/Contents/MacOS/UniMount dist/UniMount.app/Contents/Resources/unimount`.

`dist/` is scratch output: it is gitignored and carries a `.metadata_never_index` marker so local
builds stay out of Spotlight. Release signing and notarisation are covered in
[`docs/operations.md`](docs/operations.md).

## Tests

```bash
cargo test --workspace                           # 52 Rust tests, no root, no real disk
cargo clippy --workspace --all-targets -- -D warnings
tools/scripts/test-macos-app.sh                  # 32 app checks + mount/unmount end-to-end
```

- The Rust suites use in-memory devices and generated images, so they need neither privileges nor
  attached hardware. Run a single case with `cargo test -p <crate> <name>`.
- `test-macos-app.sh` compiles the app and its checks with `clang`, then attaches a throwaway 64 MiB
  FAT image with `hdiutil` and exercises detect → mount read/write → unmount → mount read-only. It
  uses a temporary image and detaches it on exit.
- The vendored `rust-fs-ext4` engine is excluded from the workspace (`Cargo.toml`); run its suite
  from its own directory with `cd vendor/rust-fs-ext4 && cargo test`.

### macOS app

A native AppKit window with a unified toolbar lists external volumes with filesystem, size, mount
path and a tinted state badge. Select a volume to **Mount**, **Unmount** or **Eject**; the header
reports whether the Rust backend was found (bundled in `Contents/Resources` or on `PATH`) and the
footer shows the running version. No Xcode or Swift toolchain is required — the app is
Objective‑C built with the Command Line Tools, and the Rust CLI is embedded as a universal binary.

Headless modes: `UniMount --list`, `--mount <diskNsM>`, `--unmount <diskNsM>`, `--eject <diskNsM>`,
plus `--read-only` with `--mount`.

Not implemented yet: NTFS and ext formatting, FAT mkdir/rename/truncate, exFAT and Btrfs (the
crates are placeholders), partition-table parsing, and the FSKit extension plus privileged helper
that would make backend-owned mounts native Finder volumes.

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
vendor/          Vendored rust-fs-ext4 engine
tests/           Cross-crate suite placeholders: integration, e2e, compatibility, fuzz, soak, perf
tools/           App build/test scripts (disk-image fixtures and CI helpers are planned)
packaging/       Info.plist and planned DMG/PKG recipes
config/          Planned configuration and JSON schemas
third_party/     Licence, patch and vendor inventories (planned)
.github/         Developer README; CI workflows are planned, none are checked in yet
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
4. **Least privilege.** The app never touches `/dev/*`; mounting goes through DiskArbitration and
   raw-device writes stay in the backend, behind a future signed helper.
5. **Every filesystem driver is optional.** A driver that fails to load must degrade to read-only,
   never to a mount that silently corrupts data.

## License

MIT — see [LICENSE](LICENSE).
