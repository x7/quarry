use std::time::Instant;

use anyhow::{Result, bail};
use async_trait::async_trait;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::engine::{ConnConfig, Engine};
use crate::model::*;
use crate::{Batch, Driver, clean_error};

use super::{ROW_CAP, http_client};

pub struct Dynamo {
    http: reqwest::Client,
    endpoint: String,
    host: String,
    region: String,
    access: String,
    secret: String,
    session: String,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    let region = match cfg.region.trim().is_empty() {
        true => "us-east-1".to_string(),
        false => cfg.region.trim().to_string(),
    };
    let endpoint = match cfg.url.trim().is_empty() {
        true => format!("https://dynamodb.{region}.amazonaws.com"),
        false => cfg.url.trim().trim_end_matches('/').to_string(),
    };
    let host = url::Url::parse(&endpoint)?.host_str().map(|h| h.to_string()).unwrap_or_default();
    let host = match url::Url::parse(&endpoint)?.port() {
        Some(p) => format!("{host}:{p}"),
        None => host,
    };
    let d = Dynamo { http: http_client()?, endpoint, host, region, access: cfg.user.clone(), secret: cfg.password.clone(), session: cfg.token.clone() };
    d.call("ListTables", json!({ "Limit": 1 })).await?;

    Ok(Box::new(d))
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("hmac key");
    m.update(data.as_bytes());

    m.finalize().into_bytes().to_vec()
}

fn sha_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn signature(secret: &str, date: &str, region: &str, string_to_sign: &str) -> String {
    let k_date = hmac(format!("AWS4{secret}").as_bytes(), date);
    let k_region = hmac(&k_date, region);
    let k_service = hmac(&k_region, "dynamodb");
    let k_signing = hmac(&k_service, "aws4_request");

    hex::encode(hmac(&k_signing, string_to_sign))
}

fn attr_text(v: &Value) -> Option<String> {
    let (tag, inner) = v.as_object()?.iter().next()?;
    match tag.as_str() {
        "NULL" => None,
        "S" | "N" | "B" => inner.as_str().map(str::to_string),
        "BOOL" => Some(inner.to_string()),
        _ => Some(plain(v).to_string()),
    }
}

fn plain(v: &Value) -> Value {
    let (tag, inner) = match v.as_object().and_then(|o| o.iter().next()) {
        Some(p) => p,
        None => return Value::Null,
    };
    match tag.as_str() {
        "N" => inner.as_str().and_then(|n| n.parse::<f64>().ok()).map(Value::from).unwrap_or(Value::Null),
        "M" => Value::Object(inner.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), plain(v))).collect()),
        "L" => Value::Array(inner.as_array().into_iter().flatten().map(plain).collect()),
        "NULL" => Value::Null,
        _ => inner.clone(),
    }
}

fn attr_type(v: &Value) -> String {
    v.as_object().and_then(|o| o.keys().next().cloned()).unwrap_or_else(|| "S".into())
}

fn partiql_value(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Array(items) => format!("[{}]", items.iter().map(partiql_value).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => format!("{{{}}}", m.iter().map(|(k, v)| format!("'{}': {}", k.replace('\'', "''"), partiql_value(v))).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

fn literal(v: &Cell, t: &str) -> String {
    let text = match v {
        Some(t) => t,
        None => return "NULL".into(),
    };
    let parsed: Option<Value> = match t {
        "N" => text.trim().parse::<f64>().ok().map(|_| Value::Number(text.trim().parse().unwrap_or(serde_json::Number::from(0)))),
        "BOOL" => text.trim().parse::<bool>().ok().map(Value::Bool),
        "M" | "L" | "SS" | "NS" => serde_json::from_str(text).ok(),
        _ => None,
    };

    match parsed {
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => partiql_value(&other),
        None => partiql_value(&Value::String(text.clone())),
    }
}

fn col_type<'a>(st: &'a Structure, name: &str) -> &'a str {
    st.columns.iter().find(|c| c.name == name).map(|c| c.type_name.as_str()).unwrap_or("S")
}

fn q(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn condition(f: &Filter, t: &str) -> String {
    let c = q(&f.column);
    let lit = literal(&Some(f.value.clone()), t);
    let str_lit = literal(&Some(f.value.clone()), "S");
    match f.op {
        Op::Eq => format!("{c} = {lit}"),
        Op::Ne => format!("{c} <> {lit}"),
        Op::Lt => format!("{c} < {lit}"),
        Op::Gt => format!("{c} > {lit}"),
        Op::Le => format!("{c} <= {lit}"),
        Op::Ge => format!("{c} >= {lit}"),
        Op::Contains => format!("contains({c}, {str_lit})"),
        Op::NotContains => format!("NOT contains({c}, {str_lit})"),
        Op::StartsWith => format!("begins_with({c}, {str_lit})"),
        Op::In => format!("{c} IN [{}]", f.value.split(',').map(|p| literal(&Some(p.trim().to_string()), t)).collect::<Vec<_>>().join(", ")),
        Op::IsNull => format!("{c} IS MISSING"),
        Op::NotNull => format!("{c} IS NOT MISSING"),
    }
}

fn where_sql(req: &Browse, st: &Structure) -> String {
    let mut parts: Vec<String> = req.filters.iter().map(|f| condition(f, col_type(st, &f.column))).collect();
    if !req.raw.trim().is_empty() {
        parts.push(format!("({})", req.raw.trim()));
    }

    match parts.is_empty() {
        true => String::new(),
        false => format!(" WHERE {}", parts.join(" AND ")),
    }
}

fn pairs(items: &[(String, Cell)], st: &Structure, sep: &str) -> String {
    items.iter().map(|(k, v)| format!("{} = {}", q(k), literal(v, col_type(st, k)))).collect::<Vec<_>>().join(sep)
}

fn items_output(items: &[Value], key_cols: &[(String, String)]) -> Output {
    let mut cols: Vec<(String, String)> = key_cols.to_vec();
    for it in items {
        for (k, v) in it.as_object().into_iter().flatten() {
            if !cols.iter().any(|(n, _)| n == k) {
                cols.push((k.clone(), attr_type(v)));
            }
        }
    }

    let rows = items.iter().map(|it| cols.iter().map(|(c, _)| it.get(c).and_then(attr_text)).collect()).collect();

    Output::rows_only(cols.into_iter().map(|(n, t)| Column::new(n, t)).collect(), rows)
}

impl Dynamo {
    async fn call(&self, target: &str, body: Value) -> Result<Value> {
        let payload = body.to_string();
        let now = chrono::Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = now.format("%Y%m%d").to_string();
        let target = format!("DynamoDB_20120810.{target}");
        let mut headers = vec![("content-type", "application/x-amz-json-1.0".to_string()), ("host", self.host.clone()), ("x-amz-date", amz_date.clone())];
        if !self.session.is_empty() {
            headers.push(("x-amz-security-token", self.session.clone()));
        }

        headers.push(("x-amz-target", target.clone()));
        let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
        let signed: Vec<&str> = headers.iter().map(|(k, _)| *k).collect();
        let signed = signed.join(";");
        let canonical = format!("POST\n/\n\n{canonical_headers}\n{signed}\n{}", sha_hex(payload.as_bytes()));
        let scope = format!("{date}/{}/dynamodb/aws4_request", self.region);
        let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", sha_hex(canonical.as_bytes()));
        let sig = signature(&self.secret, &date, &self.region, &to_sign);
        let auth = format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={sig}", self.access);

        let mut req = self.http.post(format!("{}/", self.endpoint)).header("Authorization", auth).body(payload);
        for (k, v) in headers.iter().filter(|(k, _)| *k != "host") {
            req = req.header(*k, v);
        }

        let resp = req.send().await?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = v["message"].as_str().or(v["Message"].as_str()).unwrap_or("request failed");
            let kind = v["__type"].as_str().unwrap_or("").rsplit('#').next().unwrap_or("");
            bail!("{kind}: {msg}");
        }

        Ok(v)
    }

    async fn statement(&self, sql: &str, skip: usize, want: usize) -> Result<(Vec<Value>, bool)> {
        let mut items = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut body = json!({ "Statement": sql });
            if let Some(t) = &token {
                body["NextToken"] = json!(t);
            }

            let resp = self.call("ExecuteStatement", body).await?;
            items.extend(resp["Items"].as_array().cloned().unwrap_or_default());
            token = resp["NextToken"].as_str().map(str::to_string);
            if token.is_none() || items.len() >= skip + want {
                break;
            }
        }

        let more = items.len() > skip + want || token.is_some();
        let page = items.into_iter().skip(skip).take(want).collect();

        Ok((page, more))
    }

    async fn keys(&self, table: &str) -> Result<(Vec<(String, String)>, Value)> {
        let desc = self.call("DescribeTable", json!({ "TableName": table })).await?;
        let t = &desc["Table"];
        let defs: Vec<(String, String)> = t["AttributeDefinitions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| (d["AttributeName"].as_str().unwrap_or("").to_string(), d["AttributeType"].as_str().unwrap_or("S").to_string()))
            .collect();
        let keys = t["KeySchema"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| {
                let name = k["AttributeName"].as_str()?.to_string();
                let ty = defs.iter().find(|(n, _)| *n == name).map(|(_, t)| t.clone()).unwrap_or_else(|| "S".into());

                Some((name, ty))
            })
            .collect();

        Ok((keys, t.clone()))
    }
}

fn index_info(idx: &Value, primary: bool) -> IndexInfo {
    IndexInfo {
        name: idx["IndexName"].as_str().unwrap_or("PRIMARY").to_string(),
        columns: idx["KeySchema"].as_array().into_iter().flatten().filter_map(|k| k["AttributeName"].as_str().map(str::to_string)).collect(),
        unique: primary,
        primary,
        method: None,
        def: None,
    }
}

pub fn statements(script: &str) -> Vec<String> {
    crate::sql::split_statements(script, false, false).into_iter().map(|(s, e)| script[s..e].to_string()).collect()
}

#[async_trait]
impl Driver for Dynamo {
    fn engine(&self) -> Engine {
        Engine::DynamoDb
    }

    async fn run(&self, script: &str) -> Batch {
        let mut batch = Batch::default();
        for stmt in statements(script) {
            let t = Instant::now();
            match self.statement(&stmt, 0, ROW_CAP).await {
                Ok((items, more)) => {
                    let mut out = items_output(&items, &[]);
                    out.truncated = more;
                    out.statement = stmt;
                    out.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
                    if out.columns.is_empty() && !crate::sql::returns_rows(&out.statement) {
                        out.message = Some("OK".into());
                    }

                    batch.outputs.push(out);
                }
                Err(e) => {
                    batch.error = Some(clean_error(&e));
                    batch.failed = Some(stmt);

                    return batch;
                }
            }
        }

        batch
    }

    async fn tree(&self) -> Result<Vec<SchemaNode>> {
        let mut names: Vec<String> = Vec::new();
        let mut start: Option<String> = None;
        loop {
            let mut body = json!({ "Limit": 100 });
            if let Some(s) = &start {
                body["ExclusiveStartTableName"] = json!(s);
            }

            let resp = self.call("ListTables", body).await?;
            names.extend(resp["TableNames"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_string)));
            start = resp["LastEvaluatedTableName"].as_str().map(str::to_string);
            if start.is_none() {
                break;
            }
        }

        let objects = names.iter().map(|n| Obj { obj: ObjRef::new(None, n, ObjKind::Table), rows: None, detail: None }).collect();

        Ok(vec![SchemaNode { name: self.region.clone(), objects }])
    }

    async fn structure(&self, obj: &ObjRef) -> Result<Structure> {
        let (keys, table) = self.keys(&obj.name).await?;
        let sample = self.call("Scan", json!({ "TableName": obj.name, "Limit": 100 })).await?;
        let out = items_output(sample["Items"].as_array().map(Vec::as_slice).unwrap_or(&[]), &keys);
        let mut st = Structure::default();
        for c in out.columns {
            let primary = keys.iter().any(|(k, _)| *k == c.name);
            st.columns.push(ColumnInfo { primary, nullable: !primary, name: c.name, type_name: c.type_name, ..Default::default() });
        }

        st.indexes.push(index_info(&table, true));
        for kind in ["GlobalSecondaryIndexes", "LocalSecondaryIndexes"] {
            st.indexes.extend(table[kind].as_array().into_iter().flatten().map(|i| index_info(i, false)));
        }

        st.ddl = serde_json::to_string_pretty(&table).ok();

        Ok(st)
    }

    async fn browse(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Output> {
        let sql = format!("SELECT * FROM {}{}", q(&obj.name), where_sql(req, st));
        let (items, _) = self.statement(&sql, req.offset as usize, req.limit as usize).await?;
        let cols: Vec<(String, String)> = st.columns.iter().map(|c| (c.name.clone(), c.type_name.clone())).collect();

        Ok(items_output(&items, &cols))
    }

    async fn count(&self, obj: &ObjRef, req: &Browse, _st: &Structure) -> Result<Option<u64>> {
        if !req.filters.is_empty() || !req.raw.trim().is_empty() {
            return Ok(None);
        }

        let mut total = 0;
        let mut start: Option<Value> = None;
        loop {
            let mut body = json!({ "TableName": obj.name, "Select": "COUNT" });
            if let Some(s) = &start {
                body["ExclusiveStartKey"] = s.clone();
            }

            let resp = self.call("Scan", body).await?;
            total += resp["Count"].as_u64().unwrap_or(0);
            start = resp.get("LastEvaluatedKey").cloned();
            if start.is_none() {
                break;
            }
        }

        Ok(Some(total))
    }

    async fn apply(&self, obj: &ObjRef, edits: &[Edit], st: &Structure) -> Result<u64> {
        let table = q(&obj.name);
        for e in edits {
            let sql = match e {
                Edit::Update { key, set } => {
                    let sets: Vec<String> = set
                        .iter()
                        .map(|(k, v)| match v {
                            None => format!("REMOVE {}", q(k)),
                            Some(_) => format!("SET {} = {}", q(k), literal(v, col_type(st, k))),
                        })
                        .collect();

                    format!("UPDATE {table} {} WHERE {}", sets.join(" "), pairs(key, st, " AND "))
                }
                Edit::Delete { key } => format!("DELETE FROM {table} WHERE {}", pairs(key, st, " AND ")),
                Edit::Insert { values } => {
                    let body: Vec<String> = values.iter().filter(|(_, v)| v.is_some()).map(|(k, v)| format!("'{}': {}", k.replace('\'', "''"), literal(v, col_type(st, k)))).collect();

                    format!("INSERT INTO {table} VALUE {{{}}}", body.join(", "))
                }
            };
            self.call("ExecuteStatement", json!({ "Statement": sql })).await?;
        }

        Ok(edits.len() as u64)
    }

    fn editable(&self, _obj: &ObjRef, st: &Structure) -> bool {
        !st.primary_key().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aws_example_signature() {
        let sts = "AWS4-HMAC-SHA256\n20150830T123600Z\n20150830/us-east-1/iam/aws4_request\nf536975d06c0309214f805bb90ccff089219ecd68b2577efef23edd43b7e1a59";
        let k_date = hmac(b"AWS4wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", "20150830");
        let k_region = hmac(&k_date, "us-east-1");
        let k_service = hmac(&k_region, "iam");
        let k_signing = hmac(&k_service, "aws4_request");
        assert_eq!(hex::encode(hmac(&k_signing, sts)), "5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7");
    }

    #[test]
    fn values() {
        assert_eq!(attr_text(&json!({"N": "12"})), Some("12".into()));
        assert_eq!(attr_text(&json!({"M": {"a": {"S": "x"}}})), Some("{\"a\":\"x\"}".into()));
        assert_eq!(literal(&Some("5".into()), "N"), "5");
        assert_eq!(literal(&Some("it's".into()), "S"), "'it''s'");
    }
}
