use crate::acquire::Acquire;
use crate::migrate::{AppliedMigration, Migrate, MigrateError, Migration, Migrator};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;

/// Specifies the target for a rollback operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollbackTarget {
    /// Rollback only the single most-recently applied migration.
    Last,
    /// Rollback the last `N` applied migrations.
    Count(u32),
    /// Rollback all migrations with version strictly greater than the given target.
    /// All versions `<= target` remain applied.
    Version(i64),
    /// Rollback all applied migrations.
    All,
}

/// A single step in a planned rollback operation.
#[derive(Debug, Clone)]
pub struct RollbackStep<'a> {
    /// The version of the migration to be rolled back.
    pub version: i64,
    /// The human-readable description of the migration.
    pub description: Cow<'a, str>,
    /// Reference to the `ReversibleDown` migration containing the down SQL.
    pub migration: &'a Migration,
}

impl<'a> RollbackStep<'a> {
    /// The SQL that would be executed as part of this rollback step.
    pub fn down_sql(&self) -> &str {
        self.migration.sql.as_str()
    }
}

impl Migrator {
    /// Rollback the most recently applied migration.
    ///
    /// The migration must have a corresponding `.down.sql` file containing the rollback SQL.
    ///
    /// Returns `Ok(true)` if a migration was rolled back, `Ok(false)` if there were no
    /// applied migrations to roll back.
    ///
    /// See [`Self::rollback_n`], [`Self::rollback_to`] for rolling back multiple migrations.
    /// See [`Self::plan_rollback`] for a dry-run preview.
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
        let n = self.rollback_to_inner(migrator, RollbackTarget::Last).await?;
        Ok(n > 0)
    }

    /// Rollback the last `n` applied migrations.
    ///
    /// Only migrations with corresponding `.down.sql` files will be rolled back.
    ///
    /// Returns the number of migrations actually rolled back, which may be less
    /// than `n` if fewer migrations have been applied.
    ///
    /// See [`Self::plan_rollback_n`] for a dry-run preview.
    pub async fn rollback_n<'a, A>(&self, migrator: A, n: u32) -> Result<u32, MigrateError>
    where
        A: Acquire<'a>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.rollback_to_inner(migrator, RollbackTarget::Count(n)).await
    }

    /// Rollback all applied migrations whose version is strictly greater than `target`.
    ///
    /// After rollback, all migrations with version `<= target` remain applied.
    /// Use `target = i64::MIN` (or `-1` for typical positive-version schemes) to rollback
    /// everything.
    ///
    /// Returns the number of migrations actually rolled back.
    ///
    /// See [`Self::plan_rollback_to`] for a dry-run preview.
    pub async fn rollback_to<'a, A>(&self, migrator: A, target: i64) -> Result<u32, MigrateError>
    where
        A: Acquire<'a>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.rollback_to_inner(migrator, RollbackTarget::Version(target)).await
    }

    /// Rollback using an explicit [`RollbackTarget`] specification.
    ///
    /// This is the generic entry point for [`Self::rollback`], [`Self::rollback_n`] and
    /// [`Self::rollback_to`]. Useful when the rollback target is determined dynamically
    /// (e.g. from CLI arguments).
    ///
    /// Returns the number of migrations actually rolled back.
    ///
    /// See [`Self::plan_rollback_with`] for a dry-run preview.
    pub async fn rollback_with<'a, A>(
        &self,
        migrator: A,
        target: RollbackTarget,
    ) -> Result<u32, MigrateError>
    where
        A: Acquire<'a>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.rollback_to_inner(migrator, target).await
    }

    /// Dry-run: preview which down migrations would be executed by [`Self::rollback`].
    ///
    /// Returns the list of steps in the order they would be executed (reverse version order).
    /// No changes are made to the database.
    pub async fn plan_rollback<'c, 'm, A>(
        &'m self,
        migrator: A,
    ) -> Result<Vec<RollbackStep<'m>>, MigrateError>
    where
        A: Acquire<'c>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.plan_rollback_inner(migrator, RollbackTarget::Last).await
    }

    /// Dry-run: preview which down migrations would be executed by [`Self::rollback_n`].
    pub async fn plan_rollback_n<'c, 'm, A>(
        &'m self,
        migrator: A,
        n: u32,
    ) -> Result<Vec<RollbackStep<'m>>, MigrateError>
    where
        A: Acquire<'c>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.plan_rollback_inner(migrator, RollbackTarget::Count(n)).await
    }

    /// Dry-run: preview which down migrations would be executed by [`Self::rollback_to`].
    pub async fn plan_rollback_to<'c, 'm, A>(
        &'m self,
        migrator: A,
        target: i64,
    ) -> Result<Vec<RollbackStep<'m>>, MigrateError>
    where
        A: Acquire<'c>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.plan_rollback_inner(migrator, RollbackTarget::Version(target)).await
    }

    /// Dry-run: preview which down migrations would be executed by [`Self::rollback_with`].
    ///
    /// Generic counterpart accepting a [`RollbackTarget`] directly.
    pub async fn plan_rollback_with<'c, 'm, A>(
        &'m self,
        migrator: A,
        target: RollbackTarget,
    ) -> Result<Vec<RollbackStep<'m>>, MigrateError>
    where
        A: Acquire<'c>,
        <A::Connection as Deref>::Target: Migrate,
    {
        self.plan_rollback_inner(migrator, target).await
    }

    async fn rollback_to_inner<'a, A>(
        &self,
        migrator: A,
        target: RollbackTarget,
    ) -> Result<u32, MigrateError>
    where
        A: Acquire<'a>,
        <A::Connection as Deref>::Target: Migrate,
    {
        let mut conn = migrator.acquire().await?;
        self.rollback_direct_inner(&mut *conn, target, false).await
    }

    async fn plan_rollback_inner<'c, 'm, A>(
        &'m self,
        migrator: A,
        target: RollbackTarget,
    ) -> Result<Vec<RollbackStep<'m>>, MigrateError>
    where
        A: Acquire<'c>,
        <A::Connection as Deref>::Target: Migrate,
    {
        let mut conn = migrator.acquire().await?;

        if self.locking {
            conn.lock().await?;
        }

        conn.ensure_migrations_table(&self.table_name).await?;

        let dirty = conn.dirty_version(&self.table_name).await?;
        if let Some(version) = dirty {
            if self.locking {
                conn.unlock().await?;
            }
            return Err(MigrateError::Dirty(version));
        }

        let applied = conn.list_applied_migrations(&self.table_name).await?;
        validate_applied_migrations(&applied, self)?;

        let steps = self.build_plan(&applied, target);

        if self.locking {
            conn.unlock().await?;
        }

        Ok(steps)
    }

    #[doc(hidden)]
    pub async fn rollback_direct<C>(&self, conn: &mut C) -> Result<bool, MigrateError>
    where
        C: Migrate,
    {
        let n = self
            .rollback_direct_inner(conn, RollbackTarget::Last, true)
            .await?;
        Ok(n > 0)
    }

    async fn rollback_direct_inner<C>(
        &self,
        conn: &mut C,
        target: RollbackTarget,
        already_locked: bool,
    ) -> Result<u32, MigrateError>
    where
        C: Migrate,
    {
        if !already_locked && self.locking {
            conn.lock().await?;
        }

        let result = async {
            conn.ensure_migrations_table(&self.table_name).await?;

            let dirty = conn.dirty_version(&self.table_name).await?;
            if let Some(version) = dirty {
                return Err(MigrateError::Dirty(version));
            }

            let applied = conn.list_applied_migrations(&self.table_name).await?;
            validate_applied_migrations(&applied, self)?;

            let steps = self.build_plan(&applied, target);
            let count = steps.len() as u32;

            for step in &steps {
                conn.revert(&self.table_name, step.migration).await?;
            }

            Ok(count)
        }
        .await;

        if !already_locked && self.locking {
            conn.unlock().await?;
        }

        result
    }

    fn build_plan<'a>(
        &'a self,
        applied_migrations: &[AppliedMigration],
        target: RollbackTarget,
    ) -> Vec<RollbackStep<'a>> {
        let target_version = match target {
            RollbackTarget::Last => applied_migrations
                .len()
                .checked_sub(2)
                .and_then(|i| applied_migrations.get(i))
                .map(|m| m.version)
                .unwrap_or(i64::MIN),
            RollbackTarget::Count(n) => {
                let len = applied_migrations.len();
                let n = n as usize;
                if n >= len {
                    i64::MIN
                } else {
                    applied_migrations[len - n - 1].version
                }
            }
            RollbackTarget::Version(v) => v,
            RollbackTarget::All => i64::MIN,
        };

        let applied_set: HashSet<_> = applied_migrations.iter().map(|m| m.version).collect();
        let applied_map: HashMap<_, _> = applied_migrations
            .iter()
            .map(|m| (m.version, m))
            .collect();

        let mut steps = Vec::new();

        for migration in self
            .iter()
            .rev()
            .filter(|m| m.migration_type.is_down_migration())
            .filter(|m| applied_set.contains(&m.version))
            .filter(|m| m.version > target_version)
        {
            let description = applied_map
                .get(&migration.version)
                .map(|_| migration.description.clone())
                .unwrap_or_else(|| migration.description.clone());

            steps.push(RollbackStep {
                version: migration.version,
                description,
                migration,
            });
        }

        steps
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
