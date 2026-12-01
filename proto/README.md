# Interface Definitions

Source of truth for cross-language contracts. Generated bindings are build output and are never
committed.

**Status: planned.** `proto/uniffi/` and `proto/xpc/` currently contain only `.gitkeep`. There is no
`.udl`, no XPC protocol header and no binding generator script yet; `crates/unimount-ffi` is a
placeholder. The Swift app talks to the backend by locating and running the `unimount` CLI, not
through these contracts.

```
proto/
├── uniffi/    UDL / proc-macro exports for the Swift binding     (empty)
├── xpc/       Objective-C protocol shared by app, extension, helper (empty)
└── ffi/       (generated) unimount_core.h from cbindgen — gitignored, not produced yet
```

## UniFFI (`proto/uniffi/`, planned)

`unimount.udl` mirrors the value types and exports the `CoreClient` interface; `uniffi.toml` sets
module name `UniMountCore` with no async runtime. Only `unimount-types` values cross the boundary —
no trait objects, no generics, no host types. Errors map to a flat enum whose `code()` matches
`docs/api-contracts.md`. A hand-written Swift wrapper hides generated types from the UI.

## XPC (`proto/xpc/`, planned)

`UniMountHelperProtocol.h` declares one method per command in `docs/api-contracts.md` §2 — no
catch-all `sendRaw:`. Methods take `NSData` in and a reply block out, so the schema stays in Rust and
is fuzzed in one place. All methods are asynchronous. Errors are encoded `Response` values, not
`NSError`, so codes stay stable. The listener validates the peer signature before dispatch.

## Rules

- A contract change updates `proto/`, the matching doc, and the contract tests in one PR.
- C symbols are prefixed `unimount_`; Swift types `UniMount`.
- The version constant lives in `unimount-types`; `proto/` never hard-codes a version.
- Binding generation will land as `tools/scripts/gen-bindings.sh` (does not exist yet) and write all
  generated output into the build directory.
