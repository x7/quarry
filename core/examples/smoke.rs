use std::time::Instant;

use anyhow::{Result, anyhow, bail, ensure};
use quarry_core::{Browse, Cell, ConnConfig, Driver, Edit, Engine, Filter, ObjRef, Op, Output};

struct Case {
    name: &'static str,
    cfg: ConnConfig,
    boot: &'static str,
    setup: String,
    table: &'static str,
    rows: usize,
    edit: Option<Edits>,
    filter: Filter,
    filtered: usize,
    query: &'static str,
}

struct Edits {
    key: &'static str,
    first: &'static str,
    col: &'static str,
    insert: Vec<(&'static str, &'static str)>,
}

fn cfg(engine: Engine, f: impl FnOnce(&mut ConnConfig)) -> ConnConfig {
    let mut c = ConnConfig::new(engine);
    c.host = "127.0.0.1".into();
    f(&mut c);

    c
}

const SQL_SETUP: &str = "DROP TABLE IF EXISTS qtest;
CREATE TABLE qtest (id INT PRIMARY KEY, name VARCHAR(50), score DOUBLE PRECISION, active BOOLEAN);
INSERT INTO qtest (id, name, score, active) VALUES (1, 'ann', 1.5, true), (2, 'bob', 2.5, false), (3, 'cy', NULL, true);";

fn sql_edits() -> Option<Edits> {
    Some(Edits { key: "id", first: "1", col: "name", insert: vec![("id", "9"), ("name", "zoe"), ("score", "4.25"), ("active", "true")] })
}

fn eq(col: &str, v: &str) -> Filter {
    Filter { column: col.into(), op: Op::Eq, value: v.into() }
}

fn sql_case(name: &'static str, cfg: ConnConfig, boot: &'static str) -> Case {
    Case {
        name,
        cfg,
        boot,
        setup: SQL_SETUP.into(),
        table: "qtest",
        rows: 3,
        edit: sql_edits(),
        filter: Filter { column: "name".into(), op: Op::Contains, value: "b".into() },
        filtered: 1,
        query: "SELECT name, score FROM qtest WHERE score IS NOT NULL ORDER BY id; SELECT COUNT(*) AS n FROM qtest",
    }
}

fn cases(scratch: &str) -> Vec<Case> {
    let mut v = vec![
        sql_case("PostgreSQL", cfg(Engine::Postgres, |c| {
            c.port = 15432;
            c.user = "postgres".into();
        }), ""),
        sql_case("CockroachDB", cfg(Engine::CockroachDb, |c| {
            c.port = 26258;
            c.user = "root".into();
        }), ""),
        sql_case("MySQL", cfg(Engine::MySql, |c| {
            c.port = 13306;
            c.user = "root".into();
            c.database = "qt".into();
        }), "CREATE DATABASE IF NOT EXISTS qt"),
        sql_case("MariaDB", cfg(Engine::MariaDb, |c| {
            c.port = 13307;
            c.user = "root".into();
            c.database = "qt".into();
        }), "CREATE DATABASE IF NOT EXISTS qt"),
        sql_case("SQLite", cfg(Engine::Sqlite, |c| c.file = format!("{scratch}/smoke.sqlite")), ""),
        sql_case("DuckDB", cfg(Engine::DuckDb, |c| c.file = format!("{scratch}/smoke.duckdb")), ""),
        sql_case("libSQL (sqld)", cfg(Engine::LibSql, |c| c.url = "http://127.0.0.1:18080".into()), ""),
    ];
    v.push(Case {
        name: "ClickHouse",
        cfg: cfg(Engine::ClickHouse, |c| {
            c.port = 18123;
            c.user = "default".into();
        }),
        boot: "",
        setup: "DROP TABLE IF EXISTS qtest;
CREATE TABLE qtest (id Int32, name String, score Nullable(Float64), active Bool) ENGINE = MergeTree ORDER BY id;
INSERT INTO qtest VALUES (1, 'ann', 1.5, true), (2, 'bob', 2.5, false), (3, 'cy', NULL, true)"
            .into(),
        table: "qtest",
        rows: 3,
        edit: None,
        filter: eq("name", "bob"),
        filtered: 1,
        query: "SELECT name, score FROM qtest ORDER BY id; SELECT version()",
    });
    v.push(Case {
        name: "Cassandra",
        cfg: cfg(Engine::Cassandra, |c| {
            c.port = 19042;
            c.database = "qt".into();
        }),
        boot: "CREATE KEYSPACE IF NOT EXISTS qt WITH replication = {'class': 'SimpleStrategy', 'replication_factor': 1}",
        setup: "DROP TABLE IF EXISTS qt.qtest;
CREATE TABLE qt.qtest (id int PRIMARY KEY, name text, score double, active boolean);
INSERT INTO qt.qtest (id, name, score, active) VALUES (1, 'ann', 1.5, true);
INSERT INTO qt.qtest (id, name, score, active) VALUES (2, 'bob', 2.5, false);
INSERT INTO qt.qtest (id, name, active) VALUES (3, 'cy', true)"
            .into(),
        table: "qtest",
        rows: 3,
        edit: sql_edits(),
        filter: eq("id", "2"),
        filtered: 1,
        query: "SELECT name, score FROM qt.qtest; SELECT release_version FROM system.local",
    });
    v.push(Case {
        name: "Redis",
        cfg: cfg(Engine::Redis, |c| c.port = 16379),
        boot: "",
        setup: "FLUSHDB\nSET qt:a hello\nHSET qt:h f1 v1 f2 v2\nRPUSH qt:l a b c\nSADD qt:s x y\nZADD qt:z 1 m1 2 m2".into(),
        table: "qt:*",
        rows: 5,
        edit: Some(Edits { key: "key", first: "qt:a", col: "value", insert: vec![("key", "qt:new"), ("value", "fresh")] }),
        filter: Filter { column: "key".into(), op: Op::Contains, value: "qt:h".into() },
        filtered: 1,
        query: "HGETALL qt:h\nZRANGE qt:z 0 -1 WITHSCORES\nINFO server",
    });
    v.push(Case {
        name: "MongoDB",
        cfg: cfg(Engine::MongoDb, |c| {
            c.port = 17017;
            c.database = "qt".into();
        }),
        boot: "",
        setup: "db.qtest.drop()\ndb.qtest.insertMany([{_id: 1, name: 'ann', score: 1.5, active: true}, {_id: 2, name: 'bob', score: 2.5, active: false}, {_id: 3, name: 'cy', score: null, active: true}])".into(),
        table: "qtest",
        rows: 3,
        edit: Some(Edits { key: "_id", first: "1", col: "name", insert: vec![("_id", "9"), ("name", "zoe"), ("score", "4.25")] }),
        filter: Filter { column: "score".into(), op: Op::Gt, value: "2".into() },
        filtered: 1,
        query: "db.qtest.find({active: true}).sort({_id: -1})\ndb.qtest.aggregate([{$group: {_id: '$active', n: {$sum: 1}}}])",
    });
    v.push(Case {
        name: "Elasticsearch",
        cfg: cfg(Engine::Elasticsearch, |c| c.url = "http://127.0.0.1:19200".into()),
        boot: "",
        setup: "DELETE /qtest?ignore_unavailable=true\nPUT /qtest\n{\"mappings\": {\"properties\": {\"name\": {\"type\": \"keyword\"}, \"score\": {\"type\": \"double\"}, \"active\": {\"type\": \"boolean\"}}}}\nPUT /qtest/_doc/1?refresh=true\n{\"name\": \"ann\", \"score\": 1.5, \"active\": true}\nPUT /qtest/_doc/2?refresh=true\n{\"name\": \"bob\", \"score\": 2.5, \"active\": false}\nPUT /qtest/_doc/3?refresh=true\n{\"name\": \"cy\", \"active\": true}".into(),
        table: "qtest",
        rows: 3,
        edit: Some(Edits { key: "_id", first: "1", col: "name", insert: vec![("_id", "9"), ("name", "zoe"), ("score", "4.25")] }),
        filter: eq("name", "bob"),
        filtered: 1,
        query: "SELECT name, score FROM qtest ORDER BY score DESC",
    });
    v.push(Case {
        name: "DynamoDB Local",
        cfg: cfg(Engine::DynamoDb, |c| {
            c.url = "http://127.0.0.1:18000".into();
            c.region = "us-east-1".into();
            c.user = "fake".into();
            c.password = "fake".into();
        }),
        boot: "",
        setup: "DELETE FROM qtest WHERE id = 1;\nDELETE FROM qtest WHERE id = 2;\nDELETE FROM qtest WHERE id = 3;\nDELETE FROM qtest WHERE id = 9;\nINSERT INTO qtest VALUE {'id': 1, 'name': 'ann', 'score': 1.5};\nINSERT INTO qtest VALUE {'id': 2, 'name': 'bob', 'score': 2.5};\nINSERT INTO qtest VALUE {'id': 3, 'name': 'cy'}".into(),
        table: "qtest",
        rows: 3,
        edit: Some(Edits { key: "id", first: "1", col: "name", insert: vec![("id", "9"), ("name", "zoe"), ("score", "4.25")] }),
        filter: eq("name", "bob"),
        filtered: 1,
        query: "SELECT * FROM qtest WHERE id = 2",
    });
    v.push(Case {
        name: "InfluxDB",
        cfg: cfg(Engine::InfluxDb, |c| {
            c.url = "http://127.0.0.1:18086".into();
            c.org = "quarry".into();
            c.token = "quarry-token".into();
        }),
        boot: "",
        setup: String::new(),
        table: "cpu",
        rows: 3,
        edit: None,
        filter: eq("host", "b"),
        filtered: 1,
        query: "from(bucket: \"metrics\") |> range(start: -1d) |> filter(fn: (r) => r._measurement == \"cpu\") |> count()",
    });

    v
}

fn find(tree: &[quarry_core::SchemaNode], name: &str) -> Option<ObjRef> {
    tree.iter().flat_map(|n| n.objects.iter()).find(|o| o.obj.name == name).map(|o| o.obj.clone())
}

fn cell(out: &Output, row: usize, col: &str) -> Cell {
    out.col(col).and_then(|i| out.rows.get(row)?.get(i).cloned().flatten())
}

fn row_of(out: &Output, key: &str, value: &str) -> Option<usize> {
    (0..out.rows.len()).find(|r| cell(out, *r, key).as_deref() == Some(value))
}

async fn check_batch(d: &dyn Driver, script: &str, what: &str) -> Result<Vec<Output>> {
    let b = d.run(script).await;
    if let Some(e) = b.error {
        bail!("{what} failed: {e} (statement: {})", b.failed.unwrap_or_default());
    }

    Ok(b.outputs)
}

async fn edits(d: &dyn Driver, obj: &ObjRef, st: &quarry_core::Structure, e: &Edits, rows: usize) -> Result<String> {
    ensure!(d.editable(obj, st), "driver says the table is not editable");
    let key = |v: &str| vec![(e.key.to_string(), Some(v.to_string()))];
    let insert = e.insert.iter().map(|(c, v)| (c.to_string(), Some(v.to_string()))).collect();
    let changes = vec![
        Edit::Update { key: key(e.first), set: vec![(e.col.to_string(), Some("zed".into()))] },
        Edit::Insert { values: insert },
    ];
    d.apply(obj, &changes, st).await?;
    let req = Browse { limit: 100, ..Default::default() };
    let out = d.browse(obj, &req, st).await?;
    ensure!(out.rows.len() == rows + 1, "expected {} rows after insert, got {}", rows + 1, out.rows.len());
    let r = row_of(&out, e.key, e.first).ok_or_else(|| anyhow!("edited row vanished"))?;
    ensure!(cell(&out, r, e.col).as_deref() == Some("zed"), "update didn't stick: {:?}", cell(&out, r, e.col));
    let new_key = e.insert[0].1;
    ensure!(row_of(&out, e.key, new_key).is_some(), "inserted row missing");

    d.apply(obj, &[Edit::Delete { key: key(new_key) }], st).await?;
    let out = d.browse(obj, &req, st).await?;
    ensure!(out.rows.len() == rows, "delete didn't remove the row ({} rows)", out.rows.len());

    Ok("update/insert/delete".into())
}

async fn run_case(c: &Case) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    if !c.boot.is_empty() {
        let mut bare = c.cfg.clone();
        bare.database.clear();
        let d = quarry_core::connect(&bare).await?;
        check_batch(d.as_ref(), c.boot, "bootstrap").await?;
    }

    let t = Instant::now();
    let d = quarry_core::connect(&c.cfg).await?;
    notes.push(format!("connect {:.0}ms", t.elapsed().as_secs_f64() * 1000.0));
    if !c.setup.is_empty() {
        check_batch(d.as_ref(), &c.setup, "setup").await?;
    }

    let tree = d.tree().await?;
    let obj = find(&tree, c.table).ok_or_else(|| anyhow!("'{}' not in tree: {:?}", c.table, tree.iter().map(|n| &n.name).collect::<Vec<_>>()))?;
    let st = d.structure(&obj).await?;
    ensure!(!st.columns.is_empty(), "structure has no columns");
    notes.push(format!("{} cols, pk {:?}", st.columns.len(), st.primary_key()));

    let all = d.browse(&obj, &Browse { limit: 100, ..Default::default() }, &st).await?;
    ensure!(all.rows.len() == c.rows, "browse returned {} rows, expected {}", all.rows.len(), c.rows);
    let first_col = all.columns[0].name.clone();
    let page = Browse { limit: 2, offset: 1, sort: vec![(first_col.clone(), true)], ..Default::default() };
    let paged = d.browse(&obj, &page, &st).await?;
    ensure!(paged.rows.len() == 2.min(c.rows - 1), "paging returned {} rows", paged.rows.len());

    let fr = Browse { limit: 100, filters: vec![c.filter.clone()], ..Default::default() };
    let filtered = d.browse(&obj, &fr, &st).await?;
    ensure!(filtered.rows.len() == c.filtered, "filter {:?} returned {} rows", c.filter.op, filtered.rows.len());
    let n = d.count(&obj, &Browse::default(), &st).await?;
    if let Some(n) = n {
        ensure!(n as usize == c.rows, "count says {n}");
    }

    notes.push(format!("browse/page/filter/count{}", match n {
        Some(_) => "",
        None => " (n/a)",
    }));
    if let Some(e) = &c.edit {
        notes.push(edits(d.as_ref(), &obj, &st, e, c.rows).await?);
    }

    let outs = check_batch(d.as_ref(), c.query, "query").await?;
    ensure!(outs.iter().any(|o| o.has_grid()), "query produced no grid");
    notes.push(format!("{} query results", outs.len()));
    let dbs = d.databases().await.map(|v| v.len()).unwrap_or(0);
    if dbs > 0 {
        notes.push(format!("{dbs} databases"));
    }

    Ok(notes)
}

#[tokio::main]
async fn main() {
    let scratch = std::env::args().nth(1).unwrap_or_else(|| std::env::temp_dir().display().to_string());
    let only: Vec<String> = std::env::args().skip(2).map(|s| s.to_lowercase()).collect();
    let mut failed = 0;
    for c in cases(&scratch) {
        if !only.is_empty() && !only.iter().any(|o| c.name.to_lowercase().contains(o)) {
            continue;
        }

        let res = tokio::time::timeout(std::time::Duration::from_secs(60), run_case(&c)).await;
        let res = res.unwrap_or_else(|_| Err(anyhow!("timed out")));
        match res {
            Ok(notes) => println!("PASS  {:<16} {}", c.name, notes.join(" · ")),
            Err(e) => {
                failed += 1;
                println!("FAIL  {:<16} {}", c.name, quarry_core::clean_error(&e));
            }
        }
    }

    std::process::exit(failed);
}
