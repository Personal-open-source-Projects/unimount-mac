# UniMount

Mount and format the drives macOS ignores. UniMount is an open-source (MIT) macOS utility for
reading and writing **NTFS**, **ext2/3/4** and **FAT32** volumes — with **exFAT** and read-only
**Btrfs** planned — using a pure-Rust filesystem core instead of kernel extensions, SIP changes or a
commercial driver.

This file is for people who want to **build, extend or contribute** to the project. If you just want
to install the app, start with the [root README](../README.md).

| | |
| --- | --- |
| Repository | <https://github.com/Personal-open-source-Projects/unimount-mac> |
| License | MIT (see [LICENSE](../LICENSE)) — no CLA |
| Language | Rust workspace + a small AppKit/Objective-C app |
| Platform | macOS 12+ on Apple Silicon and Intel; no other host is planned |
| Status | Early. The Rust core and CLI work; FSKit/Finder integration is next |

## Contents

- [What works today](#what-works-today)
- [Architecture](#architecture)
- [Getting started](#getting-started)
- [Try it on a throwaway image](#try-it-on-a-throwaway-image)
- [Build the macOS app](#build-the-macos-app)
- [Using the core as a library](#using-the-core-as-a-library)
- [Repository layout](#repository-layout)
- [Quality gates](#quality-gates)
- [Contributing](#contributing)
- [Where to start](#where-to-start)
- [Coding rules](#coding-rules)
- [Reporting bugs and security issues](#reporting-bugs-and-security-issues)
- [Documentation](#documentation)

## What works today

The Rust core mounts and edits real volumes, and the CLI drives it directly. The app currently
handles detection and mount lifecycle; Finder integration (FSKit) and privileged formatting are
still ahead.

| Filesystem | Probe | Mount (ro) | Mount (rw) | Format | Known gaps |
| --- | --- | --- | --- | --- | --- |
| FAT12/16/32 | yes | yes | yes | FAT32 only | directory create/rename, truncate not implemented |
| NTFS | yes | yes | yes | no | read-write refused on dirty volumes whose journal will not replay |
| ext2/3/4 | yes | yes | yes | no | driver is an adapter over the vendored `rust-fs-ext4` engine |
| exFAT | — | — | — | — | crate is a placeholder |
| Btrfs | — | — | — | — | planned read-only in Phase 3 |

Also working:

- File operations on mounted volumes: list, stat, read, write, create, delete; directory create,
  rename and truncate where the driver supports them (NTFS and ext do, FAT does not yet).
- `unimount serve` publishes a mounted volume through an NFS loopback server, so it appears in
  Finder. Without `--mountpoint` this needs root because it creates `/Volumes/<label>`.
- A native AppKit window with a unified toolbar and an inset volume list: drive symbol, name,
  `filesystem · size · mount path`, a tinted mount-state badge, an empty state, and light/dark
  appearance support. Mount, unmount and eject go through DiskArbitration; the footer shows the
  version. Headless `--list`, `--mount`, `--unmount`, `--eject` flags expose the same store.
- Read-only by default: writes only happen for commands that ask for them, and formatting requires
  `--yes` plus `--force` on a volume that already has a filesystem.

Not implemented yet: exFAT, Btrfs, NTFS/ext formatting, partition-table parsing, the FSKit
extension, the privileged helper and the menu-bar agent.

## Architecture

```text
AppKit app (detect, mount, unmount, eject)
        │  spawns / embeds
        ▼
unimount CLI ──► unimount-core    registry, mount sessions, format safety
                     │
                     ├── unimount-fs        FilesystemDriver / MountedFs traits
                     ├── unimount-fs-fat    FAT12/16/32
                     ├── unimount-fs-ntfs   NTFS (adapter over rust-fs-ntfs)
                     ├── unimount-fs-ext    ext2/3/4 (adapter over vendored rust-fs-ext4)
                     └── unimount-block     BlockDevice: raw file or /dev/rdiskN, only unsafe crate
```

| Crate | Role |
| --- | --- |
| `unimount-types` | Shared vocabulary: `FsId`, `MountOptions`, `FormatOptions`, `Error` with stable codes |
| `unimount-block` | `BlockDevice` trait and the macOS backend; the only place `unsafe` is permitted |
| `unimount-fs` | Driver contract: `FilesystemDriver`, `MountedFs`, bounded path parsing |
| `unimount-fs-fat` / `-ntfs` / `-ext` | Filesystem drivers |
| `unimount-core` | Driver registry, mount lifecycle, format guards |
| `unimount-nfs` | NFS loopback server used to expose a mount to macOS |
| `unimount-cli` | The `unimount` binary |
| `unimount-testkit` | `MemDevice` and test helpers — dev-dependency only |
| `unimount-fs-exfat`, `-fs-btrfs`, `-partition`, `-format`, `-security`, `-ipc`, `-ffi`, `-integrity`, `-telemetry` | Placeholders with no implementation yet |

The vendored ext engine lives in [`vendor/rust-fs-ext4`](../vendor/rust-fs-ext4). It is excluded
from the workspace so it can be linted and tested on its own; its `PROVENANCE.md` records where
the code came from, and UniMount keeps its local fixes inside `vendor/`.

## Getting started

Requirements:

| Tool | Needed for |
| --- | --- |
| macOS 12.0+ | everything |
| Rust 1.83+ stable (`rustup`) | core, CLI, tests |
| Xcode Command Line Tools | app bundle, `hdiutil`, `clang` — no Xcode project or Swift toolchain |

```bash
git clone https://github.com/Personal-open-source-Projects/unimount-mac.git
cd unimount-mac

cargo build --workspace
cargo test --workspace
cargo run -p unimount-cli -- --help
```

No root access, Apple developer account or real disk is needed to build or test. Tests use
in-memory devices and generated images.

## Try it on a throwaway image

These commands were run against a 64 MiB image with `newfs_msdos`. Never point them at a disk that
holds data you care about.

```bash
# Create and format a raw image (hdiutil prints the device node to use)
dd if=/dev/zero of=/tmp/unimount.img bs=1m count=64
hdiutil attach -nomount /tmp/unimount.img        # prints e.g. /dev/disk5
newfs_msdos -F 32 -v UNIMOUNT /dev/disk5
hdiutil detach /dev/disk5

cargo run -p unimount-cli -- probe /tmp/unimount.img
cargo run -p unimount-cli -- put   /tmp/unimount.img README.md NOTES.TXT
cargo run -p unimount-cli -- ls    /tmp/unimount.img
cargo run -p unimount-cli -- cat   /tmp/unimount.img NOTES.TXT
cargo run -p unimount-cli -- rm    /tmp/unimount.img NOTES.TXT

# Format: requires --yes, and --force only when a filesystem already exists
cargo run -p unimount-cli -- format /tmp/unimount.img --fs fat --label BACKUP --yes --force
```

Commands accept either an image file or a device path. Commands that write open the device
read-write; on a read-only device they fail with `io.read_only` instead of touching the disk.

To check an NTFS or ext4 drive you need a real (spare) device: unmount it in Finder first, then use
`diskutil list` to find its `/dev/diskN` node.

## Build the macOS app

```bash
cargo build --release -p unimount-cli
tools/scripts/build-macos-app.sh            # universal2 by default
tools/scripts/build-macos-app.sh arm64      # Apple Silicon only
tools/scripts/build-macos-app.sh x86_64     # Intel only

open dist/UniMount.app
```

The script compiles the Objective-C sources with `clang`, builds the release CLI for each installed
Rust target, `lipo`s them into `dist/UniMount.app`, ad-hoc signs the bundle and produces
`dist/UniMount-<version>-<arch>.dmg`. `dist/` is build output and is gitignored.

The app looks for the backend at `Contents/Resources/unimount` first, then on `PATH`.

## Using the core as a library

The filesystem work is not tied to the CLI. `unimount-core` takes any path or `BlockDevice`, so you
can read a volume inside your own tool, test harness or host adapter:

```toml
# Cargo.toml — pin a commit; the API is 0.x and not stable yet
dependencies.unimount-core = { git = "https://github.com/Personal-open-source-Projects/unimount-mac", rev = "<commit>" }
```

```rust
use unimount_core::Backend;
use unimount_types::MountOptions;

fn main() -> unimount_types::Result<()> {
    let backend = Backend::new();
    let session = backend.mount("/dev/disk4s1", MountOptions { read_only: true })?;

    println!("{} labelled {:?}", session.report().fs, session.label());
    for entry in session.list("")? {
        println!("{:<40} {:>10}", entry.name, entry.size);
    }

    session.unmount()?;
    Ok(())
}
```

For tests, implement `unimount_block::BlockDevice` over your own buffer, or use
`unimount_testkit::MemDevice`. Drivers implement `unimount_fs::FilesystemDriver`, so a new
filesystem can be added without touching `unimount-core`. The crate APIs are pre-1.0: pin a commit
rather than relying on `main`, and open an issue if you need a stable seam.

## Repository layout

```text
crates/          Rust workspace: types, block layer, drivers, core, NFS, CLI, testkit
vendor/          Vendored third-party engines and local patches (rust-fs-ext4)
apps/macos/      AppKit app; FSKit extension, helper and menu bar are planned
proto/           FFI/XPC definitions (not built yet)
platform/        Packaging inputs: entitlements, launchd plists, Info.plist
packaging/       DMG/PKG recipes
tools/scripts/   App build and test scripts
tests/           Cross-crate suites (integration, fuzz, soak, perf, compatibility)
docs/            HLD/LLD, ADRs, filesystem and security specs
config/          Default configuration and JSON schemas
```

## Quality gates

Every change should pass these locally, because no CI workflows are checked in yet:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
tools/scripts/test-macos-app.sh      # app unit checks + mount/unmount against a temporary volume
```

The vendored engine has its own suite: `cd vendor/rust-fs-ext4 && cargo test`.

`test-macos-app.sh` attaches a throwaway 64 MiB FAT image with `hdiutil` and exercises detect →
mount read-write → unmount → mount read-only, then detaches it. It never touches your other disks.

If a check fails, fix the cause. Do not add `continue-on-error`, weaken an assertion, swallow an
error or silence a lint to get a green run.

## Contributing

Contributions are welcome — bugs, drivers, docs, tests and reviews. You do not need to be a macOS
or filesystem expert to help; plenty of the open work is bounded and testable.

1. **Open an issue before larger work.** Small fixes (typos, a failing test, a clear bug) can go
   straight to a pull request. For a new driver, a trait change or anything that touches on-disk
   writes, describe the plan in an issue first so nobody duplicates effort.
2. **Fork and branch.** Use a short descriptive branch name, e.g. `exfat-probe`, `fat-rename`.
3. **Keep the change focused.** One logical change per pull request. Unrelated refactors make a
   filesystem change much harder to review.
4. **Add tests with the change.** New behaviour needs a test that fails without it. Driver work
   should be testable on `unimount-testkit`'s in-memory devices, with no root and no real disk.
5. **Run the gates above** and paste the result in the pull request.
6. **Describe what and why**, not just how. Mention any real hardware you tested on (Mac model,
   macOS version, drive and filesystem), and call out behaviour you did not verify.

**What a good pull request contains**

- A short problem statement and the approach you chose.
- Tests covering the new path, including the failure or corruption case where relevant.
- Documentation updates when behaviour, commands or the capability table change.
- No generated artifacts: no disk images, `dist/`, `target/`, `.DS_Store`, secrets or real device
  serial numbers.

Review is done by the maintainers. Expect questions about error handling, bounds checks and crash
safety for anything that writes to a volume; that scrutiny is the point of the project.
Maintainers may ask for a change to be split or deferred to keep the write paths trustworthy.

**Commit messages** use an imperative subject line, for example `fat: support creating
directories`, with a body explaining why the change is needed. Reference an issue when one exists.

**Real-device conventions.** Anything that writes to a real device must be opt-in (the existing
convention is `UNIMOUNT_ALLOW_REAL_DEVICE=1`), must print the resolved device identity before it
acts, and must never target the boot disk. Use a spare USB stick or an image.

## Where to start

Issues are the best entry point. If the tracker is quiet, these areas are open and self-contained:

| Area | Work | Crate / path |
| --- | --- | --- |
| exFAT driver | Boot-region checksums, up-case table, directory entry sets, read path first, then writes and format | `crates/unimount-fs-exfat` (empty) |
| Btrfs read-only | Superblock mirrors, chunk mapping, tree traversal, decompression, checksum verification | `crates/unimount-fs-btrfs` (empty) |
| Partition tables | MBR and GPT parsing so whole-disk images and devices resolve their partitions | `crates/unimount-partition` (empty) |
| FAT gaps | `create_dir`, `rename`, `set_len` in the FAT driver, with directory-growth tests | `crates/unimount-fs-fat` |
| NTFS and ext formatting | Preflight, layout, verification read-back; currently returns `Unsupported` | `crates/unimount-fs-ntfs`, `crates/unimount-fs-ext` |
| Trait-level format flow | Plan token, identity re-check, one destructive job per device | `crates/unimount-format` (empty) |
| FSKit extension | `FSUnaryFileSystem` + `FSVolumeOperations` so mounts appear in Finder natively | `apps/macos/UniMountFSKitExtension` |
| App polish | Capability badges, confirmations, accessibility identifiers, externalised strings | `apps/macos/UniMountApp` |
| Docs and tests | Sharpen the specs, add conformance and regression tests, reproducible fixtures | `docs/`, `tests/` |

Read [`docs/roadmap.md`](../docs/roadmap.md) for the phase gates and
[`crates/README.md`](../crates/README.md) for the intended contract of each crate before starting a
driver.

## Coding rules

These are enforced by the workspace and by review:

1. **No `unsafe` outside `unimount-block`.** The workspace sets `unsafe_code = "forbid"`; the block
   crate lowers that to `deny` for a single documented ioctl, and every block carries a
   `// SAFETY:` justification.
2. **No `unwrap()` or `expect()`** in non-test code — both are denied by clippy. Return
   `unimount_types::Error` with the right code instead.
3. **Validate all on-disk input.** Parsers are bounded and bounds-checked; a malformed volume must
   produce an error, not a panic. Never trust lengths, counts or cluster numbers from the disk.
4. **Data integrity beats features.** A write path is not ready until it survives fault injection
   and reads back correctly on the other OS. A failed check is fatal for the session, not a warning.
5. **Read-only is the safe default.** A driver that cannot do something must fail closed, never
   silently degrade a write into something else.
6. **Stay inside the crate's job.** No host types or paths in `unimount-types`; no business logic
   in the FFI layer; drivers do not depend on each other.
7. **Keep the MSRV.** Rust 1.83, edition 2021, `Cargo.lock` committed. New dependencies need a
   reason — prefer the standard library and small, audited crates.
8. **Tests are deterministic.** Injected clock, fixed seeds, no network, no reliance on ambient
   filesystem state.

Formatting is plain `cargo fmt` (rustfmt defaults). Keep lines near 100 characters in Rust and
Markdown, matching the rest of the repository.

## Reporting bugs and security issues

A useful bug report includes:

- macOS version and architecture (`sw_vers`, `uname -m`), and the UniMount version.
- The failure mode and the error code printed by the CLI, e.g. `error [mount.corrupt]: …`.
- The exact command, the filesystem involved, and whether the volume was created by Windows,
  Linux, macOS or UniMount itself.
- `diskutil list` output with disk serial numbers removed.
- Steps to reproduce without your data — ideally an image you can share, or the commands that
  recreate it.

**Please do not open a public issue for a security problem.** UniMount writes to raw block devices,
so a bug that bypasses the read-only guard, escapes path validation or corrupts a volume on purpose
is security-relevant. Report it privately through GitHub's Security tab (private vulnerability
reporting) if it is enabled for this repository, or contact the maintainer directly, and allow time
for a fix before disclosure.

Testing on a disk that holds the only copy of your data is the main way to lose data with this
project. Use a spare drive.

## Documentation

- [High-level design](../docs/hld.md) · [low-level design](../docs/lld.md)
- [Filesystem specs and capability matrix](../docs/filesystems.md)
- [Interface contracts](../docs/api-contracts.md) · [data flows](../docs/data-flows.md)
- [macOS platform notes](../docs/macos-platform.md) · [app layout](../apps/macos/README.md)
- [Security model](../docs/security.md) · [quality and test strategy](../docs/quality.md)
- [Build and release](../docs/operations.md) · [roadmap](../docs/roadmap.md) · [glossary](../docs/glossary.md)
- [Architecture decision records](../docs/adr/README.md)
- Crate contracts: [`crates/README.md`](../crates/README.md) · Test suites: [`tests/README.md`](../tests/README.md)

## License

MIT — see [LICENSE](../LICENSE). By contributing you agree that your contribution is licensed under
the same terms. There is no contributor licence agreement.
