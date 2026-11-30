# macOS Packaging

DMG creation begins as soon as there is a buildable app (Phase 1), not at Phase 3. Every DMG is
produced **from an existing Release build**: the packaging step never rebuilds binaries, so what
ships is exactly what was signed, arch-checked, and tested.

## DMG from a build

```bash
./tools/scripts/check-universal.sh build/Release/UniMount.app   # gate
./tools/scripts/make-dmg.sh build/Release/UniMount.app 0.2.0     # → artifacts/UniMount-0.2.0.dmg
```

Rules:

- Input is the signed `.app` bundle; `make-dmg.sh` fails if any Mach-O inside is missing an arch
  slice or an expected signature.
- Name: `UniMount-<version>.dmg`; `CFBundleShortVersionString` and `CFBundleVersion` come from the
  build, never from the script's arguments.
- Developer-ID-signed DMG, notarised and stapled before it is published; `.dmg` files are
  gitignored and attached to releases only.
- Unsigned/adhoc DMGs are allowed on CI for internal testing, clearly labelled `-dev` and never
  published.

## Phase 3 deliverables:

```
packaging/macos/
├── dmg/            background, volume icon, layout config, license text
├── pkg/            productbuild distribution.xml for managed installs
├── scripts/        preinstall/postinstall (register helper, check OS version)
└── uninstall/      removal of helper registration and extension
```

## Flow

1. Verify `lipo -archs` on app, extension, helper, menu bar.
2. Sign inner binaries, then the app, then the DMG/PKG (no rebuild at any point).
3. Notarise, staple, validate with `spctl`.
4. Install on the three-machine matrix (15.6 arm64, 15.6 Intel, 13 Intel) and exercise
   mount → write → eject → format.

## Installer behaviour

- Refuse on macOS < 12 with an explanatory message (Tier 3).
- On macOS 12–15.5, offer the FUSE-T fallback setup instead of the FSKit extension.
- Uninstall removes the launchd daemon and the system extension, and never deletes user data.
