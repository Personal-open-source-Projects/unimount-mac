# Configuration

Defaults and schemas for user preferences and the helper's tiny config surface. Nothing here is a
secret.

**Status: planned.** `config/schemas/` currently holds only `.gitkeep`; there is no `defaults.toml`,
no schema and no config loader in the code yet. Defaults live in code (`Default` impls, e.g.
`MountOptions { read_only: true }`).

| Item (planned) | Purpose |
| --- | --- |
| `defaults.toml` | Defaults: mount mode, provider preference, log level, format defaults |
| `schemas/preferences.schema.json` | Validation for persisted preferences (`schema_version`) |
| `schemas/config.schema.json` | Validation for any file the helper reads |

Rules for when these land: prefer code defaults; config exists only for user-visible preferences.
The helper validates against the schema and rejects unknown keys. No executable settings — no
plugin paths, hooks, or command templates. Schema changes are additive within a major
`schema_version`; removals bump the major and need a migration test.
