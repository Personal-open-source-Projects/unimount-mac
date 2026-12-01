# Packaging

Release recipes. v1 ships macOS only.

| Path | State |
| --- | --- |
| `macos/Info.plist` | Used by every app build |
| `macos/dmg/`, `macos/pkg/`, `macos/scripts/`, `macos/uninstall/` | empty placeholders |

Today a universal2 DMG is produced directly by `tools/scripts/build-macos-app.sh`: it builds the
app and the embedded `unimount` backend, ad-hoc signs the bundle, verifies it and writes
`dist/UniMount-0.3.0-<arch>.dmg`. That is the only packaging path implemented.

Rules:

- No credentials in the repository; notarisation will use a keychain profile on the release machine.
- Published packages must be reproducible from a commit, with version and build number embedded and
  an SBOM published next to the artifact.
- DMGs are build output: `dist/` and `*.dmg` are gitignored and releases are attached manually.
- The current script builds and packages in one run. The signed release flow described in
  `docs/operations.md` will instead consume a finished, signed `.app` and never rebuild.
