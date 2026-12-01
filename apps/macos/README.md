# macOS Application Suite

**Primary deliverable.** The phase‑1 app is implemented in AppKit/Objective‑C and builds with the
Command Line Tools alone (the Swift toolchain on some CLT installs is broken, and this avoids an
Xcode dependency). It embeds the Rust backend and is packaged for arm64, x86_64 and universal2.

| Target | Type | Deployment | Status |
| --- | --- | --- | --- |
| `UniMountApp` | AppKit app | macOS 12.0 | **implemented** |
| `UniMountFSKitExtension` | `UnaryFileSystemExtension` | macOS 15.6 | planned |
| `UniMountHelper` | `SMAppService` daemon | macOS 12.0 | planned |
| `UniMountMenuBar` | login item | macOS 12.0 | planned |

The app **never** opens `/dev/*`; it asks DiskArbitration to mount/unmount/eject, so no privileged
helper is needed for those actions. Formatting still goes through the Rust CLI.

The extension, helper and menu-bar targets are currently empty directories: their `Sources/` and
`Resources/` trees below are the planned layout, not existing files.

## Implemented app layout

```text
apps/macos/
├── UniMountApp/
│   ├── Sources/
│   │   ├── UMVolume.{h,m}            # value object + external-volume filter (pure, tested)
│   │   ├── UMDiskStore.{h,m}         # DiskArbitration enumeration, mount/unmount/eject
│   │   ├── UMBackendLocator.{h,m}    # bundled/PATH backend discovery (injectable)
│   │   ├── UMAppDelegate.{h,m}       # window, table, actions
│   │   └── main.m                    # app entry + --list/--mount/--unmount/--eject
│   └── Tests/UMTests.m               # 32 assertion-based checks, no XCTest
├── UniMountFSKitExtension/
│   ├── Sources/                      # UniMountFileSystem, Volume, Operations/, Resource
│   └── Resources/                    # Info.plist, FSKit module attributes
├── UniMountHelper/
│   ├── Sources/                      # main, XPC/{Listener,PeerAuth,CommandRouter},
│   │                                 # Jobs/, State/, Audit/
│   └── Resources/                    # com.unimount.helper.plist
└── UniMountMenuBar/
    ├── Sources/
    └── Resources/
```

## UniMountApp

External-volume list with live refresh (2 s), mount state, filesystem and size. Selected volumes can
be mounted, unmounted or ejected through DiskArbitration; the footer shows the backend status and
volume count. Destructive formatting still belongs to the backend CLI/FSKit phase.

The window is native AppKit with a unified toolbar (refresh), a large in-content title, and a single
inset-style list: each row carries the drive symbol, name, a `filesystem · size · mount path` detail
line and a tinted status badge (`Read/write`, `Read-only`, `Not mounted`). An empty state replaces
the list when nothing is connected, colours follow the system light/dark appearance, and the footer
shows the booted version (`CFBundleShortVersionString`, falling back to `0.3.0`) plus build number.
Destructive formatting still belongs to the backend CLI/FSKit phase.

- Filtering is a pure function over the DiskArbitration description: internal disks, network
  volumes and whole disks are excluded; the BSD name always comes from `/dev`, never from user text.
- Backend discovery checks `Contents/Resources/unimount` first, then `PATH`; the result is visible
  in the window instead of failing silently.
- Headless parity: `--list` (JSON), `--mount`, `--unmount`, `--eject` expose the same store for
  tests and CI.
- Planned: confirmation flow and capability badges from `CapabilitySet`, VoiceOver identifiers,
  externalised strings.

## UniMountFSKitExtension

`FSUnaryFileSystem` + `FSVolumeOperations` translating VFS callbacks into core calls 1:1, with no
buffering layer in Swift.

- `probeResource` completes in < 300 ms or returns "not recognised"; it never writes.
- `unmount` drains and flushes before returning success; force unmount is explicit and logged.
- Load/unload is idempotent: a Settings toggle cycle never leaks a session.
- No `fork`/`exec`, no host paths derived from user names, no network.

## UniMountHelper

The smallest possible privileged surface: claim devices, run the core, publish/unpublish volumes,
execute formatting, emit audit events.

- Accepts only the commands in `api-contracts.md` §2; unknown commands are rejected before further
  decoding. Peer validated per connection and re-validated before destructive work.
- No shell-outs, no network, no environment-driven paths, no `fork`/`exec` after startup.
- `panic = "abort"`: a panic takes the helper down and the app reports `ipc.helper_unavailable`,
  never a half-finished operation as success. Refuses to run under Rosetta.
- Limits: one destructive job per device, bounded concurrent mounts, bounded worker threads.

## Build and test

```bash
tools/scripts/test-macos-app.sh           # unit + end-to-end (attaches a FAT image)
tools/scripts/build-macos-app.sh arm64    # or x86_64 / universal
```

Artifacts land in `dist/` (`UniMount.app`, `UniMount-0.3.0-<arch>.dmg`). Builds are ad-hoc signed;
release signing/notarisation is still the `docs/operations.md` path. The app is built with `clang`
and packages the Rust backend with `lipo`, so no Xcode project is needed yet.

## Tests (written first)

| Area | Test | Status |
| --- | --- | --- |
| Volume model | external filter, kind mapping, mount state, backend locator (fake PATH) | **32 checks pass** |
| E2E | attach FAT image → detect → mount → unmount → remount | **passes** |
| Packaging | `build-macos-app.sh` ad-hoc signs and verifies the bundle; DMGs are created for whichever Rust targets are installed | **passes** |
| Planned | helper denied → repair banner; FSKit missing → compatibility mode; accessibility identifiers | not implemented |
| Planned | callback translation with a fake client; FSKit mount on 15.6+; `device.detached` teardown | not implemented |
| Planned | helper peer matrix, IPC fuzz, cancel-before-write, kill mid-write recovery | not implemented |
