# Platform Inputs

macOS-specific packaging inputs that are not Swift source: entitlements, launchd property lists,
Info.plist fragments, notarisation material. Consumed by the Xcode targets and `packaging/macos`.

Nothing here is a build artifact, and no credentials live in the repository.

```
platform/macos/
├── entitlements/    .entitlements per target (app, extension, helper, menu bar)
├── launchd/         com.unimount.helper.plist (daemon registration)
├── plists/          Info.plist fragments, FSKit module attributes, privacy manifest
└── notarization/    notarytool profile notes, staple/validate steps
```

macOS is the only supported host; there are no other platform trees.
