//! SQLx migration runner adapter used only by explicitly enabled providers.

use std::{collections::BTreeMap, path::Path};

use sqlx::migrate::{AppliedMigration, Migrate, MigrationType, Migrator};

use crate::DatabaseError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MigrationState {
    Pending,
    Applied,
    ChecksumMismatch,
    MissingLocalFile,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MigrationStatus {
    pub version: i64,
    pub description: String,
    pub state: MigrationState,
    pub reversible: bool,
}

#[cfg_attr(
    not(any(feature = "sqlite", feature = "postgres", feature = "mysql")),
    allow(dead_code)
)]
pub(crate) async fn run<C: Migrate>(
    connection: &mut C,
    source: impl AsRef<Path>,
    provider: &'static str,
) -> Result<(), DatabaseError> {
    let migrator = Migrator::new(source.as_ref())
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "load migrations",
        })?;
    validate_source(&migrator, provider)?;
    migrator
        .run_direct(None, connection, false)
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "run migrations",
        })
}

/// Rolls back applied migrations newer than `target` while holding the same
/// provider migration lock used by SQLx's forward runner. Every selected
/// migration is validated before any down script executes.
#[cfg_attr(
    not(any(feature = "sqlite", feature = "postgres", feature = "mysql")),
    allow(dead_code)
)]
pub(crate) async fn rollback<C: Migrate>(
    connection: &mut C,
    source: impl AsRef<Path>,
    target: i64,
    provider: &'static str,
) -> Result<(), DatabaseError> {
    let migrator = Migrator::new(source.as_ref())
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "load migrations",
        })?;
    validate_source(&migrator, provider)?;
    if migrator.locking {
        connection
            .lock()
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: provider,
                operation: "lock migrations",
            })?;
    }

    let result = rollback_locked(connection, &migrator, target, provider).await;
    let unlock_result = if migrator.locking {
        connection
            .unlock()
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: provider,
                operation: "unlock migrations",
            })
    } else {
        Ok(())
    };
    result?;
    unlock_result
}

async fn rollback_locked<C: Migrate>(
    connection: &mut C,
    migrator: &Migrator,
    target: i64,
    provider: &'static str,
) -> Result<(), DatabaseError> {
    connection
        .ensure_migrations_table(&migrator.table_name)
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "read migration history",
        })?;
    if let Some(version) = connection
        .dirty_version(&migrator.table_name)
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "read migration history",
        })?
    {
        return Err(DatabaseError::DirtyMigration { version });
    }

    let applied = connection
        .list_applied_migrations(&migrator.table_name)
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "read migration history",
        })?;
    let applied = applied
        .into_iter()
        .map(|migration| (migration.version, migration.checksum))
        .collect::<BTreeMap<_, _>>();
    let up_migrations = migrator
        .iter()
        .filter(|migration| migration.migration_type != MigrationType::ReversibleDown)
        .map(|migration| (migration.version, migration))
        .collect::<BTreeMap<_, _>>();
    let down_migrations = migrator
        .iter()
        .filter(|migration| migration.migration_type == MigrationType::ReversibleDown)
        .map(|migration| (migration.version, migration))
        .collect::<BTreeMap<_, _>>();

    for (version, checksum) in &applied {
        let Some(migration) = up_migrations.get(version) else {
            return Err(DatabaseError::MigrationHistoryDrift { version: *version });
        };
        if migration.checksum.as_ref() != checksum.as_ref() {
            return Err(DatabaseError::MigrationHistoryDrift { version: *version });
        }
    }
    if target < 0
        || (target != 0 && !applied.contains_key(&target))
        || (target == 0 && applied.keys().any(|version| *version <= 0))
    {
        return Err(DatabaseError::MigrationTargetNotApplied { version: target });
    }

    let mut rollback_versions = applied
        .keys()
        .copied()
        .filter(|version| *version > target)
        .collect::<Vec<_>>();
    rollback_versions.sort_unstable_by(|left, right| right.cmp(left));
    for version in &rollback_versions {
        let Some(up) = up_migrations.get(version) else {
            return Err(DatabaseError::MigrationHistoryDrift { version: *version });
        };
        if !up.migration_type.is_reversible()
            || down_migrations
                .get(version)
                .is_none_or(|down| down.description != up.description)
        {
            return Err(DatabaseError::MigrationNotReversible { version: *version });
        }
    }

    for version in rollback_versions {
        let migration = down_migrations
            .get(&version)
            .ok_or(DatabaseError::MigrationNotReversible { version })?;
        connection
            .revert(&migrator.table_name, migration)
            .await
            .map_err(|_| DatabaseError::Provider {
                driver: provider,
                operation: "rollback migrations",
            })?;
    }
    Ok(())
}

#[cfg_attr(
    not(any(feature = "sqlite", feature = "postgres", feature = "mysql")),
    allow(dead_code)
)]
pub(crate) async fn status(
    source: impl AsRef<Path>,
    applied: Vec<AppliedMigration>,
    provider: &'static str,
) -> Result<Vec<MigrationStatus>, DatabaseError> {
    let migrator = Migrator::new(source.as_ref())
        .await
        .map_err(|_| DatabaseError::Provider {
            driver: provider,
            operation: "load migrations",
        })?;
    validate_source(&migrator, provider)?;
    let mut applied = applied
        .into_iter()
        .map(|migration| (migration.version, migration))
        .collect::<BTreeMap<_, _>>();
    let down_migrations = migrator
        .iter()
        .filter(|migration| migration.migration_type == MigrationType::ReversibleDown)
        .map(|migration| (migration.version, migration.description.as_ref()))
        .collect::<BTreeMap<_, _>>();
    let mut statuses = Vec::new();
    for migration in migrator.iter() {
        if migration.migration_type == MigrationType::ReversibleDown {
            continue;
        }
        let state = match applied.remove(&migration.version) {
            Some(applied) if applied.checksum == migration.checksum => MigrationState::Applied,
            Some(_) => MigrationState::ChecksumMismatch,
            None => MigrationState::Pending,
        };
        statuses.push(MigrationStatus {
            version: migration.version,
            description: migration.description.to_string(),
            state,
            reversible: migration.migration_type.is_reversible()
                && down_migrations.get(&migration.version) == Some(&migration.description.as_ref()),
        });
    }
    statuses.extend(applied.into_keys().map(|version| MigrationStatus {
        version,
        description: String::new(),
        state: MigrationState::MissingLocalFile,
        reversible: false,
    }));
    statuses.sort_by_key(|migration| migration.version);
    Ok(statuses)
}

fn validate_source(migrator: &Migrator, provider: &'static str) -> Result<(), DatabaseError> {
    let mut up_versions = BTreeMap::new();
    let mut down_versions = BTreeMap::new();
    for migration in migrator.iter() {
        let versions = if migration.migration_type == MigrationType::ReversibleDown {
            &mut down_versions
        } else {
            &mut up_versions
        };
        if versions.insert(migration.version, ()).is_some() {
            return Err(DatabaseError::MigrationSourceInvalid {
                driver: provider,
                version: migration.version,
            });
        }
    }
    if let Some(version) = down_versions
        .keys()
        .find(|version| !up_versions.contains_key(version))
    {
        return Err(DatabaseError::MigrationSourceInvalid {
            driver: provider,
            version: *version,
        });
    }
    Ok(())
}
