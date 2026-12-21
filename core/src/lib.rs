pub mod catalog;
pub mod drivers;
pub mod engine;
pub mod model;
pub mod sql;
pub mod url;
pub mod value;

use std::time::Instant;

use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use tokio::sync::Mutex;

pub use engine::{ConnConfig, Engine, Family, Field, Tag};
pub use model::*;
pub use sql::Dialect;

#[derive(Clone, Debug, Default)]
pub struct Batch {
    pub outputs: Vec<Output>,
    pub error: Option<String>,
    pub failed: Option<String>,
}

#[async_trait]
pub trait Driver: Send + Sync {
    fn engine(&self) -> Engine;

    fn dialect(&self) -> Option<Dialect> {
        None
    }

    fn writes(&self, script: &str) -> bool {
        sql::has_write(script, self.dialect())
    }

    async fn run(&self, script: &str) -> Batch;

    async fn databases(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn tree(&self) -> Result<Vec<SchemaNode>>;

    async fn structure(&self, obj: &ObjRef) -> Result<Structure>;

    async fn browse(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Output>;

    async fn count(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Option<u64>>;

    async fn apply(&self, obj: &ObjRef, edits: &[Edit], st: &Structure) -> Result<u64>;

    fn editable(&self, _obj: &ObjRef, st: &Structure) -> bool {
        !st.primary_key().is_empty()
    }
}

#[async_trait]
pub trait SqlConn: Send {
    async fn exec(&mut self, sql: &str) -> Result<Output>;
}

pub struct SqlDriver<C: SqlConn> {
    pub engine: Engine,
    pub dialect: Dialect,
    pub conn: Mutex<C>,
    pub catalog: &'static (dyn catalog::Catalog + Sync),
}

impl<C: SqlConn> SqlDriver<C> {
    pub fn new(engine: Engine, dialect: Dialect, conn: C, catalog: &'static (dyn catalog::Catalog + Sync)) -> Self {
        SqlDriver { engine, dialect, conn: Mutex::new(conn), catalog }
    }

    pub async fn exec_many(&self, stmts: &[String]) -> Batch {
        let mut conn = self.conn.lock().await;
        let mut batch = Batch::default();
        for s in stmts {
            let t = Instant::now();
            match conn.exec(s).await {
                Ok(mut out) => {
                    out.elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
                    out.statement = s.clone();
                    batch.outputs.push(out);
                }
                Err(e) => {
                    batch.error = Some(clean_error(&e));
                    batch.failed = Some(s.clone());

                    return batch;
                }
            }
        }

        batch
    }

    pub async fn query(&self, sql: &str) -> Result<Output> {
        let batch = self.exec_many(&[sql.to_string()]).await;
        if let Some(e) = batch.error {
            return Err(anyhow!(e));
        }

        batch.outputs.into_iter().next().ok_or_else(|| anyhow!("no result"))
    }
}

pub fn kinds_of(st: &Structure) -> impl Fn(&str) -> Kind + '_ {
    move |name: &str| {
        st.columns
            .iter()
            .find(|c| c.name == name)
            .map(|c| Kind::from_type(&c.type_name))
            .unwrap_or(Kind::Text)
    }
}

#[async_trait]
impl<C: SqlConn + 'static> Driver for SqlDriver<C> {
    fn engine(&self) -> Engine {
        self.engine
    }

    fn dialect(&self) -> Option<Dialect> {
        Some(self.dialect)
    }

    async fn run(&self, script: &str) -> Batch {
        let stmts: Vec<String> = self.dialect.split(script).into_iter().map(|(s, e)| script[s..e].to_string()).collect();

        self.exec_many(&stmts).await
    }

    async fn databases(&self) -> Result<Vec<String>> {
        self.catalog.databases(self).await
    }

    async fn tree(&self) -> Result<Vec<SchemaNode>> {
        self.catalog.tree(self).await
    }

    async fn structure(&self, obj: &ObjRef) -> Result<Structure> {
        self.catalog.structure(self, obj).await
    }

    async fn browse(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Output> {
        let kinds = kinds_of(st);
        let req = stable_order(req, st);
        let sql = self.dialect.select(obj, &req, &kinds);
        let mut out = self.query(&sql).await?;
        if self.dialect.paging == sql::Paging::LimitOnly {
            let skip = (req.offset as usize).min(out.rows.len());
            out.rows.drain(..skip);
        }

        Ok(out)
    }

    async fn count(&self, obj: &ObjRef, req: &Browse, st: &Structure) -> Result<Option<u64>> {
        let kinds = kinds_of(st);
        let out = self.query(&self.dialect.count(obj, req, &kinds)).await?;
        let n = out.rows.first().and_then(|r| r.first().cloned().flatten()).and_then(|v| v.parse::<u64>().ok());

        Ok(n)
    }

    async fn apply(&self, obj: &ObjRef, edits: &[Edit], st: &Structure) -> Result<u64> {
        if let Some((col, _)) = edits.iter().flat_map(Edit::cells).find(|(_, v)| value::is_clipped(v)) {
            bail!("{col} holds more than 4 KB of binary data, which is too long to save from here");
        }

        let kinds = kinds_of(st);
        let mut stmts: Vec<String> = edits.iter().map(|e| self.dialect.edit(obj, e, &kinds)).collect();
        let tx = self.catalog.transaction();
        if let Some((begin, _, _)) = tx {
            stmts.insert(0, begin.to_string());
        }

        if let Some((_, commit, _)) = tx {
            stmts.push(commit.to_string());
        }

        let batch = self.exec_many(&stmts).await;
        if let Some(e) = batch.error {
            if let Some((_, _, rollback)) = tx {
                self.exec_many(&[rollback.to_string()]).await;
            }

            return Err(anyhow!("{e}\n\n{}", batch.failed.unwrap_or_default()));
        }

        Ok(batch.outputs.iter().filter_map(|o| o.affected).sum())
    }

    fn editable(&self, obj: &ObjRef, st: &Structure) -> bool {
        obj.kind == ObjKind::Table && !st.primary_key().is_empty() && self.catalog.writes() != catalog::Writes::No
    }
}

fn stable_order(req: &Browse, st: &Structure) -> Browse {
    let mut req = req.clone();
    if req.sort.is_empty() {
        req.sort = st.primary_key().into_iter().map(|k| (k, true)).collect();
    }

    req
}

pub fn clean_error(e: &anyhow::Error) -> String {
    let mut msg = format!("{e:#}");
    for prefix in ["db error: ", "error returned from database: "] {
        if let Some(rest) = msg.strip_prefix(prefix) {
            msg = rest.to_string();
        }
    }

    if let Some(rest) = msg.strip_prefix("Kind: ") {
        let end = rest.find(", labels:").unwrap_or(rest.len());
        msg = rest[..end].trim_end_matches('.').to_string();
    }

    msg
}

pub async fn connect(cfg: &ConnConfig) -> Result<Box<dyn Driver>> {
    drivers::connect(cfg).await
}
