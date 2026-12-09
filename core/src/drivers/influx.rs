use std::time::Instant;

use anyhow::{Result, bail};
use async_trait::async_trait;

use crate::engine::{ConnConfig, Engine};
use crate::model::*;
use crate::value::parse_csv;
use crate::{Batch, Driver, clean_error};

use super::{ROW_CAP, http_client};

pub struct Influx {
    http: reqwest::Client,
    base: String,
    org: String,
    token: String,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    let ix = Influx { http: http_client()?, base: cfg.http_base(8086), org: cfg.org.clone(), token: cfg.token.clone() };
    ix.get("/api/v2/buckets?limit=1").await?;

    Ok(Box::new(ix))
}

const HIDDEN: [&str; 6] = ["", "result", "table", "_start", "_stop", "_measurement"];

pub fn parse_flux_csv(body: &str, keep_meta: bool) -> Output {
    let mut out = Output::default();
    let mut header: Option<Vec<String>> = None;
    for row in parse_csv(body) {
        if row.iter().all(|c| c.is_empty()) {
            header = None;
            continue;
        }

        let hdr = match &header {
            Some(h) => h.clone(),
            None => {
                header = Some(row);
                continue;
            }
        };
        merge_row(&mut out, &hdr, row, keep_meta);
    }

    out.truncated = out.rows.len() >= ROW_CAP;
    out.rows.truncate(ROW_CAP);

    out
}

fn merge_row(out: &mut Output, hdr: &[String], row: Vec<String>, keep_meta: bool) {
    let mut cells: Row = vec![None; out.columns.len()];
    for (name, value) in hdr.iter().zip(row) {
        if !keep_meta && HIDDEN.contains(&name.as_str()) {
            continue;
        }

        let idx = match out.col(name) {
            Some(i) => i,
            None => {
                let kind = match name.as_str() {
                    "_time" => "time",
                    "_value" => "float",
                    _ => "string",
                };
                out.columns.push(Column::new(name.clone(), kind));
                cells.push(None);
                out.columns.len() - 1
            }
        };
        cells.resize(out.columns.len(), None);
        cells[idx] = Some(value).filter(|v| !v.is_empty());
    }

    out.rows.push(cells);
}

fn flux_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn flux_value(v: &str) -> String {
    match v.trim().parse::<f64>() {
        Ok(_) => v.trim().to_string(),
        Err(_) => flux_str(v),
    }
}

fn predicate(f: &Filter) -> String {
    let c = format!("r[{}]", flux_str(&f.column));
    let v = flux_value(&f.value);
    match f.op {
        Op::Eq => format!("{c} == {v}"),
        Op::Ne => format!("{c} != {v}"),
        Op::Lt => format!("{c} < {v}"),
        Op::Gt => format!("{c} > {v}"),
        Op::Le => format!("{c} <= {v}"),
        Op::Ge => format!("{c} >= {v}"),
        Op::Contains | Op::In => format!("strings.containsStr(v: string(v: {c}), substr: {})", flux_str(&f.value)),
        Op::NotContains => format!("not strings.containsStr(v: string(v: {c}), substr: {})", flux_str(&f.value)),
        Op::StartsWith => format!("strings.hasPrefix(v: string(v: {c}), prefix: {})", flux_str(&f.value)),
        Op::IsNull => format!("not exists {c}"),
        Op::NotNull => format!("exists {c}"),
    }
}

impl Influx {
    async fn get(&self, path: &str) -> Result<serde_json::Value> {
        let resp = self.http.get(format!("{}{path}", self.base)).header("Authorization", format!("Token {}", self.token)).send().await?;
        let status = resp.status();
        let v: serde_json::Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            bail!("{}", v["message"].as_str().unwrap_or("request failed"));
        }

        Ok(v)
    }

    async fn flux(&self, script: &str, keep_meta: bool) -> Result<Output> {
        let resp = self
            .http
            .post(format!("{}/api/v2/query", self.base))
            .query(&[("org", &self.org)])
            .header("Authorization", format!("Token {}", self.token))
            .header("Content-Type", "application/vnd.flux")
            .header("Accept", "application/csv")
            .body(script.to_string())
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            bail!("{}", v["message"].as_str().unwrap_or(&body));
        }

        Ok(parse_flux_csv(&body, keep_meta))
    }

    async fn values(&self, script: &str) -> Vec<String> {
        let out = match self.flux(script, false).await {
            Ok(o) => o,
            Err(_) => return Vec::new(),
        };
        let idx = out.col("_value").unwrap_or(0);

        out.rows.iter().filter_map(|r| r.get(idx).cloned().flatten()).collect()
    }
}

#[async_trait]
impl Driver for Influx {
    fn engine(&self) -> Engine {
        Engine::InfluxDb
    }

    async fn run(&self, script: &str) -> Batch {
        let t = Instant::now();
        let mut batch = Batch::default();
        match self.flux(script, true).await {
            Ok(mut out) => {
                out.statement = script.trim().to_string();
                out.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
                batch.outputs.push(out);
            }
            Err(e) => {
                batch.error = Some(clean_error(&e));
                batch.failed = Some(script.trim().to_string());
            }
        }

        batch
    }

    async fn tree(&self) -> Result<Vec<SchemaNode>> {
        let resp = self.get(&format!("/api/v2/buckets?limit=100&org={}", self.org)).await?;
        let mut nodes = Vec::new();
        for b in resp["buckets"].as_array().into_iter().flatten() {
            let name = b["name"].as_str().unwrap_or("").to_string();
            if name.starts_with('_') {
                continue;
            }

            let script = format!("import \"influxdata/influxdb/schema\"\nschema.measurements(bucket: {})", flux_str(&name));
            let objects = self.values(&script).await.into_iter().map(|m| Obj { obj: ObjRef::new(Some(&name), &m, ObjKind::Measurement), rows: None, detail: None }).collect();
            nodes.push(SchemaNode { name, objects });
        }

        Ok(nodes)
    }

    async fn structure(&self, obj: &ObjRef) -> Result<Structure> {
        let bucket = flux_str(obj.schema.as_deref().unwrap_or(""));
        let m = flux_str(&obj.name);
        let tags = self.values(&format!("import \"influxdata/influxdb/schema\"\nschema.measurementTagKeys(bucket: {bucket}, measurement: {m})")).await;
        let fields = self.values(&format!("import \"influxdata/influxdb/schema\"\nschema.measurementFieldKeys(bucket: {bucket}, measurement: {m})")).await;
        let mut st = Structure::default();
        st.columns.push(ColumnInfo { name: "_time".into(), type_name: "time".into(), ..Default::default() });
        for t in tags.into_iter().filter(|t| !t.starts_with('_')) {
            st.columns.push(ColumnInfo { name: t, type_name: "tag".into(), extra: Some("tag".into()), ..Default::default() });
        }

        for f in fields {
            st.columns.push(ColumnInfo { name: f, type_name: "field".into(), nullable: true, extra: Some("field".into()), ..Default::default() });
        }

        Ok(st)
    }

    async fn browse(&self, obj: &ObjRef, req: &Browse, _st: &Structure) -> Result<Output> {
        let mut script = String::from("import \"strings\"\n");
        script.push_str(&format!(
            "from(bucket: {})\n  |> range(start: 0)\n  |> filter(fn: (r) => r._measurement == {})\n  |> pivot(rowKey: [\"_time\"], columnKey: [\"_field\"], valueColumn: \"_value\")\n  |> group()\n",
            flux_str(obj.schema.as_deref().unwrap_or("")),
            flux_str(&obj.name)
        ));
        for f in &req.filters {
            script.push_str(&format!("  |> filter(fn: (r) => {})\n", predicate(f)));
        }

        let (col, desc) = req.sort.first().map(|(c, asc)| (c.clone(), !asc)).unwrap_or(("_time".into(), true));
        script.push_str(&format!("  |> sort(columns: [{}], desc: {desc})\n  |> limit(n: {}, offset: {})", flux_str(&col), req.limit, req.offset));

        self.flux(&script, false).await
    }

    async fn count(&self, _obj: &ObjRef, _req: &Browse, _st: &Structure) -> Result<Option<u64>> {
        Ok(None)
    }

    async fn apply(&self, _obj: &ObjRef, _edits: &[Edit], _st: &Structure) -> Result<u64> {
        bail!("InfluxDB data is read-only here")
    }

    fn editable(&self, _obj: &ObjRef, _st: &Structure) -> bool {
        false
    }
}
