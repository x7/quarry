use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use futures::{StreamExt, pin_mut};
use tokio_postgres::{Client, SimpleQueryMessage};

use crate::engine::{ConnConfig, Engine};
use crate::model::{Column, Kind, Output};
use crate::{SqlConn, catalog, sql::Dialect};

use super::{ROW_CAP, tls};

pub struct Pg {
    client: Client,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let mut pc = tokio_postgres::Config::new();
    let db = match (cfg.database.is_empty(), cfg.engine) {
        (false, _) => cfg.database.clone(),
        (true, Engine::CockroachDb) => "defaultdb".into(),
        (true, Engine::Yugabyte) => "yugabyte".into(),
        (true, _) => "postgres".into(),
    };
    pc.host(&cfg.host).port(cfg.port).user(&cfg.user).dbname(&db).application_name("Quarry").connect_timeout(Duration::from_secs(10));
    if !cfg.password.is_empty() {
        pc.password(&cfg.password);
    }

    if cfg.read_only && cfg.engine != Engine::Redshift {
        pc.options("-c default_transaction_read_only=on");
    }

    let client = match cfg.tls {
        true => {
            pc.ssl_mode(tokio_postgres::config::SslMode::Require);
            let tls = tokio_postgres_rustls::MakeRustlsConnect::new(tls::insecure_config());
            let (client, conn) = pc.connect(tls).await?;
            tokio::spawn(conn);
            client
        }
        false => {
            let (client, conn) = pc.connect(tokio_postgres::NoTls).await?;
            tokio::spawn(conn);
            client
        }
    };

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::POSTGRES, Pg { client }, &catalog::POSTGRES)))
}

fn type_name(t: &tokio_postgres::types::Type) -> String {
    let name = t.name();
    match name.strip_prefix('_') {
        Some(inner) => format!("{inner}[]"),
        None => name.to_string(),
    }
}

#[async_trait]
impl SqlConn for Pg {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let typed = self.client.prepare(sql).await.ok();
        let stream = self.client.simple_query_raw(sql).await?;
        pin_mut!(stream);

        let mut out = Output::default();
        if let Some(stmt) = &typed {
            out.columns = stmt.columns().iter().map(|c| Column::new(c.name(), type_name(c.type_()))).collect();
        }

        while let Some(msg) = stream.next().await {
            match msg? {
                SimpleQueryMessage::RowDescription(cols) if out.columns.len() != cols.len() => {
                    out.columns = cols.iter().map(|c| Column::new(c.name(), "text")).collect();
                }
                SimpleQueryMessage::Row(row) if out.rows.len() < ROW_CAP => {
                    let cells = (0..row.len()).map(|i| row.get(i).map(|v| pg_text(v, out.columns.get(i).map(|c| c.kind)))).collect();
                    out.rows.push(cells);
                }
                SimpleQueryMessage::Row(_) => out.truncated = true,
                SimpleQueryMessage::CommandComplete(n) if out.columns.is_empty() => out.affected = Some(n),
                _ => {}
            }
        }

        Ok(out)
    }
}

fn pg_text(v: &str, kind: Option<Kind>) -> String {
    match (kind, v) {
        (Some(Kind::Bool), "t") => "true".into(),
        (Some(Kind::Bool), "f") => "false".into(),
        _ => v.to_string(),
    }
}
