# Build and Release

**Owner:** Build & release · **Last reviewed:** 2026-11-10 · Commands become real in Phase 1.

## 1. Toolchains

| Tool | Version | Notes |
| --- | --- | --- |
| Rust | 1.83+ stable, pinned in `rust-toolchain.toml` | targets `aarch64-apple-darwin` and `x86_64-apple-darwin` |
| Xcode | 16.3+ | macOS 15.4+ SDK for FSKit; app deployment target 12.0 |
| Swift | 5.10+/6 | SwiftPM wrapper + Xcode project for extension/helper |
| cargo tools | `cargo-deny`, `cargo-llvm-cov`, `cargo-fuzz`, `cbindgen`, `uniffi-bindgen` | pinned by `tools/scripts/install-tools.sh` |
| FUSE-T | current stable | Tier 2 provider only |

## 2. Bootstrap and fast loop

```bash
./tools/scripts/bootstrap.sh        # verify toolchains, install pinned tools
./tools/scripts/fetch-fixtures.sh   # restore golden images

cargo test -p unimount-core -p unimount-fs -p unimount-block
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
```

Run the single test first, then the crate suite, then the workspace. Nothing here needs root or a
real disk.

## 3. Build (universal2 only)

```bash
cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin
./tools/scripts/build-xcframework.sh          # lipo both slices into one xcframework

xcodebuild -project apps/macos/UniMount.xcodeproj -scheme UniMount \
  -configuration Release ARCHS="arm64 x86_64" ONLY_ACTIVE_ARCH=NO build

./tools/scripts/check-universal.sh build/Release/UniMount.app   # hard gate
```

A release build is never `ONLY_ACTIVE_ARCH=YES`. Release profile uses `panic = "abort"`; unwinding
must not cross the FFI boundary.

## 4. Package a build into a DMG

DMG creation starts as soon as there is a buildable app (Phase 1), not at Phase 3. The packaging
step consumes the signed Release `.app` and **never rebuilds**:

```bash
./tools/scripts/check-universal.sh build/Release/UniMount.app
./tools/scripts/make-dmg.sh build/Release/UniMount.app 0.2.0   # → artifacts/UniMount-0.2.0.dmg
```

Rules: name `UniMount-<version>.dmg`; version comes from `CFBundleShortVersionString`
(`CFBundleVersion` for build), not from script arguments; fail if any Mach-O inside lacks an arch
slice or an expected signature. Published DMGs are Developer-ID-signed, notarised, stapled, and
have a published SHA-256. Internal CI DMGs are labelled `-dev` and never published. `*.dmg` is
gitignored.

## 5. Release checklist

1. `main` green: PR gates, nightly suites, 24 h fuzz, fault-injection matrix.
2. Update `README.md` status/capability table, `roadmap.md`, and `CHANGELOG.md`.
3. Bump versions everywhere; `tools/scripts/check-versions.sh` must agree.
4. Build, then verify: `lipo -archs` prints `x86_64 arm64` for app, extension, helper, menu bar;
   `codesign --verify --deep --strict`; `spctl -a -vvv`; `notarytool submit --wait`;
   `stapler validate`.
5. SBOM (CycloneDX) + checksums published next to the artifacts.
6. Install on clean machines: macOS 15.6 arm64, macOS 15.6 Intel, macOS 13 Intel (Tier 2).
   Verify mount → write → eject → format on a real USB device on each.
7. Publish notes: user-facing changes, known issues, security notes, notarisation log id.

## 6. Rollback

Keep the previous two releases downloadable; releases are immutable. A driver regression is
disabled with a compile-time feature flag in a patch release, not by reverting core. Helper and
extension update atomically with the app, and a version mismatch refuses to run — so no user can
end up with a half-updated privilege path. Revoke a bad signature/notarisation immediately and
publish an advisory naming the error code users will see.

Post-release: watch `core.invariant` reports and error-rate changes for 72 h; archive build logs
and SBOMs for the support window.

## 7. Common failures

| Symptom | Cause | Fix |
| --- | --- | --- |
| FSKit headers missing | Xcode < 16.3 / SDK < 15.4 | Update Xcode; check `xcodebuild -showsdks` |
| Extension not loading | not enabled or signing mismatch | Settings → Login Items & Extensions; verify Developer ID |
| Helper starts under Rosetta | app launched translated | relaunch natively (helper refuses translated mode) |
| Linker error on x86_64 slice | arm64-only symbol or intrinsic | add an x86_64 path or runtime detection |
| arm64 passes, Intel fails | tested only through Rosetta | run the suite on the native Intel runner |
