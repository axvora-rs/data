# Implementation status

| Field | Value |
|---|---|
| Scope | `data` repository: `axvora-db` and `axvora-query` |
| Snapshot date | 2026-12-23 |
| Authority | Source code, tests, and manifests are authoritative. This table describes actual state, not roadmap (DA-I4). Dated evidence stays evidence (DA-K5). |

Status vocabulary follows DA-K2. Implementation: `planned`, `partial`,
`implemented`, `deprecated`, `removed`. Verification: `unverified`,
`partially verified`, `verified`.

No Cargo command was executed to produce this snapshot, so **no row is
`verified`**. `partially verified` means tests exist and are named below, or a
dated evidence record exists; it does not mean they were re-run here.

| Capability | Implementation | Verification | Evidence | Source |
|---|---|---|---|---|
| Provider registry with duplicate-ID, identity, and capability validation | implemented | partially verified | Unit tests `registry_connects_and_reports_unknown_provider`, `provider_capability_mismatch_is_rejected_and_closed`, `mismatched_provider_engine_identity_is_rejected_and_closed` (not re-run) | `crates/axvora-db/src/provider.rs`, `src/lib_tests.rs` |
| Configuration model: TOML parsing, TLS modes, URL redaction, connection budget | implemented | partially verified | Unit tests `config_debug_redacts_credentials`, `config_deserializes_tls_policy_from_toml`, `catalog_rejects_duplicates_and_validates_budget`, `provider_is_derived_from_url_scheme_aliases`, `explicit_driver_overrides_url_scheme`, `identifiers_enforce_grammar_and_length_bound` | `crates/axvora-db/src/config.rs` |
| Provider-neutral transaction lifecycle (begin/commit/rollback) with handle-bound identity | implemented | partially verified | `crates/axvora-db/tests/sqlite.rs`: `sqlite_provider_executes_and_rolls_back_on_one_connection`, `provider_neutral_transaction_rolls_back_on_its_bound_connection`; unit test `handle_tags_transactions_with_stable_pool_identity` | `crates/axvora-db/src/transaction.rs`, `src/provider.rs` |
| Isolation-level requests and savepoints | implemented | partially verified | `savepoints_keep_outer_work_and_discard_inner_work`, `sqlite_honors_serializable_isolation_and_rejects_dirty_reads` (SQLite only). PostgreSQL/MySQL isolation setup is compile-checked only | `crates/axvora-db/src/transaction.rs`, `src/sqlite.rs`, `src/postgres.rs`, `src/mysql.rs` |
| SQLite provider (pool, health check, schema inspection) | implemented | partially verified | `crates/axvora-db/tests/sqlite.rs` (6 tests incl. `schema_inspection_and_diff_report_real_sqlite_structure`), `tests/sqlite_recovery.rs` (3 tests) | `crates/axvora-db/src/sqlite.rs` |
| PostgreSQL provider | implemented | partially verified | Feature `postgres` compiles; `tests/relational.rs` live tests recorded 4/4 in dated evidence (2026-12-22), not re-run | `crates/axvora-db/src/postgres.rs` |
| MySQL / MariaDB provider (MariaDB over the MySQL protocol) | implemented | partially verified | Feature `mysql` compiles; `tests/relational.rs` recorded 4 MySQL + 4 MariaDB passes in dated evidence (2026-12-22), not re-run | `crates/axvora-db/src/mysql.rs` |
| Migration adapter: status, apply, rollback (feature `migrations`) | implemented | partially verified | `tests/migrations.rs`: `sqlite_migrations_apply_and_are_idempotent`, `reversible_migrations_can_be_rolled_back_to_an_applied_version`, `rollback_validates_every_down_migration_before_executing_any`, `rollback_requires_a_matching_down_migration_description`, `migration_status_rejects_duplicate_or_orphaned_versions`; `cancellation_discards_migration_connection` | `crates/axvora-db/src/migrations.rs`, provider modules |
| SQLite backup and restore | implemented | partially verified | `tests/sqlite_recovery.rs`: `drill_restores_backup_after_corruption_with_tenant_data_and_schema_version`, `drill_refuses_missing_and_corrupt_backups_without_leaving_output`, `drill_refuses_restore_into_live_handle_and_keeps_live_data` (dated drill, 2026-12-22) | `crates/axvora-db/src/sqlite.rs` (`backup_to`, `restore_to`) |
| Typed query compilation: field allow-list, bound parameters, coercion, bounded limits | implemented | partially verified | `crates/axvora-query/src/tests.rs`: `compiles_filters_with_bound_parameters`, `rejects_unknown_fields_and_injection_attempts`, `in_operator_expands_placeholders`, `in_operator_rejects_unbounded_value_lists`, `query_caps_total_bound_values_across_filters`, `text_operators_treat_like_metacharacters_as_literals`, `starts_with_escapes_like_metacharacters_too`, `type_mismatches_are_rejected`, `enforces_limits_and_duplicate_fields` | `crates/axvora-query/src/compile.rs`, `src/model.rs` |
| Tenant-scoped query compilation | implemented | partially verified | `tenant_compilation_forces_a_bound_tenant_predicate`, `a_caller_supplied_tenant_filter_is_rejected` | `crates/axvora-query/src/tenant.rs` |
| Portability archive export/import with limits and tenant checks | implemented | partially verified | `crates/axvora-query/src/portability/archive_tests.rs` (e.g. `export_is_complete_and_round_trips`, `an_archive_cannot_be_imported_as_another_tenant`, `record_limit_fails_instead_of_truncating`, `record_byte_limit_is_enforced_while_decoding`), `crates/axvora-db/tests/portability.rs` | `crates/axvora-query/src/portability/` |
| Residency policy decisions and audit events | implemented | partially verified | `crates/axvora-query/src/residency/policy_tests.rs`, `audit_tests.rs`, `crates/axvora-query/tests/residency.rs` | `crates/axvora-query/src/residency/` |

## Notes on limits

- Live PostgreSQL/MySQL/MariaDB evidence is a single dated run against
  disposable containers with TLS disabled; see
  [database/live-provider-tests-2026-12-22.md](database/live-provider-tests-2026-12-22.md).
- No database is production-ready; see
  [database/compatibility-matrix.md](database/compatibility-matrix.md).
- Portable SQL execution, typed row decoding, non-relational family operations,
  read replicas, and tenant databases are not implemented; see
  [database/architecture.md](database/architecture.md) and
  [database/multi-database.md](database/multi-database.md).
