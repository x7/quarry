use std::time::Instant;

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::Method;
use serde_json::{Map, Value, json};

use crate::engine::{ConnConfig, Engine};
use crate::model::*;
use crate::value::json_text;
use crate::{Batch, Driver, clean_error};

use super::{ROW_CAP, http_client};

pub struct Elastic {
    http: reqwest::Client,
    base: String,
    user: String,
    password: String,
    token: String,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    let es = Elastic { http: http_client()?, base: cfg.http_base(9200), user: cfg.user.clone(), password: cfg.password.clone(), token: cfg.token.clone() };
    es.req(Method::GET, "/", None).await?;

    Ok(Box::new(es))
}

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "DELETE", "HEAD"];

fn hits_output(resp: &Value, columns: &[String]) -> Output {
    let hits = resp["hits"]["hits"].as_array().cloned().unwrap_or_default();
    let mut cols: Vec<String> = columns.to_vec();
    if cols.is_empty() {
        cols.push("_id".into());
    }

    for h in &hits {
        for k in h["_source"].as_object().into_iter().flat_map(|o| o.keys()) {
            if !cols.contains(k) {
                cols.push(k.clone());
            }
        }
    }

    let rows = hits
        .iter()
        .map(|h| cols.iter().map(|c| match c.as_str() {
            "_id" => json_text(&h["_id"]),
            _ => json_text(&h["_source"][c]),
        }).collect())
        .collect();

    Output::rows_only(cols.iter().map(|c| Column::new(c, "keyword")).collect(), rows)
}

fn objects_output(items: &[Value]) -> Output {
    let mut cols: Vec<String> = Vec::new();
    for it in items {
        for k in it.as_object().into_iter().flat_map(|o| o.keys()) {
            if !cols.contains(k) {
                cols.push(k.clone());
            }
        }
    }

    let rows = items.iter().map(|it| cols.iter().map(|c| json_text(&it[c])).collect()).collect();

    Output::rows_only(cols.iter().map(|c| Column::new(c, "keyword")).collect(), rows)
}

fn response_output(resp: Value) -> Output {
    if resp["hits"]["hits"].is_array() {
        return hits_output(&resp, &[]);
    }

    if let Some(items) = resp.as_array().filter(|a| a.iter().all(Value::is_object)) {
        return objects_output(items);
    }

    let pretty = serde_json::to_string_pretty(&resp).unwrap_or_default();

    Output::rows_only(vec![Column::new("response", "object")], vec![vec![Some(pretty)]])
}

fn typed(v: &Cell, t: &str) -> Value {
    let text = match v {
        Some(t) => t,
        None => return Value::Null,
    };
    let parsed = match t {
        "long" | "integer" | "short" | "byte" | "unsigned_long" => text.trim().parse::<i64>().ok().map(Value::from),
        "double" | "float" | "half_float" | "scaled_float" => text.trim().parse::<f64>().ok().map(Value::from),
        "boolean" => text.trim().parse::<bool>().ok().map(Value::from),
        "object" | "nested" | "flattened" => serde_json::from_str(text).ok(),
        _ => None,
    };

    parsed.unwrap_or_else(|| Value::String(text.clone()))
}

fn field_type<'a>(st: &'a Structure, name: &str) -> &'a str {
    st.columns.iter().find(|c| c.name == name).map(|c| c.type_name.as_str()).unwrap_or("keyword")
}

fn clause(f: &Filter, t: &str) -> (bool, Value) {
    let col = f.column.as_str();
    let v = typed(&Some(f.value.clone()), t);
    let exact = match t {
        "text" | "match_only_text" => json!({ "match_phrase": { col: f.value } }),
        _ => json!({ "term": { col: v } }),
    };
    let range = |op: &str| json!({ "range": { col: { op: v } } });

    match f.op {
        Op::Eq => (true, exact),
        Op::Ne => (false, exact),
        Op::Lt => (true, range("lt")),
        Op::Gt => (true, range("gt")),
        Op::Le => (true, range("lte")),
        Op::Ge => (true, range("gte")),
        Op::Contains if t == "text" => (true, json!({ "match": { col: f.value } })),
        Op::Contains => (true, json!({ "wildcard": { col: { "value": format!("*{}*", f.value), "case_insensitive": true } } })),
        Op::NotContains => (false, json!({ "wildcard": { col: { "value": format!("*{}*", f.value), "case_insensitive": true } } })),
        Op::StartsWith => (true, json!({ "prefix": { col: { "value": f.value, "case_insensitive": true } } })),
        Op::In => (true, json!({ "terms": { col: f.value.split(',').map(|p| typed(&Some(p.trim().to_string()), t)).collect::<Vec<_>>() } })),
        Op::IsNull => (false, json!({ "exists": { "field": col } })),
        Op::NotNull => (true, json!({ "exists": { "field": col } })),
    }
}

fn query(req: &Browse, st: &Structure) -> Value {
    let mut must = Vec::new();
    let mut not = Vec::new();
    for f in req.filters.iter().filter(|f| f.column != "_id") {
        let (positive, c) = clause(f, field_type(st, &f.column));
        match positive {
            true => must.push(c),
            false => not.push(c),
        }
    }

    for f in req.filters.iter().filter(|f| f.column == "_id") {
        must.push(json!({ "ids": { "values": f.value.split(',').map(str::trim).collect::<Vec<_>>() } }));
    }

    if !req.raw.trim().is_empty() {
        must.push(json!({ "query_string": { "query": req.raw.trim() } }));
    }

    json!({ "bool": { "filter": must, "must_not": not } })
}

impl Elastic {
    async fn req(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let url = format!("{}/{}", self.base, path.trim_start_matches('/'));
        let mut r = self.http.request(method, url);
        if !self.token.is_empty() {
            r = r.header("Authorization", format!("ApiKey {}", self.token));
        }

        if self.token.is_empty() && !self.user.is_empty() {
            r = r.basic_auth(&self.user, Some(&self.password));
        }

        if let Some(b) = body {
            r = r.json(&b);
        }

        let resp = r.send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::String(text.clone()));
        if !status.is_success() {
            let reason = v["error"]["root_cause"][0]["reason"].as_str().or(v["error"]["reason"].as_str()).map(str::to_string);
            bail!("{} {}", status.as_u16(), reason.unwrap_or(text));
        }

        Ok(v)
    }

    async fn console(&self, request: &str) -> Result<Output> {
        let (head, body) = request.split_once('\n').unwrap_or((request, ""));
        let mut parts = head.split_whitespace();
        let method = parts.next().unwrap_or("GET").to_ascii_uppercase();
        let path = parts.next().unwrap_or("/");
        let body = match body.trim().is_empty() {
            true => None,
            false => Some(serde_json::from_str::<Value>(&crate::value::relaxed_json(body.trim()))?),
        };
        let resp = self.req(Method::from_bytes(method.as_bytes())?, path, body).await?;

        Ok(response_output(resp))
    }

    async fn sql(&self, stmt: &str) -> Result<Output> {
        let resp = self.req(Method::POST, "/_sql?format=json", Some(json!({ "query": stmt, "fetch_size": 1000 }))).await?;
        let cols = resp["columns"].as_array().cloned().unwrap_or_default();
        let columns = cols.iter().map(|c| Column::new(c["name"].as_str().unwrap_or(""), c["type"].as_str().unwrap_or(""))).collect();
        let rows = resp["rows"].as_array().into_iter().flatten().take(ROW_CAP).map(|r| r.as_array().into_iter().flatten().map(json_text).collect()).collect();

        Ok(Output::rows_only(columns, rows))
    }

    async fn one(&self, stmt: &str) -> Result<Output> {
        let word = stmt.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        match METHODS.contains(&word.as_str()) {
            true => self.console(stmt).await,
            false => self.sql(stmt).await,
        }
    }

    fn properties(mapping: &Value) -> Vec<(String, String)> {
        let props = mapping["mappings"]["properties"].as_object().cloned().unwrap_or_default();

        props.iter().map(|(k, v)| (k.clone(), v["type"].as_str().unwrap_or("object").to_string())).collect()
    }
}

fn doc_path(index: &str, api: &str, id: &str) -> Result<String> {
    if id == "." || id == ".." {
        bail!("a document with the _id \"{id}\" can't be edited here");
    }

    let mut path = format!("/{index}/{api}/");
    for b in id.bytes() {
        match b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            true => path.push(b as char),
            false => path.push_str(&format!("%{b:02X}")),
        }
    }

    path.push_str("?refresh=true");

    Ok(path)
}

fn sort_page_by_id(out: &mut Output, asc: bool) {
    let i = match out.col("_id") {
        Some(i) => i,
        None => return,
    };
    out.rows.sort_by(|a, b| {
        let ord = match (a[i].as_deref().and_then(|v| v.parse::<f64>().ok()), b[i].as_deref().and_then(|v| v.parse::<f64>().ok())) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            _ => a[i].cmp(&b[i]),
        };
        match asc {
            true => ord,
            false => ord.reverse(),
        }
    });
}

fn console_requests(script: &str) -> Vec<String> {
    let mut reqs: Vec<String> = Vec::new();
    for line in script.lines() {
        let word = line.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        if METHODS.contains(&word.as_str()) || reqs.is_empty() {
            reqs.push(line.to_string());
            continue;
        }

        if let Some(last) = reqs.last_mut() {
            last.push('\n');
            last.push_str(line);
        }
    }

    reqs.into_iter().filter(|r| !r.trim().is_empty() && !r.trim_start().starts_with('#')).collect()
}

pub fn statements(script: &str) -> Vec<String> {
    let word = script.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
    if METHODS.contains(&word.as_str()) {
        return console_requests(script);
    }

    crate::sql::split_statements(script, false, false).into_iter().map(|(s, e)| script[s..e].to_string()).collect()
}

const READS: [&str; 19] = [
    "_search", "_msearch", "_async_search", "_search_shards", "_knn_search", "_count", "_mget", "_explain", "_validate", "_analyze", "_field_caps", "_terms_enum",
    "_termvectors", "_mtermvectors", "_rank_eval", "_eql", "_graph", "_mvt", "_pit",
];
const ROOT_READS: [&str; 3] = ["_sql", "_query", "_render"];

pub fn writes(script: &str) -> bool {
    statements(script).iter().any(|stmt| statement_writes(stmt))
}

fn statement_writes(stmt: &str) -> bool {
    let mut parts = stmt.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    match method.as_str() {
        "GET" | "HEAD" => false,
        "POST" => !post_reads(parts.next().unwrap_or("/")),
        m if METHODS.contains(&m) => true,
        _ => crate::sql::is_write(stmt),
    }
}

fn post_reads(path: &str) -> bool {
    let url = match reqwest::Url::parse(&format!("http://es/{}", path.trim_start_matches('/'))) {
        Ok(u) => u,
        Err(_) => return false,
    };
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();

    match segments.as_slice() {
        ["_cluster", "allocation", "explain"] | ["_scripts", "painless", "_execute"] | ["_ingest", .., "_simulate"] | ["_plugins", "_ppl", ..] => true,
        ["_all", api, ..] => READS.contains(api),
        [api, ..] if api.starts_with('_') => READS.contains(api) || ROOT_READS.contains(api),
        [_, api, ..] => READS.contains(api),
        _ => false,
    }
}

#[async_trait]
impl Driver for Elastic {
    fn engine(&self) -> Engine {
        Engine::Elasticsearch
    }

    fn writes(&self, script: &str) -> bool {
        writes(script)
    }

    async fn run(&self, script: &str) -> Batch {
        let mut batch = Batch::default();
        for stmt in statements(script) {
            let t = Instant::now();
            match self.one(&stmt).await {
                Ok(mut out) => {
                    out.statement = stmt;
                    out.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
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
        let resp = self.req(Method::GET, "/_cat/indices?format=json&h=index,docs.count,health&s=index", None).await?;
        let objects = resp
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| !i["index"].as_str().unwrap_or(".").starts_with('.'))
            .map(|i| Obj {
                obj: ObjRef::new(None, i["index"].as_str().unwrap_or(""), ObjKind::Index),
                rows: i["docs.count"].as_str().and_then(|n| n.parse().ok()),
                detail: i["health"].as_str().map(str::to_string),
            })
            .collect();

        Ok(vec![SchemaNode { name: "indices".into(), objects }])
    }

    async fn structure(&self, obj: &ObjRef) -> Result<Structure> {
        let resp = self.req(Method::GET, &format!("/{}/_mapping", obj.name), None).await?;
        let mapping = resp.as_object().and_then(|m| m.values().next().cloned()).unwrap_or(Value::Null);
        let mut st = Structure::default();
        st.columns.push(ColumnInfo { name: "_id".into(), type_name: "keyword".into(), primary: true, ..Default::default() });
        for (name, t) in Self::properties(&mapping) {
            st.columns.push(ColumnInfo { name, type_name: t, nullable: true, ..Default::default() });
        }

        st.ddl = serde_json::to_string_pretty(&mapping).ok();

        Ok(st)
    }

    async fn browse(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Output> {
        let sort: Vec<Value> = req
            .sort
            .iter()
            .filter(|(c, _)| c != "_id")
            .map(|(c, asc)| {
                let dir = match asc {
                    true => "asc",
                    false => "desc",
                };
                let field = match field_type(st, c) {
                    "text" => format!("{c}.keyword"),
                    _ => c.clone(),
                };

                json!({ field: { "order": dir, "unmapped_type": "keyword" } })
            })
            .collect();
        let body = json!({ "from": req.offset, "size": req.limit, "sort": sort, "query": query(req, st), "track_total_hits": false });
        let resp = self.req(Method::POST, &format!("/{}/_search", obj.name), Some(body)).await?;
        let cols: Vec<String> = st.columns.iter().map(|c| c.name.clone()).collect();
        let mut out = hits_output(&resp, &cols);
        for c in out.columns.iter_mut() {
            *c = Column::new(c.name.clone(), field_type(st, &c.name));
        }

        if let Some((_, asc)) = req.sort.iter().find(|(c, _)| c == "_id") {
            sort_page_by_id(&mut out, *asc);
        }

        Ok(out)
    }

    async fn count(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Option<u64>> {
        let resp = self.req(Method::POST, &format!("/{}/_count", obj.name), Some(json!({ "query": query(req, st) }))).await?;

        Ok(resp["count"].as_u64())
    }

    async fn apply(&self, obj: &ObjRef, edits: &[Edit], st: &Structure) -> Result<u64> {
        let doc = |items: &[(String, Cell)]| -> Value {
            let mut m = Map::new();
            for (k, v) in items.iter().filter(|(k, _)| k != "_id") {
                m.insert(k.clone(), typed(v, field_type(st, k)));
            }

            Value::Object(m)
        };
        let id_of = |key: &[(String, Cell)]| key.iter().find(|(k, _)| k == "_id").and_then(|(_, v)| v.clone()).unwrap_or_default();
        for e in edits {
            match e {
                Edit::Update { key, set } => self.req(Method::POST, &doc_path(&obj.name, "_update", &id_of(key))?, Some(json!({ "doc": doc(set) }))).await?,
                Edit::Delete { key } => self.req(Method::DELETE, &doc_path(&obj.name, "_doc", &id_of(key))?, None).await?,
                Edit::Insert { values } => {
                    let id = id_of(values);
                    let path = match id.is_empty() {
                        true => format!("/{}/_doc?refresh=true", obj.name),
                        false => doc_path(&obj.name, "_doc", &id)?,
                    };
                    self.req(Method::POST, &path, Some(doc(values))).await?
                }
            };
        }

        Ok(edits.len() as u64)
    }

    fn editable(&self, _obj: &ObjRef, _st: &Structure) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    async fn request_line(edit: Edit) -> Option<String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let es = Elastic {
            http: http_client().unwrap(),
            base: format!("http://{}", listener.local_addr().unwrap()),
            user: String::new(),
            password: String::new(),
            token: String::new(),
        };
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();

            String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string()
        });
        let done = es.apply(&ObjRef::new(None, "users", ObjKind::Index), &[edit], &Structure::default()).await;
        if done.is_err() {
            server.abort();
        }

        server.await.ok()
    }

    #[tokio::test]
    async fn edits_reach_the_right_document() {
        let id = |v: &str| vec![("_id".to_string(), Some(v.to_string()))];
        let set = vec![("name".to_string(), Some("zoe".to_string()))];
        let delete = |v: &str| request_line(Edit::Delete { key: id(v) });

        assert_eq!(delete("user#7").await.unwrap(), "DELETE /users/_doc/user%237?refresh=true HTTP/1.1");
        assert_eq!(delete("a?b").await.unwrap(), "DELETE /users/_doc/a%3Fb?refresh=true HTTP/1.1");
        assert_eq!(delete("x/../../orders").await.unwrap(), "DELETE /users/_doc/x%2F..%2F..%2Forders?refresh=true HTTP/1.1");
        assert_eq!(delete("50% é").await.unwrap(), "DELETE /users/_doc/50%25%20%C3%A9?refresh=true HTTP/1.1");
        assert_eq!(delete("aZ_9-x.y~").await.unwrap(), "DELETE /users/_doc/aZ_9-x.y~?refresh=true HTTP/1.1");
        assert_eq!(delete("..").await, None);
        assert_eq!(delete(".").await, None);

        let update = Edit::Update { key: id("user#7"), set };
        assert_eq!(request_line(update).await.unwrap(), "POST /users/_update/user%237?refresh=true HTTP/1.1");

        let insert = Edit::Insert { values: id("https://a.b/c?d=1") };
        assert_eq!(request_line(insert).await.unwrap(), "POST /users/_doc/https%3A%2F%2Fa.b%2Fc%3Fd%3D1?refresh=true HTTP/1.1");
    }

    #[test]
    fn read_only_catches_writes() {
        assert!(writes("POST /users/_delete_by_query\n{\"query\": {\"match_all\": {}}}"));
        assert!(writes("post users/_doc\n{\"name\": \"a\"}"));
        assert!(writes("PUT /users"));
        assert!(writes("GET /_search\n\nPOST /users/_update/1?refresh=true\n{\"doc\": {}}"));
        assert!(writes("select 1; DELETE /users"));
        assert!(writes("POST /_bulk"));
        assert!(writes("POST /_all/_delete_by_query"));
        assert!(writes("POST /users/_doc/_search"));
        assert!(writes("POST /_search/../users/_delete_by_query"));
        assert!(writes("POST /users/_close?x=/_search"));
        assert!(writes("POST /_aliases"));
        assert!(writes("POST /_reindex"));
        assert!(!writes("GET /users/_search\n{\"query\": {\"match\": {\"name\": \"DELETE\"}}}\nHEAD /users"));
        assert!(!writes("POST /users/_search?size=5\n{\"query\": {\"match_all\": {}}}"));
        assert!(!writes("POST _search/scroll\n{\"scroll_id\": \"x\"}\nPOST /_all/_count\nPOST /a,b*/_validate/query"));
        assert!(!writes("POST /_sql?format=txt\n{\"query\": \"select 1\"}\nPOST /_ingest/pipeline/p/_simulate\nPOST /_analyze"));
        assert!(!writes("select * from users where name = 'delete'"));
    }
}
