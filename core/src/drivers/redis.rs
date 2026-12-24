use std::time::Instant;

use anyhow::{Result, bail};
use async_trait::async_trait;
use redis::Value;
use redis::aio::MultiplexedConnection;

use crate::engine::{ConnConfig, Engine};
use crate::model::*;
use crate::{Batch, Driver, clean_error};

pub struct Redis {
    conn: MultiplexedConnection,
    db: u32,
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    let scheme = match cfg.tls {
        true => "rediss",
        false => "redis",
    };
    let db: u32 = cfg.database.trim_start_matches("db").parse().unwrap_or(0);
    let auth = match (cfg.user.is_empty(), cfg.password.is_empty()) {
        (_, true) => String::new(),
        (true, false) => format!(":{}@", urlenc(&cfg.password)),
        (false, false) => format!("{}:{}@", urlenc(&cfg.user), urlenc(&cfg.password)),
    };
    let insecure = match cfg.tls {
        true => "#insecure",
        false => "",
    };
    let url = format!("{scheme}://{auth}{}:{}/{db}{insecure}", cfg.host, cfg.port);
    let client = redis::Client::open(url)?;
    let conn = tokio::time::timeout(std::time::Duration::from_secs(10), client.get_multiplexed_async_connection()).await??;

    Ok(Box::new(Redis { conn, db }))
}

fn urlenc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn split_args(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), '\\') => cur.push(chars.next().unwrap_or('\\')),
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    args.push(std::mem::take(&mut cur));
                }

                started = false;
            }
            (None, c) => {
                cur.push(c);
                started = true;
            }
        }
    }

    if started {
        args.push(cur);
    }

    args
}

fn lines(script: &str) -> impl Iterator<Item = &str> {
    script.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
}

const READS: &[&str] = &[
    "GET", "MGET", "GETRANGE", "SUBSTR", "STRLEN", "LCS", "GETBIT", "BITCOUNT", "BITPOS", "BITFIELD_RO", "PFCOUNT", "DIGEST",
    "HGET", "HMGET", "HGETALL", "HKEYS", "HVALS", "HLEN", "HEXISTS", "HSTRLEN", "HRANDFIELD", "HSCAN", "HTTL", "HPTTL", "HEXPIRETIME", "HPEXPIRETIME",
    "LINDEX", "LLEN", "LPOS", "LRANGE",
    "SCARD", "SDIFF", "SINTER", "SINTERCARD", "SISMEMBER", "SMEMBERS", "SMISMEMBER", "SRANDMEMBER", "SSCAN", "SUNION",
    "ZCARD", "ZCOUNT", "ZDIFF", "ZINTER", "ZINTERCARD", "ZLEXCOUNT", "ZMSCORE", "ZRANDMEMBER", "ZRANGE", "ZRANGEBYLEX", "ZRANGEBYSCORE", "ZRANK", "ZREVRANGE", "ZREVRANGEBYLEX", "ZREVRANGEBYSCORE", "ZREVRANK", "ZSCAN", "ZSCORE", "ZUNION",
    "XLEN", "XPENDING", "XRANGE", "XREAD", "XREVRANGE", "XINFO",
    "GEODIST", "GEOHASH", "GEOPOS", "GEORADIUS_RO", "GEORADIUSBYMEMBER_RO", "GEOSEARCH",
    "KEYS", "SCAN", "EXISTS", "TYPE", "TTL", "PTTL", "EXPIRETIME", "PEXPIRETIME", "OBJECT", "DUMP", "RANDOMKEY", "DBSIZE", "SORT_RO", "TOUCH",
    "EVAL_RO", "EVALSHA_RO", "FCALL_RO", "MULTI", "EXEC", "DISCARD", "WATCH", "UNWATCH",
    "PING", "ECHO", "TIME", "INFO", "ROLE", "LASTSAVE", "LOLWUT", "COMMAND", "SELECT", "AUTH", "HELLO", "QUIT", "WAIT", "READONLY",
    "PUBSUB", "SUBSCRIBE", "UNSUBSCRIBE", "PSUBSCRIBE", "PUNSUBSCRIBE", "SSUBSCRIBE", "SUNSUBSCRIBE", "MONITOR",
    "JSON.GET", "JSON.MGET", "JSON.TYPE", "JSON.ARRINDEX", "JSON.ARRLEN", "JSON.OBJKEYS", "JSON.OBJLEN", "JSON.STRLEN", "JSON.RESP",
    "FT.SEARCH", "FT.AGGREGATE", "FT.HYBRID", "FT.CURSOR", "FT.INFO", "FT._LIST", "FT.EXPLAIN", "FT.EXPLAINCLI", "FT.PROFILE", "FT.SPELLCHECK", "FT.TAGVALS", "FT.DICTDUMP", "FT.SYNDUMP", "FT.SUGGET", "FT.SUGLEN",
    "TS.GET", "TS.MGET", "TS.RANGE", "TS.REVRANGE", "TS.MRANGE", "TS.MREVRANGE", "TS.INFO", "TS.QUERYINDEX",
    "BF.EXISTS", "BF.MEXISTS", "BF.CARD", "BF.INFO", "CF.EXISTS", "CF.MEXISTS", "CF.COUNT", "CF.INFO", "CMS.QUERY", "CMS.INFO", "TOPK.QUERY", "TOPK.COUNT", "TOPK.LIST", "TOPK.INFO",
    "TDIGEST.QUANTILE", "TDIGEST.CDF", "TDIGEST.RANK", "TDIGEST.REVRANK", "TDIGEST.BYRANK", "TDIGEST.BYREVRANK", "TDIGEST.MIN", "TDIGEST.MAX", "TDIGEST.TRIMMED_MEAN", "TDIGEST.INFO",
    "VSIM", "VCARD", "VDIM", "VEMB", "VGETATTR", "VINFO", "VISMEMBER", "VLINKS", "VRANDMEMBER", "VRANGE",
];

pub fn writes(script: &str) -> bool {
    lines(script).any(|l| command_writes(&split_args(l)))
}

fn command_writes(args: &[String]) -> bool {
    let args: Vec<String> = args.iter().map(|a| a.to_ascii_uppercase()).collect();
    let name = args.first().map(String::as_str).unwrap_or("");
    let sub = args.get(1).map(String::as_str).unwrap_or("");
    let option = |words: &[&str]| args.iter().skip(2).any(|a| words.contains(&a.as_str()));

    match (name, sub) {
        ("SORT", _) => option(&["STORE"]),
        ("GEORADIUS" | "GEORADIUSBYMEMBER", _) => option(&["STORE", "STOREDIST"]),
        ("BITFIELD", _) => option(&["SET", "INCRBY"]),
        ("ACL" | "CLIENT" | "CLUSTER" | "CONFIG" | "FUNCTION" | "LATENCY" | "MEMORY" | "MODULE" | "SCRIPT" | "SLOWLOG", "HELP") => false,
        ("ACL", "LOG") => option(&["RESET"]),
        ("ACL", "WHOAMI" | "LIST" | "USERS" | "GETUSER" | "CAT" | "DRYRUN" | "GENPASS") => false,
        ("CLIENT", "LIST" | "INFO" | "ID" | "GETNAME" | "SETNAME" | "GETREDIR" | "TRACKINGINFO") => false,
        ("CLUSTER", "INFO" | "NODES" | "SLOTS" | "SHARDS" | "LINKS" | "MYID" | "MYSHARDID" | "KEYSLOT" | "COUNTKEYSINSLOT" | "GETKEYSINSLOT" | "REPLICAS" | "SLAVES" | "COUNT-FAILURE-REPORTS") => false,
        ("CONFIG", "GET") => false,
        ("FUNCTION", "LIST" | "DUMP" | "STATS") => false,
        ("LATENCY", "LATEST" | "HISTORY" | "HISTOGRAM" | "GRAPH" | "DOCTOR") => false,
        ("MEMORY", "USAGE" | "STATS" | "DOCTOR" | "MALLOC-STATS") => false,
        ("MODULE", "LIST") => false,
        ("SCRIPT", "EXISTS") => false,
        ("SLOWLOG", "GET" | "LEN") => false,
        _ => !READS.contains(&name),
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Nil => None,
        Value::Int(i) => Some(i.to_string()),
        Value::BulkString(b) => Some(crate::value::text_or_hex(b)),
        Value::SimpleString(s) => Some(s.clone()),
        Value::Okay => Some("OK".into()),
        Value::Double(d) => Some(d.to_string()),
        Value::Boolean(b) => Some(b.to_string()),
        Value::VerbatimString { text, .. } => Some(text.clone()),
        Value::ServerError(e) => Some(format!("{e:?}")),
        Value::Attribute { data, .. } => text(data),
        Value::Array(items) | Value::Set(items) | Value::Push { data: items, .. } => {
            let parts: Vec<String> = items.iter().map(|i| text(i).unwrap_or_else(|| "(nil)".into())).collect();

            Some(format!("[{}]", parts.join(", ")))
        }
        Value::Map(pairs) => {
            let parts: Vec<String> = pairs.iter().map(|(k, v)| format!("{}: {}", text(k).unwrap_or_default(), text(v).unwrap_or_default())).collect();

            Some(format!("{{{}}}", parts.join(", ")))
        }
        other => Some(format!("{other:?}")),
    }
}

fn pairs_output(items: &[Value], a: &str, b: &str) -> Output {
    let rows = items.chunks(2).map(|p| vec![text(&p[0]), p.get(1).and_then(text)]).collect();

    Output::rows_only(vec![Column::new(a, "text"), Column::new(b, "text")], rows)
}

fn to_output(cmd: &str, v: Value) -> Output {
    let upper = cmd.to_ascii_uppercase();
    match v {
        Value::Map(pairs) => {
            let rows = pairs.iter().map(|(k, v)| vec![text(k), text(v)]).collect();

            Output::rows_only(vec![Column::new("field", "text"), Column::new("value", "text")], rows)
        }
        Value::Array(items) if matches!(upper.as_str(), "HGETALL" | "CONFIG") => pairs_output(&items, "field", "value"),
        Value::Array(items) if upper.starts_with('Z') && items.len() % 2 == 0 && cmd.to_ascii_uppercase().contains("RANGE") => pairs_output(&items, "member", "score"),
        Value::Array(items) | Value::Set(items) => {
            let rows = items.iter().enumerate().map(|(i, v)| vec![Some(i.to_string()), text(v)]).collect();

            Output::rows_only(vec![Column::new("#", "int"), Column::new("value", "text")], rows)
        }
        Value::BulkString(b) if upper == "INFO" => {
            let body = String::from_utf8_lossy(&b).into_owned();
            let rows = body.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| vec![Some(k.to_string()), Some(v.trim().to_string())]).collect();

            Output::rows_only(vec![Column::new("key", "text"), Column::new("value", "text")], rows)
        }
        Value::Nil => Output::message("(nil)"),
        other => Output::rows_only(vec![Column::new("result", "text")], vec![vec![text(&other)]]),
    }
}

const KEY_COLUMNS: [(&str, &str); 5] = [("key", "text"), ("type", "text"), ("ttl", "int"), ("size", "int"), ("value", "text")];

impl Redis {
    async fn cmd(&self, args: &[String]) -> Result<Value> {
        let mut conn = self.conn.clone();
        let mut c = redis::cmd(&args[0]);
        for a in &args[1..] {
            c.arg(a);
        }

        Ok(c.query_async(&mut conn).await?)
    }

    async fn scan_keys(&self, pattern: &str, want: usize) -> Result<Vec<String>> {
        let mut conn = self.conn.clone();
        let mut cursor: u64 = 0;
        let mut keys = Vec::new();
        loop {
            let (next, batch): (u64, Vec<String>) = redis::cmd("SCAN").arg(cursor).arg("MATCH").arg(pattern).arg("COUNT").arg(1000).query_async(&mut conn).await?;
            keys.extend(batch);
            cursor = next;
            if cursor == 0 || keys.len() >= want {
                break;
            }
        }

        keys.sort();

        Ok(keys)
    }

    async fn describe_keys(&self, keys: &[String]) -> Result<Vec<Row>> {
        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        for k in keys {
            pipe.cmd("TYPE").arg(k).cmd("TTL").arg(k);
        }

        let meta: Vec<Value> = pipe.query_async(&mut conn).await?;
        let mut pipe = redis::pipe();
        let types: Vec<String> = meta.chunks(2).map(|p| text(&p[0]).unwrap_or_default()).collect();
        for (k, t) in keys.iter().zip(&types) {
            let (size_cmd, preview) = preview_cmds(t);
            pipe.cmd(size_cmd).arg(k);
            pipe.cmd(preview.0).arg(k);
            for a in preview.1 {
                pipe.arg(*a);
            }
        }

        let vals: Vec<Value> = pipe.query_async(&mut conn).await?;
        let mut rows = Vec::new();
        for (i, k) in keys.iter().enumerate() {
            let ttl = text(&meta[i * 2 + 1]);
            let value = vals.get(i * 2 + 1).and_then(text).map(|v| v.chars().take(500).collect::<String>());
            rows.push(vec![Some(k.clone()), Some(types[i].clone()), ttl, vals.get(i * 2).and_then(text), value]);
        }

        Ok(rows)
    }

    fn pattern(obj: &ObjRef, req: &Browse) -> String {
        let base = match obj.name.ends_with('*') {
            true => obj.name.clone(),
            false => "*".into(),
        };
        let filter = req.filters.iter().find(|f| f.column == "key" && !f.value.is_empty());
        match filter.map(|f| (f.op, f.value.as_str())) {
            Some((Op::Eq, v)) => v.to_string(),
            Some((Op::StartsWith, v)) => format!("{v}*"),
            Some((_, v)) => format!("*{v}*"),
            None => base,
        }
    }
}

fn preview_cmds(t: &str) -> (&'static str, (&'static str, &'static [&'static str])) {
    match t {
        "hash" => ("HLEN", ("HGETALL", &[])),
        "list" => ("LLEN", ("LRANGE", &["0", "9"])),
        "set" => ("SCARD", ("SRANDMEMBER", &["10"])),
        "zset" => ("ZCARD", ("ZRANGE", &["0", "9", "WITHSCORES"])),
        "stream" => ("XLEN", ("XREVRANGE", &["+", "-", "COUNT", "3"])),
        "ReJSON-RL" => ("STRLEN", ("JSON.GET", &[])),
        _ => ("STRLEN", ("GET", &[])),
    }
}

#[async_trait]
impl Driver for Redis {
    fn engine(&self) -> Engine {
        Engine::Redis
    }

    fn writes(&self, script: &str) -> bool {
        writes(script)
    }

    async fn run(&self, script: &str) -> Batch {
        let mut batch = Batch::default();
        for line in lines(script) {
            let args = split_args(line);
            let t = Instant::now();
            match self.cmd(&args).await {
                Ok(v) => {
                    let mut out = to_output(&args[0], v);
                    out.statement = line.to_string();
                    out.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
                    batch.outputs.push(out);
                }
                Err(e) => {
                    batch.error = Some(clean_error(&e));
                    batch.failed = Some(line.to_string());

                    return batch;
                }
            }
        }

        batch
    }

    async fn databases(&self) -> Result<Vec<String>> {
        let n = match self.cmd(&["CONFIG".into(), "GET".into(), "databases".into()]).await {
            Ok(Value::Array(v)) => v.get(1).and_then(text).and_then(|s| s.parse().ok()).unwrap_or(16),
            Ok(Value::Map(v)) => v.first().and_then(|p| text(&p.1)).and_then(|s| s.parse().ok()).unwrap_or(16),
            _ => 16u32,
        };

        Ok((0..n).map(|i| format!("db{i}")).collect())
    }

    async fn tree(&self) -> Result<Vec<SchemaNode>> {
        let sample = self.scan_keys("*", 2000).await?;
        let mut prefixes: Vec<(String, u64)> = Vec::new();
        for k in &sample {
            let p = match k.split_once(':') {
                Some((p, _)) => format!("{p}:*"),
                None => continue,
            };
            match prefixes.iter_mut().find(|(n, _)| *n == p) {
                Some(entry) => entry.1 += 1,
                None => prefixes.push((p, 1)),
            }
        }

        prefixes.sort();
        let total: u64 = match self.cmd(&["DBSIZE".into()]).await? {
            Value::Int(n) => n as u64,
            _ => 0,
        };
        let schema = format!("db{}", self.db);
        let mut objects = vec![Obj { obj: ObjRef::new(None, "All keys", ObjKind::Keyspace), rows: Some(total), detail: None }];
        for (p, n) in prefixes.into_iter().filter(|(_, n)| *n > 1) {
            objects.push(Obj { obj: ObjRef::new(None, &p, ObjKind::Keyspace), rows: Some(n), detail: None });
        }

        Ok(vec![SchemaNode { name: schema, objects }])
    }

    async fn structure(&self, _obj: &ObjRef) -> Result<Structure> {
        let columns = KEY_COLUMNS
            .iter()
            .map(|(n, t)| ColumnInfo { name: n.to_string(), type_name: t.to_string(), primary: *n == "key", nullable: false, ..Default::default() })
            .collect();

        Ok(Structure { columns, ..Default::default() })
    }

    async fn browse(&self, obj: &ObjRef, req: &Browse, _st: &Structure) -> Result<Output> {
        let pattern = Self::pattern(obj, req);
        let keys = self.scan_keys(&pattern, (req.offset + req.limit) as usize).await?;
        let page: Vec<String> = keys.into_iter().skip(req.offset as usize).take(req.limit as usize).collect();
        let rows = self.describe_keys(&page).await?;
        let cols = KEY_COLUMNS.iter().map(|(n, t)| Column::new(*n, *t)).collect();

        Ok(Output::rows_only(cols, rows))
    }

    async fn count(&self, obj: &ObjRef, req: &Browse, _st: &Structure) -> Result<Option<u64>> {
        let pattern = Self::pattern(obj, req);
        if pattern == "*" {
            return Ok(match self.cmd(&["DBSIZE".into()]).await? {
                Value::Int(n) => Some(n as u64),
                _ => None,
            });
        }

        Ok(None)
    }

    async fn apply(&self, _obj: &ObjRef, edits: &[Edit], _st: &Structure) -> Result<u64> {
        let mut n = 0;
        for e in edits {
            for args in edit_commands(e)? {
                self.cmd(&args).await?;
            }

            n += 1;
        }

        Ok(n)
    }

    fn editable(&self, _obj: &ObjRef, _st: &Structure) -> bool {
        true
    }
}

fn field<'a>(items: &'a [(String, Cell)], name: &str) -> Option<&'a Cell> {
    items.iter().find(|(c, _)| c == name).map(|(_, v)| v)
}

fn edit_commands(e: &Edit) -> Result<Vec<Vec<String>>> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
    match e {
        Edit::Delete { key } => {
            let k = field(key, "key").cloned().flatten().unwrap_or_default();

            Ok(vec![s(&["DEL", &k])])
        }
        Edit::Insert { values } => {
            let k = field(values, "key").cloned().flatten().unwrap_or_default();
            if k.is_empty() {
                bail!("a new key needs a name");
            }

            let v = field(values, "value").cloned().flatten().unwrap_or_default();
            let mut cmds = vec![s(&["SET", &k, &v])];
            if let Some(Some(ttl)) = field(values, "ttl").filter(|t| t.as_deref().is_some_and(|t| t.parse::<i64>().is_ok_and(|n| n > 0))) {
                cmds.push(s(&["EXPIRE", &k, ttl]));
            }

            Ok(cmds)
        }
        Edit::Update { key, set } => {
            let k = field(key, "key").cloned().flatten().unwrap_or_default();
            let mut cmds = Vec::new();
            let mut current = k.clone();
            if let Some(Some(new)) = field(set, "key") {
                cmds.push(s(&["RENAME", &k, new]));
                current = new.clone();
            }

            if let Some(v) = field(set, "value") {
                cmds.push(s(&["SET", &current, v.as_deref().unwrap_or(""), "KEEPTTL"]));
            }

            if let Some(ttl) = field(set, "ttl") {
                cmds.push(ttl_command(&current, ttl.as_deref()));
            }

            Ok(cmds)
        }
    }
}

fn ttl_command(key: &str, ttl: Option<&str>) -> Vec<String> {
    match ttl.and_then(|t| t.trim().parse::<i64>().ok()).filter(|n| *n > 0) {
        Some(n) => vec!["EXPIRE".into(), key.into(), n.to_string()],
        None => vec!["PERSIST".into(), key.into()],
    }
}

#[cfg(test)]
mod tests {
    use super::{split_args, writes};

    #[test]
    fn args() {
        assert_eq!(split_args(r#"SET "a b" 'c\'d' e"#), vec!["SET", "a b", "c'd", "e"]);
        assert_eq!(split_args(r#"GET """#), vec!["GET", ""]);
    }

    #[test]
    fn read_only_catches_writes() {
        assert!(writes("DEL user:1"));
        assert!(writes("flushall"));
        assert!(writes("GET a\nSET a 1"));
        assert!(writes("# note\n\"HSET\" h f v"));
        assert!(writes("EVAL \"return redis.call('DEL', KEYS[1])\" 1 a"));
        assert!(writes("SORT list BY nosort STORE out"));
        assert!(writes("BITFIELD k INCRBY u8 0 1"));
        assert!(writes("CONFIG SET maxmemory 1"));
        assert!(writes("SCRIPT FLUSH"));
        assert!(!writes("get a\n// DEL a\n# SET a 1\nHGETALL 'SET'\nSCAN 0 MATCH del*"));
        assert!(!writes("SORT store ALPHA\nBITFIELD set GET u8 0"));
        assert!(!writes("CONFIG GET maxmemory\nINFO\nMEMORY USAGE a\nJSON.GET doc $"));
    }
}
