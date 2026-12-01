# macOS Platform Files

Packaging inputs that are not source. Nothing here is a build artifact, and no secrets live in the
repository.

**None of these files exist yet.** The directories below contain only `.gitkeep`; the entitlement,
launchd, plist and notarisation contents are the planned design for the FSKit extension and
privileged helper. The one packaging input in use today is `packaging/macos/Info.plist`.

```
platform/macos/
├── entitlements/    .entitlements per target
├── launchd/         com.unimount.helper.plist
├── plists/          Info.plist fragments, FSKit module attributes, PrivacyInfo.xcprivacy
└── notarization/    notarytool profile notes, staple/validate steps
```

## Entitlements (planned)

| Target | Contents |
| --- | --- |
| `UniMountApp` | `com.apple.security.app-sandbox`, `com.apple.security.files.user-selected.read-write` |
| `UniMountFSKitExtension` | `com.apple.security.app-sandbox`, `com.apple.developer.fskit.fsmodule` |
| `UniMountHelper` | hardened runtime only (no sandbox — needs raw device access) |
| `UniMountMenuBar` | `com.apple.security.app-sandbox` |

No network entitlements, no temporary exceptions. Any change requires a security review
(`docs/security.md`).

## launchd (planned)

`com.unimount.helper.plist`: `Label=com.unimount.helper`,
`MachServices=com.unimount.helper.xpc`, `BundleProgram=Contents/Helpers/UniMountHelper`,
`RunAtLoad=false`, `ProcessType=Interactive`. No `ProgramArguments`, no shell wrapper, no
`KeepAlive` restart loop — a crashing helper should stay down so the UI can surface
`ipc.helper_unavailable`.

## Property lists (planned)

- FSKit fragment declares module identity and volume attributes so `mount -t unimount` works for
  scripting; these names are user-visible and stable once shipped.
- `PrivacyInfo.xcprivacy`: no tracking, no collected data, no required-reason APIs.
- App Info fragment carries no document types; the URL scheme (if added) is versioned.

## Notarisation (planned)

Sign inner binaries (helper → extension) with the same Developer ID, then the app, DMG, PKG.
Hardened runtime required throughout. Then submit with the keychain profile `unimount-notary`,
staple, and validate. Keep the notarisation log id with the release — it is the only evidence if
Gatekeeper rejects a user install. Order and commands: `docs/operations.md` §5.
