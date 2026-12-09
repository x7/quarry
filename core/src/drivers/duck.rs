use anyhow::{Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, NaiveTime};
use duckdb::types::{TimeUnit, Value};
use duckdb::{AccessMode, Config, Connection};

use crate::engine::ConnConfig;
use crate::model::{Column, Output};
use crate::sql::{first_word, is_write};
use crate::value::hex;
use crate::{SqlConn, catalog, sql::Dialect};

use super::ROW_CAP;

pub struct Duck {
    conn: Connection,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let path = super::expand(&cfg.file);
    if path.trim().is_empty() {
        bail!("choose a database file, or :memory:");
    }

    let mut config = Config::default();
    if cfg.read_only {
        config = config.access_mode(AccessMode::ReadOnly)?;
    }

    let conn = match path.as_str() {
        ":memory:" => Connection::open_in_memory_with_flags(config)?,
        p => Connection::open_with_flags(p, config)?,
    };

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::DUCKDB, Duck { conn }, &catalog::DUCKDB)))
}

fn micros(unit: TimeUnit, v: i64) -> i64 {
    match unit {
        TimeUnit::Second => v * 1_000_000,
        TimeUnit::Millisecond => v * 1000,
        TimeUnit::Microsecond => v,
        TimeUnit::Nanosecond => v / 1000,
    }
}

fn join(items: impl Iterator<Item = String>, open: &str, close: &str) -> String {
    format!("{open}{}{close}", items.collect::<Vec<_>>().join(", "))
}

fn nested(v: &Value) -> String {
    match v {
        Value::Text(s) | Value::Enum(s) => format!("'{s}'"),
        other => text(other).unwrap_or_else(|| "NULL".into()),
    }
}

fn text(v: &Value) -> Option<String> {
    let s = match v {
        Value::Null => return None,
        Value::Boolean(b) => b.to_string(),
        Value::TinyInt(i) => i.to_string(),
        Value::SmallInt(i) => i.to_string(),
        Value::Int(i) => i.to_string(),
        Value::BigInt(i) => i.to_string(),
        Value::HugeInt(i) => i.to_string(),
        Value::UHugeInt(i) => i.to_string(),
        Value::UTinyInt(i) => i.to_string(),
        Value::USmallInt(i) => i.to_string(),
        Value::UInt(i) => i.to_string(),
        Value::UBigInt(i) => i.to_string(),
        Value::Float(f) => f.to_string(),
        Value::Double(f) => f.to_string(),
        Value::Decimal(d) => d.to_string(),
        Value::Timestamp(u, t) => DateTime::from_timestamp_micros(micros(*u, *t)).map(|d| d.naive_utc().to_string()).unwrap_or_default(),
        Value::Date32(d) => DateTime::from_timestamp(*d as i64 * 86400, 0).map(|d| d.date_naive().to_string()).unwrap_or_default(),
        Value::Time64(u, t) => {
            let us = micros(*u, *t);
            NaiveTime::from_num_seconds_from_midnight_opt((us / 1_000_000) as u32, ((us % 1_000_000) * 1000) as u32).map(|t| t.to_string()).unwrap_or_default()
        }
        Value::Interval { months, days, nanos } => format!("{months} months {days} days {}s", *nanos as f64 / 1e9),
        Value::Text(s) | Value::Enum(s) => s.clone(),
        Value::Blob(b) | Value::Geometry(b) => hex(b),
        Value::List(items) | Value::Array(items) => join(items.iter().map(nested), "[", "]"),
        Value::Struct(map) => join(map.iter().map(|(k, v)| format!("'{k}': {}", nested(v))), "{", "}"),
        Value::Map(map) => join(map.iter().map(|(k, v)| format!("{}={}", nested(k), nested(v))), "{", "}"),
        Value::Union(inner) => return text(inner),
        other => format!("{other:?}"),
    };

    Some(s)
}

fn type_label(t: &duckdb::arrow::datatypes::DataType) -> String {
    let s = format!("{t:?}");

    s.split('(').next().unwrap_or(&s).to_string()
}

impl Duck {
    fn run(&mut self, sql: &str) -> Result<Output> {
        let mut stmt = self.conn.prepare(sql)?;
        let mut out = Output::default();
        let mut rows = stmt.query([])?;
        let st = rows.as_ref().expect("statement");
        let n = st.column_count();
        let names = st.column_names();
        out.columns = (0..n).map(|i| Column::new(names[i].clone(), type_label(&st.column_type(i)))).collect();

        while let Some(row) = rows.next()? {
            if out.rows.len() >= ROW_CAP {
                out.truncated = true;
                break;
            }

            out.rows.push((0..n).map(|i| row.get::<_, Value>(i).ok().and_then(|v| text(&v))).collect());
        }

        let count_only = out.columns.len() == 1 && out.columns[0].name == "Count" && is_write(sql);
        if count_only || (out.columns.is_empty() && first_word(sql) != "SELECT") {
            out.affected = out.rows.first().and_then(|r| r[0].as_ref()).and_then(|v| v.parse().ok()).or(Some(0));
            out.columns.clear();
            out.rows.clear();
        }

        Ok(out)
    }
}

#[async_trait]
impl SqlConn for Duck {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        tokio::task::block_in_place(|| self.run(sql))
    }
}
