use anyhow::{Result, bail};
use async_trait::async_trait;

use crate::engine::ConnConfig;
use crate::model::{Column, Output};
use crate::{SqlConn, catalog, sql::Dialect};

use super::{ROW_CAP, http_client};

pub struct Ch {
    http: reqwest::Client,
    base: String,
    user: String,
    password: String,
    database: String,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn crate::Driver>> {
    let mut conn = Ch {
        http: http_client()?,
        base: cfg.http_base(8123),
        user: cfg.user.clone(),
        password: cfg.password.clone(),
        database: cfg.database.clone(),
    };
    conn.exec("SELECT 1").await?;

    Ok(Box::new(crate::SqlDriver::new(cfg.engine, Dialect::CLICKHOUSE, conn, &catalog::CLICKHOUSE)))
}

fn unescape(field: &str) -> Option<String> {
    if field == "\\N" {
        return None;
    }

    if !field.contains('\\') {
        return Some(field.to_string());
    }

    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }

        let esc = match chars.next() {
            Some('t') => '\t',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('0') => '\0',
            Some(o) => o,
            None => '\\',
        };
        out.push(esc);
    }

    Some(out)
}

pub fn parse_tsv(body: &str) -> Output {
    let mut lines = body.split('\n');
    let names: Vec<&str> = lines.next().unwrap_or("").split('\t').collect();
    let types: Vec<&str> = lines.next().unwrap_or("").split('\t').collect();
    let mut out = Output::default();
    if names.len() == 1 && names[0].is_empty() {
        return out;
    }

    out.columns = names.iter().zip(types.iter().chain(std::iter::repeat(&""))).map(|(n, t)| Column::new(unescape(n).unwrap_or_default(), *t)).collect();
    for line in lines.filter(|l| !l.is_empty()) {
        if out.rows.len() >= ROW_CAP {
            out.truncated = true;
            break;
        }

        out.rows.push(line.split('\t').map(unescape).collect());
    }

    out
}

#[async_trait]
impl SqlConn for Ch {
    async fn exec(&mut self, sql: &str) -> Result<Output> {
        let mut params = vec![("default_format", "TabSeparatedWithNamesAndTypes"), ("max_result_rows", "200000"), ("result_overflow_mode", "break")];
        if !self.database.is_empty() {
            params.push(("database", self.database.as_str()));
        }

        let resp = self
            .http
            .post(&self.base)
            .query(&params)
            .header("X-ClickHouse-User", &self.user)
            .header("X-ClickHouse-Key", &self.password)
            .body(sql.to_string())
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!("{}", body.trim());
        }

        let mut out = parse_tsv(&body);
        if out.columns.is_empty() {
            out.message = Some("OK".into());
        }

        Ok(out)
    }
}
