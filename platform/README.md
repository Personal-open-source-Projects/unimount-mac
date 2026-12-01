# Platform Inputs

macOS-specific packaging inputs that are not source: entitlements, launchd property lists,
Info.plist fragments, notarisation material. Consumed by the app build and `packaging/macos`.

Nothing here is a build artifact, and no credentials live in the repository.

```
platform/macos/
├── entitlements/    .entitlements per target (app, extension, helper, menu bar)
├── launchd/         com.unimount.helper.plist (daemon registration)
├── plists/          Info.plist fragments, FSKit module attributes, privacy manifest
└── notarization/    notarytool profile notes, staple/validate steps
```

**Every directory above is currently empty** (it holds a `.gitkeep`). The single shipping input is
`packaging/macos/Info.plist`, used by `tools/scripts/build-macos-app.sh`. The files described below
are planned for the FSKit/helper phase; see `docs/macos-platform.md`.

macOS is the only supported host; there are no other platform trees.
