use std::time::Instant;

use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc, oid::ObjectId};
use mongodb::{Client, Database};

use crate::engine::{ConnConfig, Engine};
use crate::model::*;
use crate::value::relaxed_json;
use crate::{Batch, Driver, clean_error};

use super::ROW_CAP;

pub struct Mongo {
    client: Client,
    db: Database,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    let uri = match cfg.url.trim().is_empty() {
        false => cfg.url.trim().to_string(),
        true => build_uri(cfg),
    };
    let mut opts = mongodb::options::ClientOptions::parse(&uri).await?;
    opts.app_name = Some("Quarry".into());
    opts.server_selection_timeout = Some(std::time::Duration::from_secs(8));
    let default_db = opts.default_database.clone();
    let client = Client::with_options(opts)?;
    let name = match cfg.database.is_empty() {
        false => cfg.database.clone(),
        true => default_db.unwrap_or_else(|| "test".into()),
    };
    let db = client.database(&name);
    db.run_command(doc! { "ping": 1 }).await?;

    Ok(Box::new(Mongo { client, db }))
}

fn build_uri(cfg: &ConnConfig) -> String {
    let auth = match cfg.user.is_empty() {
        true => String::new(),
        false => format!("{}:{}@", enc(&cfg.user), enc(&cfg.password)),
    };
    let tls = match cfg.tls {
        true => "&tls=true&tlsAllowInvalidCertificates=true",
        false => "",
    };

    format!("mongodb://{auth}{}:{}/?directConnection=true{tls}", cfg.host, cfg.port)
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn type_of(b: &Bson) -> &'static str {
    match b {
        Bson::ObjectId(_) => "objectId",
        Bson::String(_) => "string",
        Bson::Int32(_) => "int",
        Bson::Int64(_) => "long",
        Bson::Double(_) => "double",
        Bson::Decimal128(_) => "decimal",
        Bson::Boolean(_) => "bool",
        Bson::DateTime(_) | Bson::Timestamp(_) => "date",
        Bson::Document(_) => "object",
        Bson::Array(_) => "array",
        Bson::Binary(_) => "binary",
        Bson::Null | Bson::Undefined => "null",
        _ => "mixed",
    }
}

fn cell(b: &Bson) -> Option<String> {
    match b {
        Bson::Null | Bson::Undefined => None,
        Bson::String(s) => Some(s.clone()),
        Bson::ObjectId(o) => Some(o.to_hex()),
        Bson::Int32(i) => Some(i.to_string()),
        Bson::Int64(i) => Some(i.to_string()),
        Bson::Double(d) => Some(d.to_string()),
        Bson::Boolean(v) => Some(v.to_string()),
        Bson::Decimal128(d) => Some(d.to_string()),
        Bson::DateTime(d) => Some(d.try_to_rfc3339_string().unwrap_or_else(|_| d.to_string())),
        Bson::Binary(bin) => Some(crate::value::hex(&bin.bytes)),
        other => Some(other.clone().into_relaxed_extjson().to_string()),
    }
}

pub fn docs_output(docs: &[Document]) -> Output {
    let mut cols: Vec<(String, &'static str)> = Vec::new();
    for d in docs {
        for (k, v) in d {
            add_column(&mut cols, k, v);
        }
    }

    let rows = docs.iter().map(|d| cols.iter().map(|(k, _)| d.get(k).and_then(cell)).collect()).collect();
    let columns = cols.into_iter().map(|(n, t)| Column::new(n, t)).collect();

    Output::rows_only(columns, rows)
}

fn add_column(cols: &mut Vec<(String, &'static str)>, k: &str, v: &Bson) {
    let t = type_of(v);
    match cols.iter_mut().find(|(n, _)| n == k) {
        Some(entry) if entry.1 == "null" => entry.1 = t,
        Some(entry) if entry.1 != t && t != "null" => entry.1 = "mixed",
        Some(_) => {}
        None => cols.push((k.to_string(), t)),
    }
}

fn parse_json(text: &str) -> Result<Bson> {
    let v: serde_json::Value = serde_json::from_str(&relaxed_json(text)).map_err(|e| anyhow!("bad JSON: {e}"))?;

    Bson::try_from(v).map_err(|e| anyhow!("{e}"))
}

fn parse_doc(text: &str) -> Result<Document> {
    if text.trim().is_empty() {
        return Ok(Document::new());
    }

    match parse_json(text)? {
        Bson::Document(d) => Ok(d),
        _ => bail!("expected an object"),
    }
}

pub fn typed(value: &Cell, type_name: &str) -> Bson {
    let v = match value {
        Some(v) => v.as_str(),
        None => return Bson::Null,
    };
    let parsed = match type_name {
        "objectId" => ObjectId::parse_str(v).ok().map(Bson::ObjectId),
        "int" => v.trim().parse::<i32>().ok().map(Bson::Int32),
        "long" => v.trim().parse::<i64>().ok().map(Bson::Int64),
        "double" | "decimal" => v.trim().parse::<f64>().ok().map(Bson::Double),
        "bool" => v.trim().parse::<bool>().ok().map(Bson::Boolean),
        "date" => mongodb::bson::DateTime::parse_rfc3339_str(v.trim()).ok().map(Bson::DateTime),
        "object" | "array" | "mixed" => parse_json(v).ok(),
        _ => None,
    };

    parsed.unwrap_or_else(|| Bson::String(v.to_string()))
}

fn regex(pattern: String) -> Bson {
    Bson::Document(doc! { "$regex": pattern, "$options": "i" })
}

fn escape(v: &str) -> String {
    v.chars().map(|c| match c.is_alphanumeric() || c == ' ' {
        true => c.to_string(),
        false => format!("\\{c}"),
    }).collect()
}

fn filter_doc(req: &Browse, st: &Structure) -> Result<Document> {
    let mut d = parse_doc(&req.raw)?;
    let type_of = |c: &str| st.columns.iter().find(|x| x.name == c).map(|x| x.type_name.clone()).unwrap_or_default();
    for f in &req.filters {
        let t = type_of(&f.column);
        let val = typed(&Some(f.value.clone()), &t);
        let cond = match f.op {
            Op::Eq => val,
            Op::Ne => Bson::Document(doc! { "$ne": val }),
            Op::Lt => Bson::Document(doc! { "$lt": val }),
            Op::Gt => Bson::Document(doc! { "$gt": val }),
            Op::Le => Bson::Document(doc! { "$lte": val }),
            Op::Ge => Bson::Document(doc! { "$gte": val }),
            Op::Contains => regex(escape(&f.value)),
            Op::NotContains => Bson::Document(doc! { "$not": { "$regex": escape(&f.value), "$options": "i" } }),
            Op::StartsWith => regex(format!("^{}", escape(&f.value))),
            Op::In => Bson::Document(doc! { "$in": f.value.split(',').map(|p| typed(&Some(p.trim().to_string()), &t)).collect::<Vec<_>>() }),
            Op::IsNull => Bson::Null,
            Op::NotNull => Bson::Document(doc! { "$ne": Bson::Null }),
        };
        d.insert(f.column.clone(), cond);
    }

    Ok(d)
}

fn sort_doc(req: &Browse) -> Document {
    let mut d = Document::new();
    for (c, asc) in &req.sort {
        let dir = match asc {
            true => 1,
            false => -1,
        };
        d.insert(c.clone(), dir);
    }

    d
}

struct Call {
    target: String,
    method: String,
    args: Vec<String>,
    chain: Vec<(String, Vec<String>)>,
}

fn matching(chars: &[char], open: usize) -> usize {
    let mut depth = 0;
    let mut quote: Option<char> = None;
    let mut i = open;
    while i < chars.len() {
        let c = chars[i];
        match (quote, c) {
            (Some(_), '\\') => i += 1,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }

        i += 1;
    }

    chars.len()
}

fn split_top(text: &str, sep: char) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if matches!(c, '(' | '[' | '{' | '"' | '\'') {
            i = skip_group(&chars, i);
            continue;
        }

        if c == sep {
            parts.push(chars[start..i].iter().collect::<String>());
            start = i + 1;
        }

        i += 1;
    }

    parts.push(chars[start..].iter().collect());
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

fn skip_group(chars: &[char], i: usize) -> usize {
    let c = chars[i];
    if c != '"' && c != '\'' {
        return matching(chars, i) + 1;
    }

    let mut j = i + 1;
    while j < chars.len() && chars[j] != c {
        if chars[j] == '\\' {
            j += 1;
        }

        j += 1;
    }

    j + 1
}

fn split_target(rest: &str) -> Result<(String, &str)> {
    let inner = match rest.strip_prefix("getCollection(") {
        Some(i) => i,
        None => {
            let open = rest.find('(').ok_or_else(|| anyhow!("missing ("))?;
            let dot = rest[..open].rfind('.').unwrap_or(0);

            return Ok((rest[..dot].to_string(), &rest[dot..]));
        }
    };
    let close = inner.find(')').ok_or_else(|| anyhow!("missing )"))?;
    let name = inner[..close].trim().trim_matches(|c| c == '"' || c == '\'' || c == '`');

    Ok((name.to_string(), &inner[close + 1..]))
}

fn parse_call(stmt: &str) -> Result<Call> {
    let rest = stmt.trim().strip_prefix("db.").ok_or_else(|| anyhow!("expected db.<collection>.<method>(...)"))?;
    let (target, rest) = split_target(rest)?;
    let chars: Vec<char> = rest.trim_start_matches('.').chars().collect();
    let open = chars.iter().position(|c| *c == '(').ok_or_else(|| anyhow!("missing ("))?;
    let method: String = chars[..open].iter().collect::<String>().trim().to_string();
    let close = matching(&chars, open);
    let args = split_top(&chars[open + 1..close.min(chars.len())].iter().collect::<String>(), ',');
    let mut call = Call { target, method, args, chain: Vec::new() };
    let mut i = close + 1;
    while i < chars.len() {
        let tail: String = chars[i..].iter().collect();
        let tail = tail.trim_start().trim_start_matches('.');
        let consumed = chars.len() - i - tail.chars().count();
        let open = match tail.find('(') {
            Some(o) => o,
            None => break,
        };
        let name = tail[..open].trim().to_string();
        let tchars: Vec<char> = tail.chars().collect();
        let open_c = tail[..open].chars().count();
        let close = matching(&tchars, open_c);
        call.chain.push((name, split_top(&tchars[open_c + 1..close.min(tchars.len())].iter().collect::<String>(), ',')));
        i += consumed + close + 1;
    }

    Ok(call)
}

pub fn statements(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in split_top(script, ';') {
        let lines: Vec<&str> = part.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        out.extend(split_lines(&lines.join("\n")));
    }

    out
}

pub fn writes(script: &str) -> bool {
    statements(script).iter().any(|stmt| statement_writes(stmt))
}

fn statement_writes(stmt: &str) -> bool {
    if stmt.trim_start().starts_with('{') {
        return parse_doc(stmt).is_ok_and(|d| command_writes(&d));
    }

    let call = match parse_call(stmt) {
        Ok(c) => c,
        Err(_) => return false,
    };
    let first = call.args.first().map(String::as_str).unwrap_or("");
    match (call.target.is_empty(), call.method.as_str()) {
        (true, "runCommand" | "adminCommand") => parse_doc(first).is_ok_and(|d| command_writes(&d)),
        (true, "createCollection") => true,
        (false, "aggregate") => parse_json(first).is_ok_and(|p| pipeline_writes(Some(&p))),
        (false, "insertOne" | "insertMany" | "updateOne" | "updateMany" | "replaceOne" | "deleteOne" | "deleteMany" | "drop" | "createIndex") => true,
        _ => false,
    }
}

fn command_writes(cmd: &Document) -> bool {
    let name = cmd.keys().next().map(|k| k.to_ascii_lowercase()).unwrap_or_default();
    match name.as_str() {
        "aggregate" => pipeline_writes(cmd.get("pipeline")),
        "ping" | "hello" | "ismaster" | "buildinfo" | "dbstats" | "collstats" | "serverstatus" | "listcollections" | "listindexes" | "listdatabases" | "count" | "distinct" | "find" | "connectionstatus" | "hostinfo" | "getparameter" | "explain" | "datasize" | "usersinfo" | "rolesinfo" => false,
        _ => true,
    }
}

fn pipeline_writes(pipeline: Option<&Bson>) -> bool {
    match pipeline {
        Some(Bson::Array(stages)) => stages.iter().filter_map(Bson::as_document).any(|s| s.contains_key("$out") || s.contains_key("$merge")),
        _ => false,
    }
}

fn split_lines(text: &str) -> Vec<String> {
    split_top(text, '\n')
}

impl Mongo {
    async fn collect(cursor: mongodb::Cursor<Document>) -> Result<(Vec<Document>, bool)> {
        let mut cursor = cursor;
        let mut docs = Vec::new();
        while let Some(d) = cursor.try_next().await? {
            if docs.len() >= ROW_CAP {
                return Ok((docs, true));
            }

            docs.push(d);
        }

        Ok((docs, false))
    }

    fn arg(call: &Call, i: usize) -> Result<Document> {
        parse_doc(call.args.get(i).map(String::as_str).unwrap_or(""))
    }

    fn chained(call: &Call, name: &str) -> Option<String> {
        call.chain.iter().find(|(n, _)| n == name).and_then(|(_, a)| a.first().cloned())
    }

    async fn find(&self, call: &Call) -> Result<Output> {
        let coll = self.db.collection::<Document>(&call.target);
        let mut find = coll.find(Self::arg(call, 0)?);
        if call.args.len() > 1 {
            find = find.projection(Self::arg(call, 1)?);
        }

        if let Some(s) = Self::chained(call, "sort") {
            find = find.sort(parse_doc(&s)?);
        }

        if let Some(n) = Self::chained(call, "skip").and_then(|n| n.parse().ok()) {
            find = find.skip(n);
        }

        let limit = Self::chained(call, "limit").and_then(|n| n.parse::<i64>().ok());
        let limit = match call.method.as_str() {
            "findOne" => Some(1),
            _ => limit,
        };
        if let Some(n) = limit {
            find = find.limit(n);
        }

        let (docs, truncated) = Self::collect(find.await?).await?;
        let mut out = docs_output(&docs);
        out.truncated = truncated;

        Ok(out)
    }

    async fn call(&self, stmt: &str) -> Result<Output> {
        let lower = stmt.trim().to_ascii_lowercase();
        if lower == "show dbs" || lower == "show databases" {
            let names = self.client.list_database_names().await?;

            return Ok(list_output("database", names));
        }

        if lower == "show collections" || lower.starts_with("db.getcollectionnames") {
            return Ok(list_output("collection", self.db.list_collection_names().await?));
        }

        if stmt.trim_start().starts_with('{') {
            let res = self.db.run_command(parse_doc(stmt)?).await?;

            return Ok(docs_output(&[res]));
        }

        let call = parse_call(stmt)?;
        if call.target.is_empty() {
            return self.db_call(&call).await;
        }

        self.coll_call(&call).await
    }

    async fn db_call(&self, call: &Call) -> Result<Output> {
        match call.method.as_str() {
            "runCommand" | "adminCommand" => {
                let res = self.db.run_command(Self::arg(call, 0)?).await?;

                Ok(docs_output(&[res]))
            }
            "createCollection" => {
                let name = call.args.first().map(|a| a.trim_matches(|c| c == '"' || c == '\'').to_string()).unwrap_or_default();
                self.db.create_collection(&name).await?;

                Ok(Output::message(format!("created {name}")))
            }
            "stats" => Ok(docs_output(&[self.db.run_command(doc! { "dbStats": 1 }).await?])),
            m => bail!("unsupported db method {m}"),
        }
    }

    async fn coll_call(&self, call: &Call) -> Result<Output> {
        let coll = self.db.collection::<Document>(&call.target);
        let affected = |n: u64| Output { affected: Some(n), ..Default::default() };
        match call.method.as_str() {
            "find" | "findOne" => self.find(call).await,
            "aggregate" => {
                let pipeline = match parse_json(call.args.first().map(String::as_str).unwrap_or("[]"))? {
                    Bson::Array(stages) => stages.into_iter().filter_map(|s| s.as_document().cloned()).collect::<Vec<_>>(),
                    _ => bail!("aggregate takes an array"),
                };
                let (docs, truncated) = Self::collect(coll.aggregate(pipeline).await?).await?;
                let mut out = docs_output(&docs);
                out.truncated = truncated;

                Ok(out)
            }
            "countDocuments" | "count" => Ok(list_output("count", vec![coll.count_documents(Self::arg(call, 0)?).await?.to_string()])),
            "estimatedDocumentCount" => Ok(list_output("count", vec![coll.estimated_document_count().await?.to_string()])),
            "distinct" => {
                let field = call.args.first().map(|a| a.trim_matches(|c| c == '"' || c == '\'').to_string()).unwrap_or_default();
                let vals = coll.distinct(&field, Self::arg(call, 1)?).await?;

                Ok(list_output(&field, vals.iter().filter_map(cell).collect()))
            }
            "insertOne" => {
                let res = coll.insert_one(Self::arg(call, 0)?).await?;

                Ok(Output::message(format!("inserted {}", cell(&res.inserted_id).unwrap_or_default())))
            }
            "insertMany" => {
                let docs = match parse_json(call.args.first().map(String::as_str).unwrap_or("[]"))? {
                    Bson::Array(items) => items.into_iter().filter_map(|s| s.as_document().cloned()).collect::<Vec<_>>(),
                    _ => bail!("insertMany takes an array"),
                };

                Ok(affected(coll.insert_many(docs).await?.inserted_ids.len() as u64))
            }
            "updateOne" => Ok(affected(coll.update_one(Self::arg(call, 0)?, Self::arg(call, 1)?).await?.modified_count)),
            "updateMany" => Ok(affected(coll.update_many(Self::arg(call, 0)?, Self::arg(call, 1)?).await?.modified_count)),
            "replaceOne" => Ok(affected(coll.replace_one(Self::arg(call, 0)?, Self::arg(call, 1)?).await?.modified_count)),
            "deleteOne" => Ok(affected(coll.delete_one(Self::arg(call, 0)?).await?.deleted_count)),
            "deleteMany" => Ok(affected(coll.delete_many(Self::arg(call, 0)?).await?.deleted_count)),
            "drop" => {
                coll.drop().await?;

                Ok(Output::message(format!("dropped {}", call.target)))
            }
            "createIndex" => {
                let model = mongodb::IndexModel::builder().keys(Self::arg(call, 0)?).build();
                let res = coll.create_index(model).await?;

                Ok(Output::message(format!("created index {}", res.index_name)))
            }
            "getIndexes" => {
                let models: Vec<mongodb::IndexModel> = coll.list_indexes().await?.try_collect().await?;
                let docs: Vec<Document> = models.iter().filter_map(|m| mongodb::bson::to_document(m).ok()).collect();

                Ok(docs_output(&docs))
            }
            m => bail!("unsupported method {m}"),
        }
    }

    async fn sample_columns(&self, name: &str) -> Result<Vec<(String, &'static str)>> {
        let coll = self.db.collection::<Document>(name);
        let (docs, _) = Self::collect(coll.find(doc! {}).limit(200).await?).await?;
        let mut cols: Vec<(String, &'static str)> = vec![("_id".into(), "null")];
        for d in &docs {
            for (k, v) in d {
                add_column(&mut cols, k, v);
            }
        }

        Ok(cols)
    }
}

fn list_output(col: &str, items: Vec<String>) -> Output {
    Output::rows_only(vec![Column::new(col, "string")], items.into_iter().map(|i| vec![Some(i)]).collect())
}

fn key_filter(key: &[(String, Cell)], st: &Structure) -> Document {
    let mut d = Document::new();
    for (k, v) in key {
        let t = st.columns.iter().find(|c| &c.name == k).map(|c| c.type_name.as_str()).unwrap_or("");
        d.insert(k.clone(), typed(v, t));
    }

    d
}

fn values_doc(values: &[(String, Cell)], st: &Structure) -> Document {
    key_filter(values, st)
}

#[async_trait]
impl Driver for Mongo {
    fn engine(&self) -> Engine {
        Engine::MongoDb
    }

    fn writes(&self, script: &str) -> bool {
        writes(script)
    }

    async fn run(&self, script: &str) -> Batch {
        let mut batch = Batch::default();
        for stmt in statements(script) {
            let t = Instant::now();
            match self.call(&stmt).await {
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

    async fn databases(&self) -> Result<Vec<String>> {
        Ok(self.client.list_database_names().await?)
    }

    async fn tree(&self) -> Result<Vec<SchemaNode>> {
        let specs: Vec<_> = self.db.list_collections().await?.try_collect().await?;
        let mut objects = Vec::new();
        for spec in specs {
            let kind = match spec.collection_type {
                mongodb::results::CollectionType::View => ObjKind::View,
                _ => ObjKind::Collection,
            };
            let count = match kind {
                ObjKind::Collection => self.db.collection::<Document>(&spec.name).estimated_document_count().await.ok(),
                _ => None,
            };
            objects.push(Obj { obj: ObjRef::new(None, &spec.name, kind), rows: count, detail: None });
        }

        objects.sort_by(|a, b| a.obj.name.cmp(&b.obj.name));

        Ok(vec![SchemaNode { name: self.db.name().to_string(), objects }])
    }

    async fn structure(&self, obj: &ObjRef) -> Result<Structure> {
        let cols = self.sample_columns(&obj.name).await?;
        let mut st = Structure::default();
        st.columns = cols
            .into_iter()
            .map(|(n, t)| ColumnInfo { primary: n == "_id", nullable: n != "_id", type_name: t.to_string(), name: n, ..Default::default() })
            .collect();
        let coll = self.db.collection::<Document>(&obj.name);
        if let Ok(cursor) = coll.list_indexes().await {
            let models: Vec<mongodb::IndexModel> = cursor.try_collect().await.unwrap_or_default();
            for m in models {
                let name = m.options.as_ref().and_then(|o| o.name.clone()).unwrap_or_default();
                let unique = m.options.as_ref().and_then(|o| o.unique).unwrap_or(false);
                st.indexes.push(IndexInfo { primary: name == "_id_", unique: unique || name == "_id_", columns: m.keys.keys().cloned().collect(), name, method: None, def: None });
            }
        }

        Ok(st)
    }

    async fn browse(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Output> {
        let coll = self.db.collection::<Document>(&obj.name);
        let cursor = coll.find(filter_doc(req, st)?).sort(sort_doc(req)).skip(req.offset).limit(req.limit as i64).await?;
        let (docs, _) = Self::collect(cursor).await?;
        let mut out = docs_output(&docs);
        for c in st.columns.iter().rev() {
            if out.col(&c.name).is_none() {
                continue;
            }

            let idx = out.col(&c.name).unwrap_or(0);
            out.columns[idx].type_name = c.type_name.clone();
        }

        Ok(out)
    }

    async fn count(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Option<u64>> {
        let coll = self.db.collection::<Document>(&obj.name);

        Ok(Some(coll.count_documents(filter_doc(req, st)?).await?))
    }

    async fn apply(&self, obj: &ObjRef, edits: &[Edit], st: &Structure) -> Result<u64> {
        let coll = self.db.collection::<Document>(&obj.name);
        let mut n = 0;
        for e in edits {
            n += match e {
                Edit::Update { key, set } => coll.update_one(key_filter(key, st), doc! { "$set": values_doc(set, st) }).await?.modified_count,
                Edit::Delete { key } => coll.delete_one(key_filter(key, st)).await?.deleted_count,
                Edit::Insert { values } => {
                    let mut d = values_doc(values, st);
                    if d.get("_id").is_some_and(|v| *v == Bson::Null) {
                        d.remove("_id");
                    }

                    coll.insert_one(d).await.map(|_| 1)?
                }
            };
        }

        Ok(n)
    }

    fn editable(&self, obj: &ObjRef, _st: &Structure) -> bool {
        obj.kind == ObjKind::Collection
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_calls() {
        let c = parse_call("db.users.find({age: {$gt: 3}}, {name: 1}).sort({age: -1}).limit(5)").unwrap();
        assert_eq!(c.target, "users");
        assert_eq!(c.method, "find");
        assert_eq!(c.args.len(), 2);
        assert_eq!(c.chain[0], ("sort".to_string(), vec!["{age: -1}".to_string()]));
        assert_eq!(c.chain[1], ("limit".to_string(), vec!["5".to_string()]));
        let g = parse_call("db.getCollection('a.b').countDocuments()").unwrap();
        assert_eq!(g.target, "a.b");
        assert_eq!(statements("db.a.find()\ndb.b.insertOne({\n x: 1\n})").len(), 2);
    }

    #[test]
    fn read_only_catches_writes() {
        assert!(writes("db.users.find()\ndb.users.deleteMany({})"));
        assert!(writes("db.users.drop()"));
        assert!(writes("db.getCollection('a.b').updateOne({x: 1}, {$set: {x: 2}})"));
        assert!(writes("db.createCollection('logs')"));
        assert!(writes("db.users.aggregate([{$match: {}}, {$out: 'copy'}])"));
        assert!(writes("db.runCommand({dropDatabase: 1})"));
        assert!(writes("{delete: 'users', deletes: [{q: {}, limit: 0}]}"));
        assert!(!writes("db.users.find({name: 'drop'}).sort({age: -1}); db.users.countDocuments()"));
        assert!(!writes("db.users.aggregate([{$match: {a: '$out'}}])"));
        assert!(!writes("show collections\ndb.stats()\ndb.runCommand({ping: 1})\n{listCollections: 1}"));
    }
}
