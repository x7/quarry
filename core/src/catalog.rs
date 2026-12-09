use std::collections::BTreeMap;

use anyhow::Result;
use async_trait::async_trait;

use crate::model::*;
use crate::sql::Dialect;

#[async_trait]
pub trait Query: Send + Sync {
    async fn query(&self, sql: &str) -> Result<Output>;
}

#[async_trait]
impl<C: crate::SqlConn + 'static> Query for crate::SqlDriver<C> {
    async fn query(&self, sql: &str) -> Result<Output> {
        crate::SqlDriver::query(self, sql).await
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Writes {
    No,
    Plain,
    Tx(&'static str, &'static str, &'static str),
}

#[async_trait]
pub trait Catalog {
    async fn databases(&self, _q: &dyn Query) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>>;

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure>;

    fn writes(&self) -> Writes {
        Writes::Tx("BEGIN", "COMMIT", "ROLLBACK")
    }

    fn transaction(&self) -> Option<(&'static str, &'static str, &'static str)> {
        match self.writes() {
            Writes::Tx(b, c, r) => Some((b, c, r)),
            _ => None,
        }
    }
}

fn s(v: &str) -> String {
    format!("'{}'", v.replace('\'', "''"))
}

fn cell(out: &Output, row: usize, col: usize) -> String {
    out.rows.get(row).and_then(|r| r.get(col)).cloned().flatten().unwrap_or_default()
}

fn opt(out: &Output, row: usize, col: usize) -> Option<String> {
    out.rows.get(row).and_then(|r| r.get(col)).cloned().flatten()
}

fn truthy(v: &str) -> bool {
    matches!(v.to_ascii_lowercase().as_str(), "t" | "true" | "1" | "yes" | "y")
}

fn first_col(out: &Output) -> Vec<String> {
    (0..out.rows.len()).map(|i| cell(out, i, 0)).collect()
}

fn group(rows: Vec<(String, Obj)>, order: &[String]) -> Vec<SchemaNode> {
    let mut map: BTreeMap<String, Vec<Obj>> = BTreeMap::new();
    for name in order {
        map.entry(name.clone()).or_default();
    }

    for (schema, obj) in rows {
        map.entry(schema).or_default().push(obj);
    }

    let mut out: Vec<SchemaNode> = map.into_iter().map(|(name, objects)| SchemaNode { name, objects }).collect();
    out.sort_by_key(|n| !matches!(n.name.as_str(), "public" | "dbo" | "main"));

    out
}

fn obj(schema: &str, name: &str, kind: ObjKind, rows: Option<u64>) -> (String, Obj) {
    let r = ObjRef::new(Some(schema), name, kind);

    (schema.to_string(), Obj { obj: r, rows, detail: None })
}

fn paren_list(text: &str, from: usize) -> Vec<String> {
    let rest = &text[from.min(text.len())..];
    let start = match rest.find('(') {
        Some(i) => i + 1,
        None => return Vec::new(),
    };
    let end = rest[start..].find(')').map(|i| start + i).unwrap_or(rest.len());

    rest[start..end].split(',').map(index_col).filter(|c| !c.is_empty()).collect()
}

fn index_col(raw: &str) -> String {
    let mut c = raw.trim();
    for suffix in [" NULLS FIRST", " NULLS LAST", " ASC", " DESC"] {
        c = c.strip_suffix(suffix).unwrap_or(c);
    }

    c.trim().trim_matches('"').trim_matches('`').to_string()
}

fn parse_fk(name: &str, def: &str) -> ForeignKey {
    let refs = def.find("REFERENCES").unwrap_or(def.len());
    let after = &def[(refs + 10).min(def.len())..];
    let table = after.trim_start().split(['(', ' ']).next().unwrap_or("").to_string();
    let on_delete = def.find("ON DELETE").map(|i| def[i + 10..].split(" ON ").next().unwrap_or("").trim().to_string());

    ForeignKey {
        name: name.to_string(),
        columns: paren_list(def, 0),
        ref_table: table.trim_matches('"').to_string(),
        ref_columns: paren_list(def, refs),
        on_delete,
    }
}

pub fn build_ddl(d: &Dialect, obj: &ObjRef, st: &Structure) -> String {
    let mut lines: Vec<String> = st
        .columns
        .iter()
        .map(|c| {
            let mut line = format!("  {} {}", d.ident(&c.name), c.type_name);
            if !c.nullable {
                line.push_str(" NOT NULL");
            }

            if let Some(def) = &c.default {
                line.push_str(&format!(" DEFAULT {def}"));
            }

            line
        })
        .collect();

    let pk = st.primary_key();
    if !pk.is_empty() {
        let cols: Vec<String> = pk.iter().map(|c| d.ident(c)).collect();
        lines.push(format!("  PRIMARY KEY ({})", cols.join(", ")));
    }

    for fk in &st.foreign_keys {
        let cols: Vec<String> = fk.columns.iter().map(|c| d.ident(c)).collect();
        let refs: Vec<String> = fk.ref_columns.iter().map(|c| d.ident(c)).collect();
        lines.push(format!("  CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})", d.ident(&fk.name), cols.join(", "), fk.ref_table, refs.join(", ")));
    }

    let mut ddl = format!("CREATE TABLE {} (\n{}\n);", d.table(obj), lines.join(",\n"));
    for idx in st.indexes.iter().filter(|i| !i.primary) {
        if let Some(def) = &idx.def {
            ddl.push_str(&format!("\n{def};"));
            continue;
        }

        let cols: Vec<String> = idx.columns.iter().map(|c| d.ident(c)).collect();
        let unique = match idx.unique {
            true => "UNIQUE ",
            false => "",
        };
        ddl.push_str(&format!("\nCREATE {unique}INDEX {} ON {} ({});", d.ident(&idx.name), d.table(obj), cols.join(", ")));
    }

    ddl
}

fn schema_of(obj: &ObjRef) -> String {
    obj.schema.clone().unwrap_or_default()
}

pub struct Postgres;

impl Postgres {
    fn regclass(obj: &ObjRef) -> String {
        let d = Dialect::POSTGRES;

        format!("{}::regclass", s(&d.table(obj)))
    }

    async fn routines(q: &dyn Query) -> Vec<(String, Obj)> {
        let sql = "SELECT routine_schema, routine_name, routine_type FROM information_schema.routines \
                   WHERE routine_schema NOT IN ('pg_catalog','information_schema','crdb_internal') ORDER BY 1, 2";
        let out = match q.query(sql).await {
            Ok(o) => o,
            Err(_) => return Vec::new(),
        };

        let mut ret = Vec::new();
        for i in 0..out.rows.len() {
            let kind = match cell(&out, i, 2).as_str() {
                "PROCEDURE" => ObjKind::Procedure,
                _ => ObjKind::Function,
            };
            ret.push(obj(&cell(&out, i, 0), &cell(&out, i, 1), kind, None));
        }

        ret.dedup_by(|a, b| a.1.obj == b.1.obj);

        ret
    }

    async fn indexes(q: &dyn Query, obj: &ObjRef) -> Result<Vec<IndexInfo>> {
        let sql = format!(
            "SELECT i.relname, ix.indisunique, ix.indisprimary, am.amname, pg_get_indexdef(ix.indexrelid) \
             FROM pg_index ix JOIN pg_class i ON i.oid = ix.indexrelid LEFT JOIN pg_am am ON am.oid = i.relam \
             WHERE ix.indrelid = {} ORDER BY ix.indisprimary DESC, i.relname",
            Self::regclass(obj)
        );
        let out = q.query(&sql).await?;
        let mut ret = Vec::new();
        for i in 0..out.rows.len() {
            let def = cell(&out, i, 4);
            let at = def.find(" USING ").or_else(|| def.find(" ON ")).unwrap_or(0);
            ret.push(IndexInfo {
                name: cell(&out, i, 0),
                columns: paren_list(&def, at),
                unique: truthy(&cell(&out, i, 1)),
                primary: truthy(&cell(&out, i, 2)),
                method: opt(&out, i, 3),
                def: Some(def.clone()),
            });
        }

        Ok(ret)
    }

    async fn definition(q: &dyn Query, obj: &ObjRef) -> Option<String> {
        let sql = match obj.kind {
            ObjKind::View | ObjKind::MatView => format!("SELECT pg_get_viewdef({}, true)", Self::regclass(obj)),
            ObjKind::Function | ObjKind::Procedure => format!(
                "SELECT string_agg(pg_get_functiondef(p.oid), E'\\n\\n') FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = {} AND p.proname = {}",
                s(&schema_of(obj)),
                s(&obj.name)
            ),
            _ => return None,
        };
        let out = q.query(&sql).await.ok()?;
        let body = opt(&out, 0, 0)?;
        let prefix = match obj.kind {
            ObjKind::View => format!("CREATE OR REPLACE VIEW {} AS\n", Dialect::POSTGRES.table(obj)),
            ObjKind::MatView => format!("CREATE MATERIALIZED VIEW {} AS\n", Dialect::POSTGRES.table(obj)),
            _ => String::new(),
        };

        Some(format!("{prefix}{body}"))
    }
}

#[async_trait]
impl Catalog for Postgres {
    async fn databases(&self, q: &dyn Query) -> Result<Vec<String>> {
        let out = q.query("SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY 1").await?;

        Ok(first_col(&out))
    }

    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let hidden = "('pg_catalog','information_schema','crdb_internal','pg_extension')";
        let schemas = q
            .query(&format!(
                "SELECT nspname FROM pg_namespace WHERE nspname NOT IN {hidden} AND nspname NOT LIKE 'pg\\_toast%' AND nspname NOT LIKE 'pg\\_temp%' ORDER BY 1"
            ))
            .await?;
        let rels = q
            .query(&format!(
                "SELECT n.nspname, c.relname, c.relkind::text, \
                 CASE WHEN c.reltuples < 0 THEN (SELECT s.n_live_tup FROM pg_stat_user_tables s WHERE s.relid = c.oid)::bigint ELSE c.reltuples::bigint END \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE c.relkind IN ('r','p','v','m','S','f') AND n.nspname NOT IN {hidden} AND n.nspname NOT LIKE 'pg\\_toast%' ORDER BY 1, 2"
            ))
            .await?;

        let mut rows = Vec::new();
        for i in 0..rels.rows.len() {
            let kind = match cell(&rels, i, 2).as_str() {
                "v" => ObjKind::View,
                "m" => ObjKind::MatView,
                "S" => ObjKind::Sequence,
                _ => ObjKind::Table,
            };
            let est = cell(&rels, i, 3).parse::<i64>().ok().filter(|n| *n >= 0).map(|n| n as u64);
            rows.push(obj(&cell(&rels, i, 0), &cell(&rels, i, 1), kind, est));
        }

        rows.extend(Self::routines(q).await);

        Ok(group(rows, &first_col(&schemas)))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let mut st = Structure::default();
        if matches!(obj.kind, ObjKind::Function | ObjKind::Procedure) {
            st.ddl = Self::definition(q, obj).await;

            return Ok(st);
        }

        let sql = format!(
            "SELECT a.attname, format_type(a.atttypid, a.atttypmod), NOT a.attnotnull, pg_get_expr(d.adbin, d.adrelid), col_description(a.attrelid, a.attnum) \
             FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE a.attrelid = {} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
            Self::regclass(obj)
        );
        let cols = q.query(&sql).await?;
        st.indexes = Self::indexes(q, obj).await.unwrap_or_default();
        let pk: Vec<String> = st.indexes.iter().filter(|i| i.primary).flat_map(|i| i.columns.clone()).collect();
        for i in 0..cols.rows.len() {
            let name = cell(&cols, i, 0);
            st.columns.push(ColumnInfo {
                primary: pk.contains(&name),
                name,
                type_name: cell(&cols, i, 1),
                nullable: truthy(&cell(&cols, i, 2)),
                default: opt(&cols, i, 3),
                comment: opt(&cols, i, 4),
                extra: None,
            });
        }

        let fks = q
            .query(&format!("SELECT conname, pg_get_constraintdef(oid) FROM pg_constraint WHERE conrelid = {} AND contype = 'f' ORDER BY 1", Self::regclass(obj)))
            .await;
        if let Ok(fks) = fks {
            st.foreign_keys = (0..fks.rows.len()).map(|i| parse_fk(&cell(&fks, i, 0), &cell(&fks, i, 1))).collect();
        }

        st.ddl = Self::definition(q, obj).await.or_else(|| Some(build_ddl(&Dialect::POSTGRES, obj, &st)));

        Ok(st)
    }
}

pub struct MySql;

#[async_trait]
impl Catalog for MySql {
    async fn databases(&self, q: &dyn Query) -> Result<Vec<String>> {
        let out = q.query("SHOW DATABASES").await?;

        Ok(first_col(&out))
    }

    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let scope = "TABLE_SCHEMA = COALESCE(DATABASE(), TABLE_SCHEMA) AND TABLE_SCHEMA NOT IN ('mysql','information_schema','performance_schema','sys')";
        let tables = q
            .query(&format!("SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, TABLE_ROWS FROM information_schema.TABLES WHERE {scope} ORDER BY 1, 2"))
            .await?;
        let mut rows = Vec::new();
        for i in 0..tables.rows.len() {
            let kind = match cell(&tables, i, 2).contains("VIEW") {
                true => ObjKind::View,
                false => ObjKind::Table,
            };
            rows.push(obj(&cell(&tables, i, 0), &cell(&tables, i, 1), kind, cell(&tables, i, 3).parse().ok()));
        }

        let routines = q
            .query(&format!(
                "SELECT ROUTINE_SCHEMA, ROUTINE_NAME, ROUTINE_TYPE FROM information_schema.ROUTINES WHERE {} ORDER BY 1, 2",
                scope.replace("TABLE_SCHEMA", "ROUTINE_SCHEMA")
            ))
            .await;
        if let Ok(r) = routines {
            for i in 0..r.rows.len() {
                let kind = match cell(&r, i, 2).as_str() {
                    "PROCEDURE" => ObjKind::Procedure,
                    _ => ObjKind::Function,
                };
                rows.push(obj(&cell(&r, i, 0), &cell(&r, i, 1), kind, None));
            }
        }

        let current = q.query("SELECT DATABASE()").await.ok().and_then(|o| opt(&o, 0, 0));

        Ok(group(rows, &current.into_iter().collect::<Vec<_>>()))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let d = Dialect::MYSQL;
        let schema = schema_of(obj);
        let mut st = Structure::default();
        let show = match obj.kind {
            ObjKind::View => "VIEW",
            ObjKind::Function => "FUNCTION",
            ObjKind::Procedure => "PROCEDURE",
            _ => "TABLE",
        };
        let ddl = q.query(&format!("SHOW CREATE {show} {}", d.table(obj))).await;
        st.ddl = ddl.ok().and_then(|o| {
            let idx = o.columns.iter().position(|c| c.name.starts_with("Create ") || c.name.ends_with("Create Table"))?;

            opt(&o, 0, idx)
        });

        if matches!(obj.kind, ObjKind::Function | ObjKind::Procedure) {
            return Ok(st);
        }

        let filter = format!("TABLE_SCHEMA = {} AND TABLE_NAME = {}", s(&schema), s(&obj.name));
        let cols = q
            .query(&format!(
                "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY, EXTRA, COLUMN_COMMENT FROM information_schema.COLUMNS WHERE {filter} ORDER BY ORDINAL_POSITION"
            ))
            .await?;
        for i in 0..cols.rows.len() {
            st.columns.push(ColumnInfo {
                name: cell(&cols, i, 0),
                type_name: cell(&cols, i, 1),
                nullable: cell(&cols, i, 2) == "YES",
                default: opt(&cols, i, 3),
                primary: cell(&cols, i, 4) == "PRI",
                extra: opt(&cols, i, 5).filter(|e| !e.is_empty()),
                comment: opt(&cols, i, 6).filter(|c| !c.is_empty()),
            });
        }

        let idx = q
            .query(&format!("SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME, INDEX_TYPE FROM information_schema.STATISTICS WHERE {filter} ORDER BY INDEX_NAME, SEQ_IN_INDEX"))
            .await?;
        for i in 0..idx.rows.len() {
            let name = cell(&idx, i, 0);
            if st.indexes.last().map(|l| l.name != name).unwrap_or(true) {
                st.indexes.push(IndexInfo {
                    primary: name == "PRIMARY",
                    unique: cell(&idx, i, 1) == "0",
                    method: opt(&idx, i, 3),
                    def: None,
                    name,
                    columns: Vec::new(),
                });
            }

            if let Some(last) = st.indexes.last_mut() {
                last.columns.push(cell(&idx, i, 2));
            }
        }

        let fks = q
            .query(&format!(
                "SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, r.DELETE_RULE \
                 FROM information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS r \
                 ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME \
                 WHERE k.{} ORDER BY k.CONSTRAINT_NAME, k.ORDINAL_POSITION",
                filter.replace(" AND TABLE_NAME", " AND k.TABLE_NAME")
            ))
            .await;
        if let Ok(fks) = fks {
            st.foreign_keys = collect_fks(&fks);
        }

        Ok(st)
    }
}

fn collect_fks(out: &Output) -> Vec<ForeignKey> {
    let mut ret: Vec<ForeignKey> = Vec::new();
    for i in 0..out.rows.len() {
        let name = cell(out, i, 0);
        if ret.last().map(|l| l.name != name).unwrap_or(true) {
            ret.push(ForeignKey { name, ref_table: cell(out, i, 2), on_delete: opt(out, i, 4), ..Default::default() });
        }

        if let Some(last) = ret.last_mut() {
            last.columns.push(cell(out, i, 1));
            last.ref_columns.push(cell(out, i, 3));
        }
    }

    ret
}

pub struct Sqlite {
    pub tx: bool,
}

#[async_trait]
impl Catalog for Sqlite {
    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let out = q
            .query("SELECT type, name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name NOT LIKE '\\_cf\\_%' ESCAPE '\\' ORDER BY name")
            .await?;
        let rows = (0..out.rows.len())
            .map(|i| {
                let kind = match cell(&out, i, 0).as_str() {
                    "view" => ObjKind::View,
                    _ => ObjKind::Table,
                };
                let (_, mut o) = obj("main", &cell(&out, i, 1), kind, None);
                o.obj.schema = None;

                ("main".to_string(), o)
            })
            .collect();

        Ok(group(rows, &["main".to_string()]))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let name = s(&obj.name);
        let mut st = Structure::default();
        let cols = q.query(&format!("SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info({name})")).await?;
        for i in 0..cols.rows.len() {
            st.columns.push(ColumnInfo {
                name: cell(&cols, i, 0),
                type_name: cell(&cols, i, 1),
                nullable: cell(&cols, i, 2) == "0",
                default: opt(&cols, i, 3),
                primary: cell(&cols, i, 4) != "0",
                ..Default::default()
            });
        }

        let idx = q.query(&format!("SELECT name, \"unique\", origin FROM pragma_index_list({name})")).await?;
        for i in 0..idx.rows.len() {
            let iname = cell(&idx, i, 0);
            let cols = q.query(&format!("SELECT name FROM pragma_index_info({})", s(&iname))).await?;
            st.indexes.push(IndexInfo {
                columns: first_col(&cols),
                unique: cell(&idx, i, 1) == "1",
                primary: cell(&idx, i, 2) == "pk",
                method: None,
                def: None,
                name: iname,
            });
        }

        let fks = q.query(&format!("SELECT 'fk_' || id, \"from\", \"table\", \"to\", on_delete FROM pragma_foreign_key_list({name}) ORDER BY id, seq")).await?;
        st.foreign_keys = collect_fks(&fks);

        let ddl = q.query(&format!("SELECT sql FROM sqlite_master WHERE name = {name}")).await?;
        st.ddl = opt(&ddl, 0, 0);

        Ok(st)
    }

    fn writes(&self) -> Writes {
        match self.tx {
            true => Writes::Tx("BEGIN", "COMMIT", "ROLLBACK"),
            false => Writes::Plain,
        }
    }
}

pub struct DuckDb;

#[async_trait]
impl Catalog for DuckDb {
    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let out = q
            .query(
                "SELECT schema_name, table_name, 'table', estimated_size FROM duckdb_tables() WHERE NOT internal \
                 UNION ALL SELECT schema_name, view_name, 'view', NULL FROM duckdb_views() WHERE NOT internal \
                 UNION ALL SELECT schema_name, sequence_name, 'sequence', NULL FROM duckdb_sequences() \
                 UNION ALL SELECT DISTINCT schema_name, function_name, 'function', NULL FROM duckdb_functions() WHERE NOT internal ORDER BY 1, 2",
            )
            .await?;
        let schemas = q.query("SELECT DISTINCT schema_name FROM duckdb_schemas() WHERE NOT internal ORDER BY 1").await?;
        let mut rows = Vec::new();
        for i in 0..out.rows.len() {
            let kind = match cell(&out, i, 2).as_str() {
                "view" => ObjKind::View,
                "sequence" => ObjKind::Sequence,
                "function" => ObjKind::Function,
                _ => ObjKind::Table,
            };
            rows.push(obj(&cell(&out, i, 0), &cell(&out, i, 1), kind, cell(&out, i, 3).parse().ok()));
        }

        Ok(group(rows, &first_col(&schemas)))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let filter = format!("schema_name = {} AND table_name = {}", s(&schema_of(obj)), s(&obj.name));
        let mut st = Structure::default();
        let pk = q
            .query(&format!("SELECT unnest(constraint_column_names) FROM duckdb_constraints() WHERE {filter} AND constraint_type = 'PRIMARY KEY'"))
            .await
            .map(|o| first_col(&o))
            .unwrap_or_default();
        let cols = q.query(&format!("SELECT column_name, data_type, is_nullable, column_default, comment FROM duckdb_columns() WHERE {filter} ORDER BY column_index")).await?;
        for i in 0..cols.rows.len() {
            let name = cell(&cols, i, 0);
            st.columns.push(ColumnInfo {
                primary: pk.contains(&name),
                name,
                type_name: cell(&cols, i, 1),
                nullable: truthy(&cell(&cols, i, 2)),
                default: opt(&cols, i, 3),
                comment: opt(&cols, i, 4),
                extra: None,
            });
        }

        if !pk.is_empty() {
            st.indexes.push(IndexInfo { name: "PRIMARY KEY".into(), columns: pk, unique: true, primary: true, method: None, def: None });
        }

        let idx = q.query(&format!("SELECT index_name, is_unique, expressions, sql FROM duckdb_indexes() WHERE {filter}")).await;
        if let Ok(idx) = idx {
            for i in 0..idx.rows.len() {
                let sql = cell(&idx, i, 3);
                let at = sql.find(" ON ").unwrap_or(0);
                st.indexes.push(IndexInfo { name: cell(&idx, i, 0), columns: paren_list(&sql, at), unique: truthy(&cell(&idx, i, 1)), primary: false, method: None, def: None });
            }
        }

        let ddl_sql = match obj.kind {
            ObjKind::View => format!("SELECT sql FROM duckdb_views() WHERE schema_name = {} AND view_name = {}", s(&schema_of(obj)), s(&obj.name)),
            _ => format!("SELECT sql FROM duckdb_tables() WHERE {filter}"),
        };
        st.ddl = q.query(&ddl_sql).await.ok().and_then(|o| opt(&o, 0, 0));

        Ok(st)
    }
}

pub struct MsSql;

#[async_trait]
impl Catalog for MsSql {
    async fn databases(&self, q: &dyn Query) -> Result<Vec<String>> {
        let out = q.query("SELECT name FROM sys.databases ORDER BY name").await?;

        Ok(first_col(&out))
    }

    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let out = q
            .query(
                "SELECT s.name, o.name, RTRIM(o.type), p.rows FROM sys.objects o JOIN sys.schemas s ON s.schema_id = o.schema_id \
                 LEFT JOIN (SELECT object_id, SUM(rows) AS rows FROM sys.partitions WHERE index_id IN (0, 1) GROUP BY object_id) p ON p.object_id = o.object_id \
                 WHERE o.type IN ('U','V','P','FN','IF','TF','SO') AND o.is_ms_shipped = 0 ORDER BY 1, 2",
            )
            .await?;
        let schemas = q
            .query("SELECT name FROM sys.schemas WHERE name NOT IN ('guest','INFORMATION_SCHEMA','sys') AND name NOT LIKE 'db\\_%' ESCAPE '\\' ORDER BY 1")
            .await?;
        let mut rows = Vec::new();
        for i in 0..out.rows.len() {
            let kind = match cell(&out, i, 2).as_str() {
                "V" => ObjKind::View,
                "P" => ObjKind::Procedure,
                "FN" | "IF" | "TF" => ObjKind::Function,
                "SO" => ObjKind::Sequence,
                _ => ObjKind::Table,
            };
            rows.push(obj(&cell(&out, i, 0), &cell(&out, i, 1), kind, cell(&out, i, 3).parse().ok()));
        }

        Ok(group(rows, &first_col(&schemas)))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let full = s(&Dialect::MSSQL.table(obj));
        let mut st = Structure::default();
        let def = q.query(&format!("SELECT OBJECT_DEFINITION(OBJECT_ID({full}))")).await.ok().and_then(|o| opt(&o, 0, 0));
        if !matches!(obj.kind, ObjKind::Table) {
            st.ddl = def;
        }

        if matches!(obj.kind, ObjKind::Function | ObjKind::Procedure | ObjKind::Sequence) {
            return Ok(st);
        }

        let idx = q
            .query(&format!(
                "SELECT i.name, i.is_unique, i.is_primary_key, i.type_desc, c.name FROM sys.indexes i \
                 JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
                 JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id \
                 WHERE i.object_id = OBJECT_ID({full}) AND i.name IS NOT NULL ORDER BY i.is_primary_key DESC, i.name, ic.key_ordinal"
            ))
            .await?;
        for i in 0..idx.rows.len() {
            let name = cell(&idx, i, 0);
            if st.indexes.last().map(|l| l.name != name).unwrap_or(true) {
                st.indexes.push(IndexInfo {
                    unique: truthy(&cell(&idx, i, 1)),
                    primary: truthy(&cell(&idx, i, 2)),
                    method: opt(&idx, i, 3).map(|m| m.to_lowercase()),
                    def: None,
                    name,
                    columns: Vec::new(),
                });
            }

            if let Some(last) = st.indexes.last_mut() {
                last.columns.push(cell(&idx, i, 4));
            }
        }

        let pk = st.primary_key();
        let cols = q
            .query(&format!(
                "SELECT c.name, TYPE_NAME(c.user_type_id) + CASE WHEN TYPE_NAME(c.user_type_id) IN ('varchar','nvarchar','char','nchar','varbinary','binary') \
                 THEN '(' + CASE WHEN c.max_length = -1 THEN 'max' WHEN TYPE_NAME(c.user_type_id) LIKE 'n%' THEN CAST(c.max_length / 2 AS varchar) ELSE CAST(c.max_length AS varchar) END + ')' \
                 WHEN TYPE_NAME(c.user_type_id) IN ('decimal','numeric') THEN '(' + CAST(c.precision AS varchar) + ',' + CAST(c.scale AS varchar) + ')' ELSE '' END, \
                 c.is_nullable, OBJECT_DEFINITION(c.default_object_id), CASE WHEN c.is_identity = 1 THEN 'identity' END \
                 FROM sys.columns c WHERE c.object_id = OBJECT_ID({full}) ORDER BY c.column_id"
            ))
            .await?;
        for i in 0..cols.rows.len() {
            let name = cell(&cols, i, 0);
            st.columns.push(ColumnInfo {
                primary: pk.contains(&name),
                name,
                type_name: cell(&cols, i, 1),
                nullable: truthy(&cell(&cols, i, 2)),
                default: opt(&cols, i, 3),
                extra: opt(&cols, i, 4),
                comment: None,
            });
        }

        let fks = q
            .query(&format!(
                "SELECT f.name, pc.name, OBJECT_SCHEMA_NAME(f.referenced_object_id) + '.' + OBJECT_NAME(f.referenced_object_id), rc.name, f.delete_referential_action_desc \
                 FROM sys.foreign_keys f JOIN sys.foreign_key_columns fc ON fc.constraint_object_id = f.object_id \
                 JOIN sys.columns pc ON pc.object_id = fc.parent_object_id AND pc.column_id = fc.parent_column_id \
                 JOIN sys.columns rc ON rc.object_id = fc.referenced_object_id AND rc.column_id = fc.referenced_column_id \
                 WHERE f.parent_object_id = OBJECT_ID({full}) ORDER BY f.name, fc.constraint_column_id"
            ))
            .await;
        if let Ok(fks) = fks {
            st.foreign_keys = collect_fks(&fks);
        }

        if obj.kind == ObjKind::Table {
            st.ddl = Some(build_ddl(&Dialect::MSSQL, obj, &st));
        }

        Ok(st)
    }

    fn writes(&self) -> Writes {
        Writes::Tx("BEGIN TRANSACTION", "COMMIT", "IF @@TRANCOUNT > 0 ROLLBACK")
    }
}

pub struct ClickHouse;

#[async_trait]
impl Catalog for ClickHouse {
    async fn databases(&self, q: &dyn Query) -> Result<Vec<String>> {
        let out = q.query("SELECT name FROM system.databases ORDER BY name").await?;

        Ok(first_col(&out))
    }

    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let out = q
            .query("SELECT database, name, engine, total_rows FROM system.tables WHERE database = currentDatabase() AND NOT is_temporary ORDER BY name")
            .await?;
        let mut rows = Vec::new();
        for i in 0..out.rows.len() {
            let engine = cell(&out, i, 2);
            let kind = match engine.as_str() {
                "View" | "LiveView" | "WindowView" => ObjKind::View,
                "MaterializedView" => ObjKind::MatView,
                _ => ObjKind::Table,
            };
            let mut item = obj(&cell(&out, i, 0), &cell(&out, i, 1), kind, cell(&out, i, 3).parse().ok());
            item.1.detail = Some(engine);
            rows.push(item);
        }

        let current = q.query("SELECT currentDatabase()").await.map(|o| first_col(&o)).unwrap_or_default();

        Ok(group(rows, &current))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let mut st = Structure::default();
        let cols = q
            .query(&format!(
                "SELECT name, type, default_kind, default_expression, is_in_primary_key, comment, is_in_sorting_key FROM system.columns WHERE database = {} AND table = {} ORDER BY position",
                s(&schema_of(obj)),
                s(&obj.name)
            ))
            .await?;
        for i in 0..cols.rows.len() {
            let t = cell(&cols, i, 1);
            st.columns.push(ColumnInfo {
                name: cell(&cols, i, 0),
                nullable: t.starts_with("Nullable("),
                type_name: t,
                default: opt(&cols, i, 3).filter(|d| !d.is_empty()),
                primary: cell(&cols, i, 4) == "1",
                comment: opt(&cols, i, 5).filter(|c| !c.is_empty()),
                extra: opt(&cols, i, 2).filter(|k| !k.is_empty()),
            });
        }

        let sorting: Vec<String> = (0..cols.rows.len()).filter(|i| cell(&cols, *i, 6) == "1").map(|i| cell(&cols, i, 0)).collect();
        if !sorting.is_empty() {
            st.indexes.push(IndexInfo { name: "ORDER BY".into(), columns: sorting, unique: false, primary: false, method: Some("sorting key".into()), def: None });
        }

        st.ddl = q.query(&format!("SHOW CREATE TABLE {}", Dialect::CLICKHOUSE.table(obj))).await.ok().and_then(|o| opt(&o, 0, 0));

        Ok(st)
    }

    fn writes(&self) -> Writes {
        Writes::No
    }
}

pub struct Cassandra;

#[async_trait]
impl Catalog for Cassandra {
    async fn tree(&self, q: &dyn Query) -> Result<Vec<SchemaNode>> {
        let ks = q.query("SELECT keyspace_name FROM system_schema.keyspaces").await?;
        let user: Vec<String> = first_col(&ks).into_iter().filter(|k| !k.starts_with("system")).collect();
        let tables = q.query("SELECT keyspace_name, table_name FROM system_schema.tables").await?;
        let views = q.query("SELECT keyspace_name, view_name FROM system_schema.views").await?;
        let mut rows = Vec::new();
        for (out, kind) in [(&tables, ObjKind::Table), (&views, ObjKind::MatView)] {
            for i in 0..out.rows.len() {
                rows.push(obj(&cell(out, i, 0), &cell(out, i, 1), kind, None));
            }
        }

        rows.retain(|(k, _)| user.contains(k));
        rows.sort_by(|a, b| (&a.0, &a.1.obj.name).cmp(&(&b.0, &b.1.obj.name)));

        Ok(group(rows, &user))
    }

    async fn structure(&self, q: &dyn Query, obj: &ObjRef) -> Result<Structure> {
        let mut st = Structure::default();
        let filter = format!("keyspace_name = {} AND table_name = {}", s(&schema_of(obj)), s(&obj.name));
        let cols = q.query(&format!("SELECT column_name, type, kind, position, clustering_order FROM system_schema.columns WHERE {filter}")).await?;
        let mut items: Vec<(u8, i64, ColumnInfo)> = Vec::new();
        for i in 0..cols.rows.len() {
            let kind = cell(&cols, i, 2);
            let rank = match kind.as_str() {
                "partition_key" => 0,
                "clustering" => 1,
                "static" => 2,
                _ => 3,
            };
            let info = ColumnInfo {
                name: cell(&cols, i, 0),
                type_name: cell(&cols, i, 1),
                nullable: rank > 1,
                primary: rank < 2,
                extra: Some(kind.replace('_', " ")).filter(|_| rank < 3),
                ..Default::default()
            };
            items.push((rank, cell(&cols, i, 3).parse().unwrap_or(0), info));
        }

        items.sort_by(|a, b| (a.0, a.1, &a.2.name).cmp(&(b.0, b.1, &b.2.name)));
        st.columns = items.into_iter().map(|(_, _, c)| c).collect();
        let pk = st.primary_key();
        st.indexes.push(IndexInfo { name: "PRIMARY KEY".into(), columns: pk, unique: true, primary: true, method: None, def: None });

        let idx = q.query(&format!("SELECT index_name, kind, options FROM system_schema.indexes WHERE {filter}")).await;
        if let Ok(idx) = idx {
            for i in 0..idx.rows.len() {
                let target = cell(&idx, i, 2).split("target").nth(1).unwrap_or("").trim_matches(|c: char| !c.is_alphanumeric() && c != '_').to_string();
                st.indexes.push(IndexInfo { name: cell(&idx, i, 0), columns: vec![target], unique: false, primary: false, method: opt(&idx, i, 1), def: None });
            }
        }

        st.ddl = Some(build_ddl(&Dialect::CQL, obj, &st).replace(" NOT NULL", ""));

        Ok(st)
    }

    fn writes(&self) -> Writes {
        Writes::Plain
    }
}

pub static POSTGRES: Postgres = Postgres;
pub static MYSQL: MySql = MySql;
pub static SQLITE: Sqlite = Sqlite { tx: true };
pub static SQLITE_NO_TX: Sqlite = Sqlite { tx: false };
pub static DUCKDB: DuckDb = DuckDb;
pub static MSSQL: MsSql = MsSql;
pub static CLICKHOUSE: ClickHouse = ClickHouse;
pub static CASSANDRA: Cassandra = Cassandra;
