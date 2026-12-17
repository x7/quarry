pub mod cassandra;
pub mod clickhouse;
pub mod duck;
pub mod dynamo;
pub mod elastic;
pub mod influx;
pub mod mongo;
pub mod mssql;
pub mod mysql;
pub mod pg;
pub mod redis;
pub mod sqlite;
pub mod tls;

use anyhow::{Result, bail};

use crate::Driver;
use crate::engine::{ConnConfig, Engine};

pub const ROW_CAP: usize = 100_000;

pub fn http_client() -> Result<reqwest::Client> {
    tls::provider();
    let client = reqwest::Client::builder()
        .user_agent("Quarry")
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(300))
        .danger_accept_invalid_certs(true)
        .build()?;

    Ok(client)
}

pub async fn checked_json(resp: reqwest::Response) -> Result<serde_json::Value> {
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        bail!("{} {}", status.as_u16(), text.trim());
    }

    Ok(serde_json::from_str(&text)?)
}

pub fn expand(path: &str) -> String {
    let p = path.trim();
    match (p.strip_prefix("~/").or(p.strip_prefix("~\\")), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => p.to_string(),
    }
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    tls::provider();
    let resolved = cfg.resolved();
    let cfg = &resolved;
    match cfg.engine {
        Engine::Postgres | Engine::CockroachDb | Engine::Redshift | Engine::Greenplum | Engine::Yugabyte => pg::connect(cfg).await,
        Engine::MySql | Engine::MariaDb | Engine::TiDb | Engine::SingleStore => mysql::connect(cfg).await,
        Engine::Sqlite => sqlite::connect(cfg).await,
        Engine::LibSql => sqlite::connect_libsql(cfg).await,
        Engine::CloudflareD1 => sqlite::connect_d1(cfg).await,
        Engine::DuckDb => duck::connect(cfg).await,
        Engine::SqlServer => mssql::connect(cfg).await,
        Engine::ClickHouse => clickhouse::connect(cfg).await,
        Engine::Cassandra => cassandra::connect(cfg).await,
        Engine::Redis => redis::connect(cfg).await,
        Engine::MongoDb => mongo::connect(cfg).await,
        Engine::Elasticsearch => elastic::connect(cfg).await,
        Engine::DynamoDb => dynamo::connect(cfg).await,
        Engine::InfluxDb => influx::connect(cfg).await,
    }
}
