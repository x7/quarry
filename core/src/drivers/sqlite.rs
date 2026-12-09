use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::engine::ConnConfig;
use crate::model::{Column, Output};
use crate::value::{hex, json_text};
use crate::{SqlConn, catalog, sql::Dialect};

use super::{ROW_CAP, http_client};

pub struct Lite {
    conn: Connection,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    if cfg.file.trim().is_empty() {
        bail!("choose a database file");
    }

    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if cfg.read_only {
        flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    }

    let conn = Connection::open_with_flags(super::expand(&cfg.file), flags)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys = ON")?;

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::SQLITE, Lite { conn }, &catalog::SQLITE)))
}

fn cell(v: ValueRef) -> Option<String> {
    match v {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(f.to_string()),
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Some(hex(b)),
    }
}

fn guess_type(v: ValueRef) -> &'static str {
    match v {
        ValueRef::Integer(_) => "integer",
        ValueRef::Real(_) => "real",
        ValueRef::Blob(_) => "blob",
        _ => "text",
    }
}

impl Lite {
    fn run(&mut self, sql: &str) -> Result<Output> {
        let mut stmt = self.conn.prepare(sql)?;
        let mut out = Output::default();
        let n = stmt.column_count();
        if n == 0 {
            stmt.raw_execute()?;
            out.affected = Some(self.conn.changes());

            return Ok(out);
        }

        out.columns = stmt.columns().iter().map(|c| Column::new(c.name(), c.decl_type().unwrap_or(""))).collect();
        let mut rows = stmt.raw_query();
        while let Some(row) = rows.next()? {
            if out.rows.len() >= ROW_CAP {
                out.truncated = true;
                break;
            }

            if out.rows.is_empty() {
                fill_types(&mut out.columns, row);
            }

            out.rows.push((0..n).map(|i| row.get_ref(i).ok().and_then(cell)).collect());
        }

        Ok(out)
    }
}

fn fill_types(cols: &mut [Column], row: &rusqlite::Row) {
    for (i, c) in cols.iter_mut().enumerate() {
        if !c.type_name.is_empty() {
            continue;
        }

        if let Ok(v) = row.get_ref(i) {
            *c = Column::new(c.name.clone(), guess_type(v));
        }
    }
}

#[async_trait]
impl SqlConn for Lite {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        tokio::task::block_in_place(|| self.run(sql))
    }
}

pub struct Hrana {
    http: reqwest::Client,
    url: String,
    token: String,
    baton: Option<String>,
}

pub async fn connect_libsql(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let base = cfg.url.trim().replacen("libsql://", "https://", 1).trim_end_matches('/').to_string();
    let mut conn = Hrana { http: http_client()?, url: base, token: cfg.token.clone(), baton: None };
    conn.exec("SELECT 1").await?;

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::SQLITE, conn, &catalog::SQLITE)))
}

fn hrana_value(v: &Value) -> Option<String> {
    match v["type"].as_str() {
        Some("null") | None => None,
        Some("blob") => {
            let raw = v["base64"].as_str().unwrap_or("");
            let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD_NO_PAD, raw.trim_end_matches('=')).unwrap_or_default();

            Some(hex(&bytes))
        }
        Some(_) => json_text(&v["value"]),
    }
}

#[async_trait]
impl SqlConn for Hrana {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let body = json!({ "baton": self.baton, "requests": [{ "type": "execute", "stmt": { "sql": sql, "want_rows": true } }] });
        let mut req = self.http.post(format!("{}/v2/pipeline", self.url)).json(&body);
        if !self.token.is_empty() {
            req = req.bearer_auth(&self.token);
        }

        let resp: Value = super::checked_json(req.send().await?).await?;
        self.baton = resp["baton"].as_str().map(str::to_string);
        let first = &resp["results"][0];
        if first["type"] == "error" {
            bail!("{}", first["error"]["message"].as_str().unwrap_or("libsql error"));
        }

        let result = &first["response"]["result"];
        let mut out = Output::default();
        let cols = result["cols"].as_array().cloned().unwrap_or_default();
        out.columns = cols.iter().map(|c| Column::new(c["name"].as_str().unwrap_or(""), c["decltype"].as_str().unwrap_or(""))).collect();
        for row in result["rows"].as_array().into_iter().flatten().take(ROW_CAP) {
            out.rows.push(row.as_array().into_iter().flatten().map(hrana_value).collect());
        }

        if out.columns.is_empty() {
            out.affected = result["affected_row_count"].as_u64();
        }

        Ok(out)
    }
}

pub struct D1 {
    http: reqwest::Client,
    url: String,
    token: String,
}

pub async fn connect_d1(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    if cfg.account.is_empty() || cfg.database.is_empty() {
        bail!("account ID and database ID are required");
    }

    let url = format!("https://api.cloudflare.com/client/v4/accounts/{}/d1/database/{}/raw", cfg.account.trim(), cfg.database.trim());
    let mut conn = D1 { http: http_client()?, url, token: cfg.token.clone() };
    conn.exec("SELECT 1").await?;

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::SQLITE, conn, &catalog::SQLITE_NO_TX)))
}

#[async_trait]
impl SqlConn for D1 {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let req = self.http.post(&self.url).bearer_auth(&self.token).json(&json!({ "sql": sql }));
        let resp: Value = req.send().await?.json().await?;
        if resp["success"] != true {
            let msg = resp["errors"][0]["message"].as_str().unwrap_or("D1 request failed");

            return Err(anyhow!("{msg}"));
        }

        let result = &resp["result"][0];
        let mut out = Output::default();
        let cols = result["results"]["columns"].as_array().cloned().unwrap_or_default();
        out.columns = cols.iter().map(|c| Column::new(c.as_str().unwrap_or(""), "")).collect();
        for row in result["results"]["rows"].as_array().into_iter().flatten().take(ROW_CAP) {
            out.rows.push(row.as_array().into_iter().flatten().map(json_text).collect());
        }

        if out.columns.is_empty() {
            out.affected = result["meta"]["changes"].as_u64();
        }

        Ok(out)
    }
}
