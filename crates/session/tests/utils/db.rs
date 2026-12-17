use sqlx::migrate::Migrator;

/// The indexer's migrations. `#[sqlx::test(migrator = "utils::MIGRATOR")]` applies them to the
/// fresh database it creates for each test, so tests don't share any indexer state.
pub static MIGRATOR: Migrator = sqlx::migrate!("../indexer/migrations");
