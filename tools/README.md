# Developer Tooling

Scripts that make the repo workable. Nothing here ships.

```text
tools/
├── scripts/
│   ├── build-macos-app.sh    app bundle + DMG for arm64, x86_64 or universal
│   └── test-macos-app.sh     app unit checks + hdiutil mount/unmount end-to-end
├── fixtures/                 empty; disk-image generators are planned
└── ci/                       does not exist yet; CI helpers are planned
```

## Scripts

### `build-macos-app.sh [arm64|x86_64|universal]`

Compiles the Objective-C app with `clang` (deployment target macOS 12.0), builds the release
`unimount` backend for each installed Rust target, `lipo`s the slices into the bundle, ad-hoc signs
it, verifies it with `codesign --verify`, and creates a compressed DMG.

```bash
tools/scripts/build-macos-app.sh            # universal2 (default)
tools/scripts/build-macos-app.sh arm64
tools/scripts/build-macos-app.sh x86_64
```

Outputs:

- `dist/UniMount.app` — app bundle with `unimount` in `Contents/Resources`
- `dist/UniMount-0.2.0-<arch>.dmg` — DMG with an `/Applications` symlink

A missing Rust target is skipped with a warning, so a `universal` build can end up with a single
slice. `dist/` is scratch output and is gitignored.

### `test-macos-app.sh`

Compiles and runs the app's 32 assertion-based checks with `clang`, then attaches a throwaway
64 MiB FAT image and exercises detect → mount read-write → unmount → mount read-only. The image is
detached on exit. No root, no Xcode project, no Swift toolchain.

```bash
tools/scripts/test-macos-app.sh
```

## Conventions

All scripts are bash with `set -euo pipefail`, safe to re-run, and print what they will do. Exit
non-zero with a one-line cause on failure; no silent fallbacks. Anything that touches a real device
requires an explicit argument, prints the resolved identity first, and follows the
`UNIMOUNT_ALLOW_REAL_DEVICE=1` convention from `tests/README.md`.

## Planned (not present — do not reference as if they exist)

`bootstrap.sh` (verify toolchains, install pinned cargo tools), `fetch-fixtures.sh`,
`gen-bindings.sh` (cbindgen + uniffi-bindgen), `build-xcframework.sh`, `check-universal.sh`,
`make-dmg.sh` (package an existing signed `.app` without rebuilding), `test-fast.sh`,
`test-nightly.sh`, `render-diagrams.sh`, plus the `tools/fixtures/` image generators
(`make-ntfs.sh`, `make-ext.sh`, `make-fat.sh`, `make-exfat.sh`, `make-btrfs.sh`) and the
`tools/ci/` helpers (path filters, cache keys, docs links, arch gate, unsafe gate).

The real-work counterpart today is `build-macos-app.sh`, which builds and packages in one run.
Once Developer ID signing and notarisation exist, packaging will move to a no-rebuild `make-dmg.sh`
as described in `docs/operations.md`.
