# Packaging

Release recipes. v1 ships macOS only.

| Folder | Output |
| --- | --- |
| `macos/` | Universal2 DMG and PKG, signing/notarisation steps, `dmgbuild`/`productbuild` config |

Rules:

- Packaging never re-builds binaries; it consumes the signed Xcode output and verifies the
  universal2 arch gate first.
- No credentials in the repo; notarytool uses a keychain profile on the release machine.
- Every package is reproducible from a commit: version, build number, and SBOM id are embedded.
