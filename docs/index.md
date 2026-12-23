# AXVORA Data documentation

Documentation discovery entry point for the `data` repository
(`axvora-db`, `axvora-query`). `README.md` is the repository entry point; this
file is the L1 index into `docs/`.

## Profile and why

**Profile: Advanced** (recorded here per DA-P1).

The profile follows demonstrated capabilities, not repository size: persistent
state (providers, pools, transactions, migrations, backup/restore), a security
boundary (tenant scoping, SQL injection resistance, credential redaction), a
configuration contract, multiple external database integrations, and published
compatibility guarantees. Capability triggers: persistent state, concurrency,
security boundary, configuration, external integrations, compatibility.

No deviation from the documentation architecture standard is recorded (DA-G4).

## Authority

- Repository-local documentation is authoritative only within its scope
  (DA-O1). It does not redefine framework or coordinator policy.
- Runtime behavior is owned by source code, tests, and manifests (L4). This
  index routes; it does not restate implementation.
- Framework-level architecture and decisions are owned by the `axvora`
  repository; the coordinator documentation layer owns ecosystem-wide policy.
  The coordinator layer is not published, so it is referenced by name rather
  than by URL (DA-N9).
- Dated records are evidence, not evergreen guarantees (DA-K5). In particular
  `database/live-provider-tests-2026-12-22.md` records one run on one host; it
  is not a support promise.

## Routes

Grouped by reader need. Start with the [database documentation index](database/index.md).

**Understand the design**

- [Database architecture](database/architecture.md) - boundaries, lifecycle,
  and constraints.
- [Multiple databases](database/multi-database.md) - catalog, per-service
  handles, connection budgets.
- [Transactions](database/transactions.md) - provider-neutral lifecycle,
  isolation, savepoints.

**Configure and operate**

- [Configuration](database/configuration.md) - TOML model, TLS modes, URL
  redaction, connection budget.
- [Troubleshooting](database/troubleshooting.md) - common failure modes.
- [Provider evaluations](database/providers.md) - research snapshot of driver
  and ORM candidates (dated 2026-12-05).

**Extend**

- [Custom providers](database/custom-provider.md) - implement and register a
  `DatabaseProvider`.

**Change schema and recover**

- [Migrations](database/migrations.md) - SQLx runner adapter, status, apply,
  rollback limits.
- [SQLite disaster-recovery drill](database/disaster-recovery-drill.md) -
  backup/restore evidence for V-SC-13.

**Evidence and compatibility**

- [Compatibility matrix](database/compatibility-matrix.md) - what was actually
  checked per provider.
- [Live provider test evidence (2026-12-22)](database/live-provider-tests-2026-12-22.md) -
  dated evidence of one disposable-container run; not a guarantee.

**Security**

- [Security documentation](security/index.md) and
  [Data threat model](security/threat-model.md).

**Status**

- [Implementation status](implementation-status.md) - capability,
  implementation, and verification status with sources.

## Related repositories

All links are to the `master` branch (unreleased) unless noted.

- [axvora](https://github.com/axvora-rs/axvora) - framework facade, CLI, and
  [framework documentation index](https://github.com/axvora-rs/axvora/blob/master/docs/index.md)
  (unreleased). Owns framework-level architecture and the database ADR.
- [identity](https://github.com/axvora-rs/identity) - owns `axvora-tenancy`,
  consumed by `axvora-query` as a published semver dependency.
- [integration](https://github.com/axvora-rs/integration) - examples and
  deployment/benchmark evidence for the ecosystem.

## Implementation and verification sources

Implementation:

- `crates/axvora-db/src/` - contracts, registry, configuration, transactions,
  migration adapter, SQLite/PostgreSQL/MySQL providers.
- `crates/axvora-query/src/` - typed query compilation, tenant scoping,
  portability archives, residency policy and audit.

Verification:

- `crates/axvora-db/tests/` - `sqlite.rs`, `sqlite_recovery.rs`,
  `migrations.rs`, `portability.rs`, `relational.rs` (ignored live tests).
- `crates/axvora-query/tests/` - `debug_privacy.rs`, `residency.rs`, plus
  in-module tests under `src/`.
- Commands in [`README.md`](../README.md#verification); no Cargo command was run
  to produce this documentation set.

## Release

- [Version policy](version-policy.md) - declared release line and pinning guidance; ecosystem version sources are under reconciliation.
