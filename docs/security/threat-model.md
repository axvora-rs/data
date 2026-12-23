# Data threat model

**Component:** `data` (`axvora-db`, `axvora-query`)
**Parent model:** [../../../THREAT_MODEL.md](../../../THREAT_MODEL.md)

## Assets

- Tenant-owned rows across PostgreSQL/MySQL/MariaDB/SQLite.
- Query plans and their bound parameters.
- Portability archives (export/import) and residency assignments.
- Database URLs, credentials and TLS configuration.
- Applied-migration history.

## Trust boundaries

- Application code -> query builder -> database driver. Filters supplied by a
  caller are untrusted even when the caller is authenticated.
- Database configuration is a secret-bearing boundary.
- Archive import is untrusted input crossing tenants and regions.
- Migrations are privileged schema changes.

## Threats and controls

| STRIDE | Threat | Implemented control | Evidence |
|---|---|---|---|
| Tampering / Elevation | SQL injection through field or value | Unknown fields and injection attempts rejected; `starts_with` escapes LIKE metacharacters | `rejects_unknown_fields_and_injection_attempts`, `starts_with_escapes_like_metacharacters_too` |
| Elevation | Tenant predicate removed or overridden | Tenant compilation forces a bound tenant predicate; caller-supplied tenant filter rejected | `tenant_compilation_forces_a_bound_tenant_predicate`, `a_caller_supplied_tenant_filter_is_rejected` |
| Information disclosure | Cross-tenant export/import | Export rejects other-tenant records; archive cannot be imported as another tenant; unassigned tenant denied even in its own region; resource assignment never crosses tenants | `export_rejects_records_from_another_tenant`, `an_archive_cannot_be_imported_as_another_tenant`, `an_unassigned_tenant_is_denied_even_in_its_own_region`, `one_tenants_resource_assignment_never_authorizes_another` |
| Information disclosure | Credentials in diagnostics | `DatabaseConfig` Debug redacts credentials; query errors redact field names | `config_debug_redacts_credentials`, `query_errors_redact_field_names_from_diagnostics` |
| Denial of service | Unbounded query or archive | Limits enforced, record limit fails instead of truncating, byte limit during decode, zero limits invalid | `enforces_limits_and_duplicate_fields`, `record_limit_fails_instead_of_truncating`, `record_byte_limit_is_enforced_while_decoding`, `zero_limits_are_invalid` |
| Tampering | Altered or partial migration | Versioned migrator detects dirty and drifted history; apply/rollback in a transaction; cancellation discards the connection | `migrations.rs` (`DirtyMigration`, `MigrationHistoryDrift`), `cancellation_discards_migration_connection`, `postgres_migrations_apply_and_rollback` |

## Residual risks / gaps

- Migration files are not signed; integrity relies on repository integrity
  (root model T2).
- Live database conformance tests are `#[ignore]`d and need disposable
  containers; they are not covered by a plain `cargo test`.
- Encryption at rest is a deployment/provider concern, not enforced here.

**Reviewed:** 2026-12-22
