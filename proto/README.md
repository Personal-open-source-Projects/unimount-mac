# Interface Definitions

Source of truth for cross-language contracts. Generated bindings are build output and are never
committed.

```
proto/
├── uniffi/    UDL / proc-macro exports for the Swift binding
├── xpc/       Objective-C protocol shared by app, extension and helper
└── ffi/       (generated) unimount_core.h from cbindgen — gitignored
```

## UniFFI (`proto/uniffi/`)

`unimount.udl` mirrors the value types and exports the `CoreClient` interface; `uniffi.toml` sets
module name `UniMountCore` with no async runtime. Only `unimount-types` values cross the boundary —
no trait objects, no generics, no host types. Errors map to a flat enum whose `code()` matches
`docs/api-contracts.md`. A hand-written Swift wrapper hides generated types from the UI.

## XPC (`proto/xpc/`)

`UniMountHelperProtocol.h` declares one method per command in `docs/api-contracts.md` §2 — no
catch-all `sendRaw:`. Methods take `NSData` in and a reply block out, so the schema stays in Rust and
is fuzzed in one place. All methods are asynchronous. Errors are encoded `Response` values, not
`NSError`, so codes stay stable. The listener validates the peer signature before dispatch.

## Rules

- A contract change updates `proto/`, the matching doc, and the contract tests in one PR.
- C symbols are prefixed `unimount_`; Swift types `UniMount`.
- The version constant lives in `unimount-types`; `proto/` never hard-codes a version.
- `tools/scripts/gen-bindings.sh` produces all generated output into the build directory.
