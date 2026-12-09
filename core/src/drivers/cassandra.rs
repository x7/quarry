use anyhow::Result;
use async_trait::async_trait;
use futures::StreamExt;
use scylla::client::session::Session;
use scylla::client::session_builder::SessionBuilder;
use scylla::value::{CqlValue, Row};

use crate::engine::ConnConfig;
use crate::model::{Column, Output};
use crate::sql::returns_rows;
use crate::value::hex;
use crate::{SqlConn, catalog, sql::Dialect};

use super::ROW_CAP;

pub struct Cql {
    session: Session,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let mut builder = SessionBuilder::new().known_node(format!("{}:{}", cfg.host, cfg.port)).connection_timeout(std::time::Duration::from_secs(10));
    if !cfg.user.is_empty() {
        builder = builder.user(&cfg.user, &cfg.password);
    }

    let session = builder.build().await?;
    if !cfg.database.is_empty() {
        session.use_keyspace(&cfg.database, false).await?;
    }

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::CQL, Cql { session }, &catalog::CASSANDRA)))
}

fn type_name(debug: &str) -> String {
    if let Some(inner) = debug.strip_prefix("Native(") {
        return inner.trim_end_matches(')').to_ascii_lowercase();
    }

    for (needle, name) in [("List", "list"), ("Set", "set"), ("Map", "map"), ("UserDefinedType", "udt"), ("Tuple", "tuple"), ("Vector", "vector")] {
        if debug.contains(needle) {
            return name.to_string();
        }
    }

    debug.to_ascii_lowercase()
}

fn cell(v: Option<CqlValue>) -> Option<String> {
    match v? {
        CqlValue::Text(s) | CqlValue::Ascii(s) => Some(s),
        CqlValue::Blob(b) => Some(hex(&b)),
        CqlValue::Empty => None,
        other => Some(other.to_string()),
    }
}

#[async_trait]
impl SqlConn for Cql {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let mut out = Output::default();
        if !returns_rows(sql) {
            self.session.query_unpaged(sql, ()).await?;
            out.message = Some("OK".into());

            return Ok(out);
        }

        let pager = self.session.query_iter(sql, ()).await?;
        out.columns = pager.column_specs().iter().map(|c| Column::new(c.name(), type_name(&format!("{:?}", c.typ())))).collect();
        let mut rows = pager.rows_stream::<Row>()?;
        while let Some(row) = rows.next().await {
            if out.rows.len() >= ROW_CAP {
                out.truncated = true;
                break;
            }

            out.rows.push(row?.columns.into_iter().map(cell).collect());
        }

        Ok(out)
    }
}
