# SQLite disaster-recovery drill (V-SC-13)

Requirement: **V-SC-13 "Tested recovery"** (coordinator; secondary repo `data`).
Acceptance criteria: backup, restore and disaster recovery are tested, and the
evidence is recorded.

Executed against the `axvora-db` SQLite provider on macOS, 2026-12-22, using the
real `SqliteProvider` handle and the existing `backup_to` (`VACUUM INTO` +
`PRAGMA integrity_check`) / `restore_to` helpers. No production database was
touched.

## Drill under test

`crates/axvora-db/tests/sqlite_recovery.rs` (feature `sqlite`) covers:

1. `drill_restores_backup_after_corruption_with_tenant_data_and_schema_version`
   - opens an isolated SQLite file through `ProviderRegistry`/`SqliteProvider`,
   - creates a tenant-scoped `records` table plus a `schema_versions` table and
     sets `PRAGMA user_version = 3`,
   - writes rows for `tenant-a` (`alpha`, `beta`) and `tenant-b` (`gamma`) in a
     real provider transaction,
   - takes a backup, drops every application table, closes the handle and
     overwrites the live file with garbage,
   - restores the backup into a fresh path and verifies per-tenant rows,
     no tenant bleed (`COUNT(*) = 3`), and both schema-version markers
     (`user_version = 3` and `MAX(schema_versions.version) = 3`).
2. `drill_refuses_missing_and_corrupt_backups_without_leaving_output`
   - missing backup source fails and leaves no output file,
   - corrupt backup (`not a sqlite database`) fails the integrity check and
     leaves no output file,
   - a second backup to an existing destination is refused, not overwritten,
   - the live handle still has all tenant rows and the schema version after
     every failed attempt.
3. `drill_refuses_restore_into_live_handle_and_keeps_live_data`
   - restoring over a still-open live database fails closed,
   - live tenant data is unchanged,
   - the same backup is still restorable afterwards.

## Commands and results

```sh
cd data
cargo fmt --all -- --check
# exit 0, no diff

cargo clippy -p axvora-db --all-targets --features sqlite -- -D warnings
# Finished `dev` profile ... (no warnings)

cargo test -p axvora-db --features sqlite --test sqlite_recovery
# running 3 tests
# test drill_refuses_missing_and_corrupt_backups_without_leaving_output ... ok
# test drill_refuses_restore_into_live_handle_and_keeps_live_data ... ok
# test drill_restores_backup_after_corruption_with_tenant_data_and_schema_version ... ok
# test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

cargo test -p axvora-db --features sqlite
# lib unit tests: 5 passed
# tests/migrations.rs: 0 (gated on `migrations` feature)
# tests/relational.rs: 0 (needs external servers)
# tests/sqlite.rs: 6 passed
# tests/sqlite_recovery.rs: 3 passed
# all test result: ok
```

## Limits / remaining gaps

- Live PostgreSQL and MySQL/MariaDB restore drills are not executable here: no
  test server, Docker daemon, or Podman runtime is available. Their recovery
  code remains compile-checked only.
- SQLite sidecar files (`-wal`, `-shm`) and encrypted backups are not part of
  this drill; the backup is produced by `VACUUM INTO`, so it is a single
  consistent file.
- This is an automated drill, not a full operational runbook rehearsal
  (off-site copy, key management, RTO/RPO measurement).
