# Database documentation

## Purpose and scope

This section covers the database contract surface of `axvora-db`: provider
registry, configuration, pools, transactions, migrations, backup/restore, and
the evaluated query and driver ecosystem. It also collects compatibility and
dated evidence for the SQLite, PostgreSQL, MySQL, and MariaDB paths.

## Authority

- These documents describe this repository's implementation within its scope.
  Behavior is owned by `crates/axvora-db/src/` and its tests (L4).
- Framework-level database architecture and decisions are owned by the
  `axvora` repository. The database provider ADR lives there, unreleased:
  [ADR 0002 (unreleased)](https://github.com/axvora-rs/axvora/blob/master/docs/adr/0002-database-provider-foundation.md).
- Dated records (`live-provider-tests-2026-12-22.md`, `providers.md`) are
  evidence or research snapshots, not guarantees (DA-K5).

## Documents by reader need

**Understand the design**

- [architecture.md](architecture.md) - boundary diagram, host lifecycle,
  architectural constraints, not-yet-implemented list.
- [multi-database.md](multi-database.md) - named declarations, per-service
  handles, connection budget, shutdown order.
- [transactions.md](transactions.md) - begin/commit/rollback lifecycle,
  isolation requests, savepoints, native connection escape hatch.

**Configure and operate**

- [configuration.md](configuration.md) - `[databases.*]` TOML, `${ENV_VAR}`
  interpolation, TLS modes, redaction, connection budget.
- [troubleshooting.md](troubleshooting.md) - provider mismatch, budget, and
  connection failures.
- [providers.md](providers.md) - research snapshot (2026-12-05) of driver, ORM,
  and migration candidates with adopt/adapt/evaluate classifications.

**Extend**

- [custom-provider.md](custom-provider.md) - implement `DatabaseProvider`,
  register it, and match declared capabilities.

**Change schema and recover**

- [migrations.md](migrations.md) - SQLx migration adapter, status/apply/
  rollback, checksum and locking behavior, known limits.
- [disaster-recovery-drill.md](disaster-recovery-drill.md) - SQLite backup,
  restore, and corruption drill evidence for V-SC-13.

**Evidence and compatibility**

- [compatibility-matrix.md](compatibility-matrix.md) - per-provider status with
  server/version, transactions, migrations, TLS, and known limits.
- [live-provider-tests-2026-12-22.md](live-provider-tests-2026-12-22.md) -
  dated evidence: 12 ignored live tests passed against disposable containers.
  It records one environment and is not a support promise.

## Recommended entry points

1. [architecture.md](architecture.md) for the shape of the system.
2. [compatibility-matrix.md](compatibility-matrix.md) before relying on a
   provider.
3. [configuration.md](configuration.md) and
   [troubleshooting.md](troubleshooting.md) when wiring an application.

## Related domains

- [Security documentation](../security/index.md) -
  [threat model](../security/threat-model.md) covers injection, tenant
  isolation, credential disclosure, and bounded queries.
- [Implementation status](../implementation-status.md) - capability-level
  implementation and verification state.

## Implementation sources

- `crates/axvora-db/src/provider.rs`, `config.rs`, `transaction.rs`,
  `migrations.rs`, `sqlite.rs`, `postgres.rs`, `mysql.rs`.
- `crates/axvora-query/src/` for tenant-scoped compilation and portability used
  by the database tests.

## Verification sources

- `crates/axvora-db/tests/sqlite.rs`, `sqlite_recovery.rs`, `migrations.rs`,
  `portability.rs`.
- `crates/axvora-db/tests/relational.rs` - `#[ignore]`d live tests requiring
  `AXVORA_TEST_POSTGRES_URL`, `AXVORA_TEST_MYSQL_URL`, or
  `AXVORA_TEST_MARIADB_URL`.

## Known limitations

- No database is production-ready; see the compatibility matrix.
- Live server behavior, TLS handshakes, cancellation, migration locking across
  processes, and performance are not verified here.
- Portable SQL execution, typed row decoding, and non-relational
  family-specific operations remain unimplemented.
