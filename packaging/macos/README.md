# macOS Packaging

`Info.plist` is the one packaging input used today; the app build copies it into the bundle. The
DMG path that works now is `tools/scripts/build-macos-app.sh`:

```bash
tools/scripts/build-macos-app.sh            # universal2 (default)
tools/scripts/build-macos-app.sh arm64
tools/scripts/build-macos-app.sh x86_64
```

It compiles the app with `clang`, builds the release `unimount` backend for each installed Rust
target, `lipo`s the slices, ad-hoc signs the bundle, verifies it with `codesign --verify`, then
creates `dist/UniMount-0.3.0-<arch>.dmg` with an `/Applications` symlink.

DMGs from this script are **ad-hoc signed and not notarised**. On first launch, right-click the app
and choose **Open**, or clear the quarantine flag:

```bash
xattr -dr com.apple.quarantine /Applications/UniMount.app
```

## Not implemented yet

- Developer ID signing, notarisation, stapling and `spctl` validation.
- A no-rebuild packaging step that consumes a finished `.app` (`make-dmg.sh` does not exist).
- PKG installers, uninstall scripts and launchd/extension registration.
- SBOM generation and published checksums.
- Version read from `CFBundleShortVersionString`; the current script hard-codes `0.3.0`.

These are planned, along with `macos/dmg/` (layout, background, licence text), `macos/pkg/`
(`distribution.xml`), `macos/scripts/` (pre/postinstall) and `macos/uninstall/`. The intended
release flow and the three-machine install matrix are in `docs/operations.md`.

## Installer behaviour (planned)

- Refuse on macOS < 12 with an explanatory message.
- On macOS 12–15.5, offer the FUSE-T fallback setup instead of the FSKit extension.
- Uninstall removes the launchd daemon and the system extension, and never deletes user data.
