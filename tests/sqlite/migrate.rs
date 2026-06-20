use sqlx::migrate::Migrator;
use sqlx::pool::PoolConnection;
use sqlx::sqlite::{Sqlite, SqliteConnection};
use sqlx::Executor;
use sqlx::Row;
use std::path::Path;

#[sqlx::test(migrations = false)]
async fn simple(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_simple")).await?;

    // run migration
    migrator.run(&mut conn).await?;

    // check outcome
    let res: String = conn
        .fetch_one("SELECT some_payload FROM migrations_simple_test")
        .await?
        .get(0);
    assert_eq!(res, "110_suffix");

    // running it a 2nd time should still work
    migrator.run(&mut conn).await?;

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn reversible(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_reversible")).await?;

    // run migration
    migrator.run(&mut conn).await?;

    // check outcome
    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 101);

    // roll back nothing (last version)
    migrator.undo(&mut conn, 20220721125033).await?;

    // check outcome
    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 101);

    // roll back one version
    migrator.undo(&mut conn, 20220721124650).await?;

    // check outcome
    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 100);

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn skip(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;
    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_reversible")).await?;

    // get to the state of after the first migration manually
    let sql = include_str!("migrations_reversible/20220721124650_add_table.up.sql");
    let statements: Vec<&str> = sql.split(';').filter(|s| !s.trim().is_empty()).collect();
    for statement in statements {
        conn.execute(statement).await?;
    }

    // skip first migration
    migrator.skip(&mut conn, Some(20220721124650)).await?;

    // check outcome
    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 100);

    // run remaining migration
    migrator.run(&mut conn).await?;

    // check outcome
    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 101);

    // roll back one version
    migrator.undo(&mut conn, 20220721124650).await?;

    // check outcome
    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 100);

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn no_tx(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;
    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_no_tx")).await?;

    // run migration
    migrator.run(&mut conn).await?;

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn no_tx_reversible(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_no_tx_reversible")).await?;

    // run migration
    migrator.run(&mut conn).await?;

    // check outcome
    let res: String = conn.fetch_one("PRAGMA JOURNAL_MODE").await?.get(0);
    assert_eq!(res, "wal".to_string());

    // roll back
    migrator.undo(&mut conn, -1).await?;

    // check outcome
    let res: String = conn.fetch_one("PRAGMA JOURNAL_MODE").await?.get(0);
    assert_eq!(res, "delete".to_string());

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn rollback_last(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_reversible")).await?;

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(!rolled_back, "rollback with no applied migrations should return false");

    migrator.run(&mut conn).await?;

    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 101);

    let count: i64 = conn
        .fetch_one("SELECT COUNT(*) FROM _sqlx_migrations")
        .await?
        .get(0);
    assert_eq!(count, 2);

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(rolled_back);

    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 100);

    let count: i64 = conn
        .fetch_one("SELECT COUNT(*) FROM _sqlx_migrations")
        .await?
        .get(0);
    assert_eq!(count, 1);

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(rolled_back);

    let table_exists: bool = conn
        .fetch_one(
            "SELECT EXISTS (SELECT name FROM sqlite_master WHERE type='table' AND name='migrations_reversible_test')"
        )
        .await?
        .get(0);
    assert!(!table_exists);

    let count: i64 = conn
        .fetch_one("SELECT COUNT(*) FROM _sqlx_migrations")
        .await?
        .get(0);
    assert_eq!(count, 0);

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(!rolled_back);

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn rollback_no_tx(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let migrator =
        Migrator::new(Path::new("tests/sqlite/migrations_no_tx_reversible")).await?;

    migrator.run(&mut conn).await?;

    let res: String = conn.fetch_one("PRAGMA JOURNAL_MODE").await?.get(0);
    assert_eq!(res, "wal".to_string());

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(rolled_back);

    let res: String = conn.fetch_one("PRAGMA JOURNAL_MODE").await?.get(0);
    assert_eq!(res, "delete".to_string());

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn rollback_and_reapply(mut conn: PoolConnection<Sqlite>) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let migrator = Migrator::new(Path::new("tests/sqlite/migrations_reversible")).await?;

    migrator.run(&mut conn).await?;

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(rolled_back);

    migrator.run(&mut conn).await?;

    let res: i64 = conn
        .fetch_one("SELECT some_payload FROM migrations_reversible_test")
        .await?
        .get(0);
    assert_eq!(res, 101);

    let count: i64 = conn
        .fetch_one("SELECT COUNT(*) FROM _sqlx_migrations")
        .await?
        .get(0);
    assert_eq!(count, 2);

    Ok(())
}

#[sqlx::test(migrations = false)]
async fn rollback_single_migration(
    mut conn: PoolConnection<Sqlite>,
) -> anyhow::Result<()> {
    clean_up(&mut conn).await?;

    let single_dir = tempfile::tempdir()?;
    std::fs::write(
        single_dir.path().join("20240101000000_single.up.sql"),
        "CREATE TABLE rollback_single_test (id BIGINT PRIMARY KEY);\n",
    )?;
    std::fs::write(
        single_dir.path().join("20240101000000_single.down.sql"),
        "DROP TABLE rollback_single_test;\n",
    )?;

    let migrator = Migrator::new(single_dir.path()).await?;

    migrator.run(&mut conn).await?;

    let table_exists: bool = conn
        .fetch_one(
            "SELECT EXISTS (SELECT name FROM sqlite_master WHERE type='table' AND name='rollback_single_test')"
        )
        .await?
        .get(0);
    assert!(table_exists);

    let rolled_back = migrator.rollback(&mut conn).await?;
    assert!(rolled_back);

    let table_exists: bool = conn
        .fetch_one(
            "SELECT EXISTS (SELECT name FROM sqlite_master WHERE type='table' AND name='rollback_single_test')"
        )
        .await?
        .get(0);
    assert!(!table_exists);

    let count: i64 = conn
        .fetch_one("SELECT COUNT(*) FROM _sqlx_migrations")
        .await?
        .get(0);
    assert_eq!(count, 0);

    Ok(())
}

/// Ensure that we have a clean initial state.
async fn clean_up(conn: &mut SqliteConnection) -> anyhow::Result<()> {
    conn.execute("DROP TABLE migrations_simple_test").await.ok();
    conn.execute("DROP TABLE migrations_reversible_test")
        .await
        .ok();
    conn.execute("DROP TABLE rollback_single_test").await.ok();
    conn.execute("DROP TABLE _sqlx_migrations").await.ok();

    Ok(())
}
