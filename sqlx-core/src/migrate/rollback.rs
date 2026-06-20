use crate::acquire::Acquire;
use crate::migrate::{AppliedMigration, Migrate, MigrateError, Migrator};
use std::collections::HashSet;
use std::ops::Deref;

impl Migrator {
    /// Rollback the most recently applied migration.
    ///
    /// This is a convenience wrapper around [`Self::undo()`] that reverts only the single
    /// most-recently applied migration. The migration must have a corresponding `.down.sql`
    /// file containing the rollback SQL.
    ///
    /// After executing the down SQL, the corresponding record is removed from the
    /// `_sqlx_migrations` table.
    ///
    /// Returns `Ok(true)` if a migration was rolled back, `Ok(false)` if there were no
    /// applied migrations to roll back.
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// # use sqlx::migrate::MigrateError;
    /// # fn main() -> Result<(), MigrateError> {
    /// #     sqlx::__rt::test_block_on(async move {
    /// use sqlx::migrate::Migrator;
    /// use sqlx::sqlite::SqlitePoolOptions;
    ///
    /// let m = Migrator::new(std::path::Path::new("./migrations")).await?;
    /// let pool = SqlitePoolOptions::new().connect("sqlite::memory:").await?;
    ///
    /// // Apply all migrations first
    /// m.run(&pool).await?;
    ///
    /// // Rollback the most recently applied migration
    /// let rolled_back = m.rollback(&pool).await?;
    /// #         Ok(())
    /// #     })
    /// # }
    /// ```
    pub async fn rollback<'a, A>(&self, migrator: A) -> Result<bool, MigrateError>
    where
        A: Acquire<'a>,
        <A::Connection as Deref>::Target: Migrate,
    {
        let mut conn = migrator.acquire().await?;
        self.rollback_direct(&mut *conn).await
    }

    #[doc(hidden)]
    pub async fn rollback_direct<C>(&self, conn: &mut C) -> Result<bool, MigrateError>
    where
        C: Migrate,
    {
        if self.locking {
            conn.lock().await?;
        }

        let result = async {
            conn.ensure_migrations_table(&self.table_name).await?;

            let version = conn.dirty_version(&self.table_name).await?;
            if let Some(version) = version {
                return Err(MigrateError::Dirty(version));
            }

            let mut applied_migrations = conn.list_applied_migrations(&self.table_name).await?;
            validate_applied_migrations(&applied_migrations, self)?;

            let Some(last_applied) = applied_migrations.pop() else {
                return Ok(false);
            };

            let target = applied_migrations
                .last()
                .map(|m| m.version)
                .unwrap_or(i64::MIN);

            let applied_versions: HashSet<_> = applied_migrations
                .iter()
                .map(|m| m.version)
                .chain(std::iter::once(last_applied.version))
                .collect();

            for migration in self
                .iter()
                .rev()
                .filter(|m| m.migration_type.is_down_migration())
                .filter(|m| applied_versions.contains(&m.version))
                .filter(|m| m.version > target)
            {
                conn.revert(&self.table_name, migration).await?;
            }

            Ok(true)
        }
        .await;

        if self.locking {
            conn.unlock().await?;
        }

        result
    }
}

fn validate_applied_migrations(
    applied_migrations: &[AppliedMigration],
    migrator: &Migrator,
) -> Result<(), MigrateError> {
    if migrator.ignore_missing {
        return Ok(());
    }

    let migrations: HashSet<_> = migrator.iter().map(|m| m.version).collect();

    for applied_migration in applied_migrations {
        if !migrations.contains(&applied_migration.version) {
            return Err(MigrateError::VersionMissing(applied_migration.version));
        }
    }

    Ok(())
}
