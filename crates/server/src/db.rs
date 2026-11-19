//! Postgres access via sqlx. Migrations come from `sqlx::migrate!` (./migrations).

use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

pub type Db = PgPool;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub fn migrations() -> &'static Migrator {
    &MIGRATOR
}

pub async fn connect(url: &str) -> anyhow::Result<Db> {
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(url)
        .await?;
    Ok(pool)
}

pub async fn migrate(pool: &Db) -> anyhow::Result<()> {
    MIGRATOR.run(pool).await?;
    Ok(())
}
