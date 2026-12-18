use anyhow::Result;
use async_trait::async_trait;
use mysql_async::consts::ColumnType;
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, OptsBuilder, SslOpts, Value};

use crate::engine::{ConnConfig, Engine};
use crate::model::{Column, Output};
use crate::value::{hex, text_or_hex};
use crate::{SqlConn, catalog, sql::Dialect};

use super::ROW_CAP;

pub struct My {
    conn: Conn,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let mut opts = OptsBuilder::default()
        .ip_or_hostname(cfg.host.clone())
        .tcp_port(cfg.port)
        .user(Some(cfg.user.clone()))
        .prefer_socket(false)
        .stmt_cache_size(0);
    if !cfg.password.is_empty() {
        opts = opts.pass(Some(cfg.password.clone()));
    }

    if !cfg.database.is_empty() {
        opts = opts.db_name(Some(cfg.database.clone()));
    }

    if cfg.read_only && matches!(cfg.engine, Engine::MySql | Engine::MariaDb) {
        opts = opts.init(vec!["SET SESSION TRANSACTION READ ONLY"]);
    }

    if cfg.tls {
        opts = opts.ssl_opts(Some(SslOpts::default().with_danger_accept_invalid_certs(true).with_danger_skip_domain_validation(true)));
    }

    let conn = Conn::new(opts).await?;

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::MYSQL, My { conn }, &catalog::MYSQL)))
}

fn type_name(col: &mysql_async::Column) -> String {
    let binary = col.character_set() == 63;
    let t = col.column_type();
    let name = match t {
        ColumnType::MYSQL_TYPE_BLOB | ColumnType::MYSQL_TYPE_LONG_BLOB | ColumnType::MYSQL_TYPE_MEDIUM_BLOB | ColumnType::MYSQL_TYPE_TINY_BLOB if !binary => "text".to_string(),
        ColumnType::MYSQL_TYPE_STRING | ColumnType::MYSQL_TYPE_VAR_STRING | ColumnType::MYSQL_TYPE_VARCHAR if binary => "varbinary".to_string(),
        ColumnType::MYSQL_TYPE_NEWDECIMAL => "decimal".to_string(),
        ColumnType::MYSQL_TYPE_LONGLONG => "bigint".to_string(),
        ColumnType::MYSQL_TYPE_TINY => "tinyint".to_string(),
        other => format!("{other:?}").trim_start_matches("MYSQL_TYPE_").to_ascii_lowercase(),
    };

    name
}

fn format(v: Value, binary: bool) -> Option<String> {
    match v {
        Value::NULL => None,
        Value::Bytes(b) if binary => Some(hex(&b)),
        Value::Bytes(b) => Some(text_or_hex(&b)),
        Value::Int(i) => Some(i.to_string()),
        Value::UInt(u) => Some(u.to_string()),
        Value::Float(f) => Some(f.to_string()),
        Value::Double(f) => Some(f.to_string()),
        other => Some(other.as_sql(true).trim_matches('\'').to_string()),
    }
}

#[async_trait]
impl SqlConn for My {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let mut result = self.conn.query_iter(sql).await?;
        let mut out = Output::default();
        let cols = result.columns().map(|c| c.to_vec()).unwrap_or_default();
        out.columns = cols.iter().map(|c| Column::new(c.name_str(), type_name(c))).collect();
        let binary: Vec<bool> = out.columns.iter().map(|c| c.type_name.contains("binary") || c.type_name.contains("blob")).collect();

        while let Some(row) = result.next().await? {
            if out.rows.len() >= ROW_CAP {
                out.truncated = true;
                continue;
            }

            let vals = row.unwrap();
            out.rows.push(vals.into_iter().enumerate().map(|(i, v)| format(v, binary.get(i).copied().unwrap_or(false))).collect());
        }

        if out.columns.is_empty() {
            out.affected = Some(result.affected_rows());
        }

        drop(result);

        Ok(out)
    }
}
