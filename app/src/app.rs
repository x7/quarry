use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use egui::{Align2, Color32, Id, Key, Modifiers, Rect, Sense, Stroke, Ui, pos2, vec2};
use quarry_core::{ConnConfig, Driver, Engine, Filter, Obj, ObjRef, Output, SchemaNode, Structure, Tag};

use crate::bridge::Bridge;
use crate::editor::{Lang, Words, keywords};
use crate::home::{Home, Probe};
use crate::palette::{Item, Palette};
use crate::query::{QueryEnv, QueryTab};
use crate::store::Store;
use crate::table::{Env, TableTab};
use crate::theme::{Face, Theme, UI, clipped, paint};
use crate::widgets::{Icon, icon, icon_button};

#[derive(Clone, Debug)]
pub enum Cmd {
    Connect(ConnConfig),
    Test(ConnConfig),
    SaveConn(ConnConfig),
    DeleteConn(String),
    CloseForm,
    Open(ObjRef, usize),
    OpenFiltered(ObjRef, Filter),
    QueryObject(ObjRef),
    NewQuery(Option<String>),
    RefreshTree,
    Reload,
    Commit,
    Export,
    Copy(String),
    Run(String),
    Stop,
    SaveDraft,
    SelectionChanged,
    SwitchSession(u64),
    CloseSession(u64),
    Home,
    SwitchDatabase(String),
    CloseTab(u64),
    ActivateTab(u64),
    ToggleTheme,
    Palette,
}

pub fn pick<T>(cond: bool, a: T, b: T) -> T {
    match cond {
        true => a,
        false => b,
    }
}

pub enum Status {
    Connecting,
    Ready,
    Failed(String),
}

pub enum Body {
    Table(Box<TableTab>),
    Query(Box<QueryTab>),
}

pub struct Tab {
    pub id: u64,
    pub body: Body,
}

impl Tab {
    fn title(&self) -> String {
        match &self.body {
            Body::Table(t) => t.title(),
            Body::Query(q) => q.title.clone(),
        }
    }

    fn dirty(&self) -> bool {
        match &self.body {
            Body::Table(t) => !t.changes.is_empty(),
            Body::Query(q) => q.running.is_some(),
        }
    }
}

pub struct Session {
    pub id: u64,
    pub cfg: ConnConfig,
    pub driver: Option<Arc<dyn Driver>>,
    pub status: Status,
    pub tree: Vec<SchemaNode>,
    pub tree_loading: bool,
    pub tree_err: Option<String>,
    pub databases: Vec<String>,
    pub tabs: Vec<Tab>,
    pub active: Option<u64>,
    pub collapsed: HashSet<String>,
    pub filter: String,
    pub words: Words,
    queries: usize,
}

impl Session {
    fn active_tab(&mut self) -> Option<&mut Tab> {
        let id = self.active?;

        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn selected(&self) -> Option<&ObjRef> {
        let id = self.active?;
        match &self.tabs.iter().find(|t| t.id == id)?.body {
            Body::Table(t) => Some(&t.obj),
            Body::Query(_) => None,
        }
    }
}

pub struct App {
    pub th: Theme,
    pub store: Store,
    pub bridge: Bridge,
    pub sessions: Vec<Session>,
    pub current: Option<u64>,
    pub home: Home,
    pub palette: Option<Palette>,
    toasts: Vec<(String, bool, f64)>,
    next: u64,
    dirty: bool,
    last_save: f64,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        crate::theme::install_fonts(&cc.egui_ctx);
        let store = Store::load();
        let th = Theme::get(!store.prefs.light);
        th.apply(&cc.egui_ctx);
        let bridge = Bridge::new(cc.egui_ctx.clone());
        let mut app = App { th, store, bridge, sessions: Vec::new(), current: None, home: Home::default(), palette: None, toasts: Vec::new(), next: 1, dirty: false, last_save: 0.0 };
        if let Ok(id) = std::env::var("QUARRY_CONNECT") {
            let cfg = app.store.connections.iter().find(|c| c.id == id || c.name == id).cloned();
            if let Some(c) = cfg {
                app.connect(c);
            }
        }

        app
    }

    fn id(&mut self) -> u64 {
        self.next += 1;

        self.next
    }

    pub fn toast(&mut self, msg: impl Into<String>, error: bool) {
        self.toasts.push((msg.into(), error, 0.0));
    }

    fn session(&mut self, sid: u64) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id == sid)
    }

    fn tab(&mut self, sid: u64, tid: u64) -> Option<&mut Tab> {
        self.session(sid)?.tabs.iter_mut().find(|t| t.id == tid)
    }

    fn table(&mut self, sid: u64, tid: u64) -> Option<&mut TableTab> {
        match &mut self.tab(sid, tid)?.body {
            Body::Table(t) => Some(t),
            Body::Query(_) => None,
        }
    }

    fn query(&mut self, sid: u64, tid: u64) -> Option<&mut QueryTab> {
        match &mut self.tab(sid, tid)?.body {
            Body::Query(q) => Some(q),
            Body::Table(_) => None,
        }
    }

    fn driver(&self, sid: u64) -> Option<Arc<dyn Driver>> {
        self.sessions.iter().find(|s| s.id == sid)?.driver.clone()
    }

    fn connect(&mut self, cfg: ConnConfig) {
        if let Some(s) = self.sessions.iter().find(|s| s.cfg.id == cfg.id && matches!(s.status, Status::Ready)) {
            self.current = Some(s.id);

            return;
        }

        self.sessions.retain(|s| s.cfg.id != cfg.id);
        let sid = self.id();
        let session = Session {
            id: sid,
            cfg: cfg.clone(),
            driver: None,
            status: Status::Connecting,
            tree: Vec::new(),
            tree_loading: false,
            tree_err: None,
            databases: Vec::new(),
            tabs: Vec::new(),
            active: None,
            collapsed: HashSet::new(),
            filter: String::new(),
            words: Words { keywords: keywords(Lang::of(cfg.engine)).into_iter().map(str::to_string).collect(), ..Default::default() },
            queries: 0,
        };
        self.sessions.push(session);
        self.current = Some(sid);
        self.home.connecting = Some(cfg.id.clone());
        self.bridge.spawn(async move { quarry_core::connect(&cfg).await }, move |app, res| app.on_connect(sid, res));
    }

    fn on_connect(&mut self, sid: u64, res: anyhow::Result<Box<dyn Driver>>) {
        self.home.connecting = None;
        let draft = self.store.drafts.clone();
        let s = match self.session(sid) {
            Some(s) => s,
            None => return,
        };
        match res {
            Ok(d) => {
                s.driver = Some(Arc::from(d));
                s.status = Status::Ready;
                let draft_sql = draft.get(&s.cfg.id).cloned();
                if let Some(sql) = draft_sql.filter(|t| !t.trim().is_empty()) {
                    self.new_query(sid, Some(sql));
                }

                self.load_tree(sid);
                self.load_databases(sid);
            }
            Err(e) => s.status = Status::Failed(quarry_core::clean_error(&e)),
        }
    }

    fn load_tree(&mut self, sid: u64) {
        let d = match self.driver(sid) {
            Some(d) => d,
            None => return,
        };
        if let Some(s) = self.session(sid) {
            s.tree_loading = true;
        }

        self.bridge.spawn(async move { d.tree().await }, move |app, res| {
            let s = match app.session(sid) {
                Some(s) => s,
                None => return,
            };
            s.tree_loading = false;
            match res {
                Ok(tree) => {
                    s.words.tables = tree.iter().flat_map(|n| n.objects.iter().filter(|o| o.obj.kind.browsable()).map(|o| o.obj.name.clone())).collect();
                    s.tree = tree;
                    s.tree_err = None;
                }
                Err(e) => s.tree_err = Some(quarry_core::clean_error(&e)),
            }
        });
    }

    fn load_databases(&mut self, sid: u64) {
        let d = match self.driver(sid) {
            Some(d) => d,
            None => return,
        };
        self.bridge.spawn(async move { d.databases().await }, move |app, res| {
            if let (Some(s), Ok(list)) = (app.session(sid), res) {
                s.databases = list;
            }
        });
    }

    fn open(&mut self, sid: u64, obj: ObjRef, view: usize) {
        let page = self.store.prefs.page_size;
        let s = match self.session(sid) {
            Some(s) => s,
            None => return,
        };
        if let Some(t) = s.tabs.iter_mut().find(|t| matches!(&t.body, Body::Table(tt) if tt.obj == obj)) {
            if let Body::Table(tt) = &mut t.body {
                tt.view = view;
            }

            s.active = Some(t.id);

            return;
        }

        let view = match obj.kind.browsable() {
            true => view,
            false => 2,
        };
        let tid = self.id();
        let tab = TableTab::new(obj.clone(), page, view);
        if let Some(s) = self.session(sid) {
            s.tabs.push(Tab { id: tid, body: Body::Table(Box::new(tab)) });
            s.active = Some(tid);
        }

        self.load_structure(sid, tid, obj);
    }

    fn open_filtered(&mut self, sid: u64, obj: ObjRef, f: Filter) {
        let obj = self.session(sid).and_then(|s| find_obj(&s.tree, &obj)).unwrap_or(obj);
        self.open(sid, obj.clone(), 0);
        let s = match self.session(sid) {
            Some(s) => s,
            None => return,
        };
        let tid = match s.active {
            Some(t) => t,
            None => return,
        };
        let t = match self.table(sid, tid) {
            Some(t) => t,
            None => return,
        };
        t.filters = vec![f.clone()];
        t.req.filters = vec![f];
        t.req.offset = 0;
        t.filter_open = true;
        t.total = None;
        if t.st.is_some() {
            self.reload(sid, tid);
        }
    }

    fn load_structure(&mut self, sid: u64, tid: u64, obj: ObjRef) {
        let d = match self.driver(sid) {
            Some(d) => d,
            None => return,
        };
        self.bridge.spawn(async move { d.structure(&obj).await }, move |app, res| app.on_structure(sid, tid, res));
    }

    fn on_structure(&mut self, sid: u64, tid: u64, res: anyhow::Result<Structure>) {
        let d = self.driver(sid);
        let read_only = self.session(sid).map(|s| s.cfg.read_only).unwrap_or(true);
        let st = match res {
            Ok(st) => st,
            Err(e) => {
                if let Some(t) = self.table(sid, tid) {
                    t.err = Some(quarry_core::clean_error(&e));
                    t.loading = false;
                    t.st = Some(Structure::default());
                }

                return;
            }
        };
        let cols: Vec<(String, String)> = match self.table(sid, tid) {
            Some(t) => st.columns.iter().map(|c| (t.obj.name.clone(), c.name.clone())).collect(),
            None => return,
        };
        if let Some(s) = self.session(sid) {
            s.words.columns.retain(|(t, _)| !cols.iter().any(|(tt, _)| tt == t));
            s.words.columns.extend(cols);
        }

        let t = match self.table(sid, tid) {
            Some(t) => t,
            None => return,
        };
        t.editable = !read_only && d.as_ref().is_some_and(|d| d.editable(&t.obj, &st));
        t.st = Some(st);
        if t.obj.kind.browsable() {
            self.reload(sid, tid);
        }
    }

    fn reload(&mut self, sid: u64, tid: u64) {
        let d = match self.driver(sid) {
            Some(d) => d,
            None => return,
        };
        let t = match self.table(sid, tid) {
            Some(t) => t,
            None => return,
        };
        let (obj, req, st) = (t.obj.clone(), t.req.clone(), t.st.clone().unwrap_or_default());
        t.loading = true;
        t.err = None;
        let need_count = t.total.is_none();
        let started = Instant::now();
        let d2 = d.clone();
        let (o2, r2, s2) = (obj.clone(), req.clone(), st.clone());
        self.bridge.spawn(async move { d.browse(&obj, &req, &st).await }, move |app, res| {
            let client_sort = app.session(sid).map(|s| client_sort(s.cfg.engine)).unwrap_or(false);
            let t = match app.table(sid, tid) {
                Some(t) => t,
                None => return,
            };
            t.loading = false;
            t.elapsed = started.elapsed().as_secs_f64() * 1000.0;
            match res {
                Ok(out) => {
                    let widths_ok = t.data.as_ref().is_some_and(|d| d.columns.len() == out.columns.len());
                    t.data = Some(out);
                    t.changes = Default::default();
                    t.err = None;
                    if !widths_ok {
                        t.grid.reset();
                    }

                    if client_sort && !t.req.sort.is_empty() {
                        crate::table::sort_locally(t);
                    }
                }
                Err(e) => t.err = Some(quarry_core::clean_error(&e)),
            }
        });

        if need_count {
            self.bridge.spawn(async move { d2.count(&o2, &r2, &s2).await }, move |app, res| {
                if let (Some(t), Ok(n)) = (app.table(sid, tid), res) {
                    t.total = n;
                }
            });
        }
    }

    fn commit(&mut self, sid: u64, tid: u64) {
        let d = match self.driver(sid) {
            Some(d) => d,
            None => return,
        };
        let t = match self.table(sid, tid) {
            Some(t) => t,
            None => return,
        };
        let edits = t.build_edits();
        if edits.is_empty() || t.busy {
            return;
        }

        t.busy = true;
        let (obj, st) = (t.obj.clone(), t.st.clone().unwrap_or_default());
        let n = edits.len();
        self.bridge.spawn(async move { d.apply(&obj, &edits, &st).await }, move |app, res| {
            if let Some(t) = app.table(sid, tid) {
                t.busy = false;
            }

            match res {
                Ok(_) => {
                    let label = pick(n == 1, "change", "changes");
                    app.toast(format!("Saved {n} {label}"), false);
                    if let Some(t) = app.table(sid, tid) {
                        t.total = None;
                    }

                    app.reload(sid, tid);
                }
                Err(e) => app.toast(quarry_core::clean_error(&e), true),
            }
        });
    }

    fn new_query(&mut self, sid: u64, sql: Option<String>) {
        let tid = self.id();
        let s = match self.session(sid) {
            Some(s) => s,
            None => return,
        };
        s.queries += 1;
        let title = match s.queries {
            1 => "Query".to_string(),
            n => format!("Query {n}"),
        };
        let lang = Lang::of(s.cfg.engine);
        let lang = match (s.cfg.engine, sql.as_deref().map(|q| q.trim_start().split_whitespace().next().unwrap_or("").to_ascii_uppercase())) {
            (Engine::Elasticsearch, Some(w)) if ["GET", "POST", "PUT", "DELETE"].contains(&w.as_str()) => Lang::Console,
            _ => lang,
        };
        let text = sql.unwrap_or_default();
        s.tabs.push(Tab { id: tid, body: Body::Query(Box::new(QueryTab::new(title, text, lang))) });
        s.active = Some(tid);
    }

    fn run(&mut self, sid: u64, tid: u64, sql: String) {
        let d = match self.driver(sid) {
            Some(d) => d,
            None => return,
        };
        if sql.trim().is_empty() {
            return;
        }

        let read_only = self.session(sid).map(|s| s.cfg.read_only).unwrap_or(false);
        if read_only && quarry_core::sql::has_write(&sql, d.dialect()) {
            self.toast("This connection is read-only", true);

            return;
        }

        let conn_id = self.session(sid).map(|s| s.cfg.id.clone()).unwrap_or_default();
        let q = match self.query(sid, tid) {
            Some(q) => q,
            None => return,
        };
        if q.running.is_some() {
            return;
        }

        q.ran = sql.clone();
        let started = Instant::now();
        let script = sql.clone();
        let handle = self.bridge.spawn(async move { d.run(&script).await }, move |app, batch| {
            let ok = batch.error.is_none();
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            app.store.remember(&conn_id, sql.trim(), ok, ms);
            app.dirty = true;
            let changed_schema = batch.outputs.iter().any(|o| matches!(quarry_core::sql::first_word(&o.statement).as_str(), "CREATE" | "DROP" | "ALTER" | "RENAME"));
            if let Some(q) = app.query(sid, tid) {
                q.running = None;
                q.result = 0;
                q.grid.reset();
                q.batch = Some(batch);
            }

            if changed_schema {
                app.load_tree(sid);
            }
        });

        if let Some(q) = self.query(sid, tid) {
            q.running = Some((handle, started));
        }
    }

    fn redis_detail(&mut self, sid: u64, tid: u64) {
        let d = match self.driver(sid) {
            Some(d) if d.engine() == Engine::Redis => d,
            _ => return,
        };
        let t = match self.table(sid, tid) {
            Some(t) => t,
            None => return,
        };
        let row = match (t.grid.sel, &t.data) {
            (Some(s), Some(data)) if s.head.0 < data.rows.len() => data.rows[s.head.0].clone(),
            _ => return,
        };
        let key = row.first().cloned().flatten().unwrap_or_default();
        let kind = row.get(1).cloned().flatten().unwrap_or_default();
        if t.detail_key.as_deref() == Some(key.as_str()) {
            return;
        }

        t.detail_key = Some(key.clone());
        t.detail = None;
        let quoted = format!("\"{}\"", key.replace('\\', "\\\\").replace('"', "\\\""));
        let cmd = match kind.as_str() {
            "hash" => format!("HGETALL {quoted}"),
            "list" => format!("LRANGE {quoted} 0 499"),
            "set" => format!("SMEMBERS {quoted}"),
            "zset" => format!("ZRANGE {quoted} 0 499 WITHSCORES"),
            "stream" => format!("XREVRANGE {quoted} + - COUNT 200"),
            _ => return,
        };
        self.bridge.spawn(async move { d.run(&cmd).await }, move |app, batch| {
            if let Some(t) = app.table(sid, tid) {
                t.detail = batch.outputs.into_iter().next();
                t.detail_grid.reset();
            }
        });
    }

    fn export(&mut self, sid: u64, tid: u64) {
        let (out, name): (Option<Output>, String) = match self.tab(sid, tid).map(|t| &t.body) {
            Some(Body::Table(t)) => (t.data.clone(), t.obj.name.clone()),
            Some(Body::Query(q)) => (q.current_output().cloned(), "result".to_string()),
            None => (None, String::new()),
        };
        let out = match out {
            Some(o) if o.has_grid() => o,
            _ => {
                self.toast("Nothing to export", true);

                return;
            }
        };
        let path = rfd::FileDialog::new().set_file_name(format!("{name}.csv")).add_filter("CSV", &["csv"]).add_filter("JSON", &["json"]).add_filter("SQL", &["sql"]).save_file();
        let path = match path {
            Some(p) => p,
            None => return,
        };
        let block = crate::export::block(&out, None);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("csv").to_ascii_lowercase();
        if ext == "sql" && block.rows.iter().flatten().any(quarry_core::value::is_clipped) {
            self.toast("Some binary values are over 4 KB and can't be exported as SQL", true);

            return;
        }

        let dialect = self.driver(sid).and_then(|d| d.dialect()).unwrap_or(quarry_core::Dialect::POSTGRES);
        let body = match ext.as_str() {
            "json" => crate::export::json(&block),
            "sql" => crate::export::inserts(&block, &dialect, &dialect.ident(&name)),
            _ => crate::export::csv(&block),
        };
        match std::fs::write(&path, body) {
            Ok(_) => self.toast(format!("Exported {} rows to {}", out.rows.len(), path.display()), false),
            Err(e) => self.toast(e.to_string(), true),
        }
    }

    fn test(&mut self, cfg: ConnConfig) {
        self.home.probe = Probe::Testing;
        self.bridge.spawn(
            async move {
                let t = Instant::now();
                let d = quarry_core::connect(&cfg).await?;
                let tree = d.tree().await?;
                let n: usize = tree.iter().map(|s| s.objects.len()).sum();

                anyhow::Ok(format!("Connected in {} · {n} objects", crate::widgets::fmt_ms(t.elapsed().as_secs_f64() * 1000.0)))
            },
            |app, res| {
                app.home.probe = match res {
                    Ok(m) => Probe::Ok(m),
                    Err(e) => Probe::Failed(quarry_core::clean_error(&e)),
                }
            },
        );
    }

    fn handle(&mut self, ctx: &egui::Context, cmd: Cmd) {
        let sid = self.current.unwrap_or(0);
        let tid = self.session(sid).and_then(|s| s.active).unwrap_or(0);
        match cmd {
            Cmd::Connect(cfg) => self.connect(cfg),
            Cmd::Test(cfg) => self.test(cfg),
            Cmd::SaveConn(cfg) => {
                match self.store.connections.iter_mut().find(|c| c.id == cfg.id) {
                    Some(c) => *c = cfg.clone(),
                    None => self.store.connections.push(cfg.clone()),
                }

                self.home.draft = Some(cfg);
                self.home.editing_saved = true;
                self.store.save();
            }
            Cmd::DeleteConn(id) => {
                self.store.connections.retain(|c| c.id != id);
                if self.home.draft.as_ref().is_some_and(|d| d.id == id) {
                    self.home.draft = None;
                }

                self.store.save();
            }
            Cmd::CloseForm => self.home.draft = None,
            Cmd::Open(obj, view) => self.open(sid, obj, view),
            Cmd::OpenFiltered(obj, f) => self.open_filtered(sid, obj, f),
            Cmd::QueryObject(obj) => {
                let sql = self.sample_query(sid, &obj);
                self.new_query(sid, Some(sql));
            }
            Cmd::NewQuery(sql) => self.new_query(sid, sql),
            Cmd::RefreshTree => {
                self.load_tree(sid);
                self.load_databases(sid);
            }
            Cmd::Reload => {
                if let Some(t) = self.table(sid, tid) {
                    t.total = None;
                }

                self.reload(sid, tid);
            }
            Cmd::Commit => self.commit(sid, tid),
            Cmd::Export => self.export(sid, tid),
            Cmd::Copy(text) => {
                let n = text.lines().count();
                ctx.copy_text(text);
                self.toast(format!("Copied {n} {}", pick(n == 1, "line", "lines")), false);
            }
            Cmd::Run(sql) => self.run(sid, tid, sql),
            Cmd::Stop => {
                if let Some(q) = self.query(sid, tid) {
                    if let Some((h, _)) = q.running.take() {
                        h.abort();
                    }
                }
            }
            Cmd::SaveDraft => {
                let conn = self.session(sid).map(|s| s.cfg.id.clone());
                let sql = self.query(sid, tid).map(|q| q.sql.clone());
                if let (Some(c), Some(q)) = (conn, sql) {
                    self.store.drafts.insert(c, q);
                    self.dirty = true;
                }
            }
            Cmd::SelectionChanged => self.redis_detail(sid, tid),
            Cmd::SwitchSession(id) => self.current = Some(id),
            Cmd::CloseSession(id) => {
                self.sessions.retain(|s| s.id != id);
                if self.current == Some(id) {
                    self.current = self.sessions.last().map(|s| s.id);
                }
            }
            Cmd::Home => self.current = None,
            Cmd::SwitchDatabase(db) => {
                let cfg = self.session(sid).map(|s| {
                    let mut c = s.cfg.clone();
                    c.database = db;
                    c
                });

                if let Some(c) = cfg {
                    self.sessions.retain(|s| s.id != sid);
                    self.connect(c);
                }
            }
            Cmd::CloseTab(id) => self.close_tab(sid, id),
            Cmd::ActivateTab(id) => {
                if let Some(s) = self.session(sid) {
                    s.active = Some(id);
                }
            }
            Cmd::ToggleTheme => {
                self.store.prefs.light = !self.store.prefs.light;
                self.th = Theme::get(!self.store.prefs.light);
                self.th.apply(ctx);
                self.store.save();
            }
            Cmd::Palette => self.palette = Some(Palette { fresh: true, ..Default::default() }),
        }
    }

    fn close_tab(&mut self, sid: u64, id: u64) {
        let s = match self.session(sid) {
            Some(s) => s,
            None => return,
        };
        let idx = match s.tabs.iter().position(|t| t.id == id) {
            Some(i) => i,
            None => return,
        };
        if let Body::Query(q) = &s.tabs[idx].body {
            if let Some((h, _)) = &q.running {
                h.abort();
            }
        }

        s.tabs.remove(idx);
        if s.active == Some(id) {
            s.active = s.tabs.get(idx.min(s.tabs.len().saturating_sub(1))).map(|t| t.id);
        }
    }

    fn sample_query(&mut self, sid: u64, obj: &ObjRef) -> String {
        let d = self.driver(sid);
        let engine = d.as_ref().map(|d| d.engine()).unwrap_or(Engine::Postgres);
        let dialect = d.and_then(|d| d.dialect());
        match (engine, dialect) {
            (Engine::MongoDb, _) => format!("db.getCollection(\"{}\").find({{}}).limit(100)", obj.name),
            (Engine::Redis, _) => "SCAN 0 MATCH * COUNT 100".to_string(),
            (Engine::InfluxDb, _) => format!("from(bucket: \"{}\")\n  |> range(start: -1h)\n  |> filter(fn: (r) => r._measurement == \"{}\")\n  |> limit(n: 100)", obj.schema.clone().unwrap_or_default(), obj.name),
            (Engine::SqlServer, Some(d)) => format!("SELECT TOP 100 * FROM {}", d.table(obj)),
            (Engine::Elasticsearch, _) => format!("SELECT * FROM \"{}\" LIMIT 100", obj.name),
            (_, Some(d)) => format!("SELECT * FROM {} LIMIT 100", d.table(obj)),
            (_, None) => String::new(),
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<Cmd> {
        let mut cmds = Vec::new();
        let in_session = self.current.is_some();
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::COMMAND, Key::K) || pressed(Modifiers::COMMAND, Key::P) {
            cmds.push(Cmd::Palette);
        }

        if in_session && pressed(Modifiers::COMMAND, Key::T) {
            cmds.push(Cmd::NewQuery(None));
        }

        if in_session && pressed(Modifiers::COMMAND, Key::S) {
            cmds.push(Cmd::Commit);
        }

        if in_session && (pressed(Modifiers::COMMAND, Key::R) || pressed(Modifiers::NONE, Key::F5)) {
            cmds.push(Cmd::Reload);
        }

        let tid = self.current.and_then(|sid| self.sessions.iter().find(|s| s.id == sid)).and_then(|s| s.active);
        if let (true, Some(t)) = (pressed(Modifiers::COMMAND, Key::W), tid) {
            cmds.push(Cmd::CloseTab(t));
        }

        cmds
    }

    fn palette_items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let session = self.current.and_then(|sid| self.sessions.iter().find(|s| s.id == sid));
        if let Some(s) = session {
            for node in &s.tree {
                for o in &node.objects {
                    items.push(Item { label: o.obj.name.clone(), detail: format!("{} · {}", node.name, o.obj.kind.label().to_lowercase()), icon: Icon::for_kind(o.obj.kind), cmd: Cmd::Open(o.obj.clone(), 0) });
                }
            }

            items.push(Item { label: "New query".into(), detail: "Ctrl+T".into(), icon: Icon::Query, cmd: Cmd::NewQuery(None) });
            items.push(Item { label: "Refresh objects".into(), detail: String::new(), icon: Icon::Refresh, cmd: Cmd::RefreshTree });
            for db in &s.databases {
                items.push(Item { label: format!("Switch to {db}"), detail: "database".into(), icon: Icon::Database, cmd: Cmd::SwitchDatabase(db.clone()) });
            }
        }

        for c in &self.store.connections {
            items.push(Item { label: c.title(), detail: format!("connect · {}", c.engine.info().label), icon: Icon::Plug, cmd: Cmd::Connect(c.clone()) });
        }

        items.push(Item { label: "Connections".into(), detail: "home".into(), icon: Icon::Database, cmd: Cmd::Home });
        let theme = pick(self.th.dark, "Switch to light theme", "Switch to dark theme");
        items.push(Item { label: theme.into(), detail: String::new(), icon: pick(self.th.dark, Icon::Sun, Icon::Moon), cmd: Cmd::ToggleTheme });

        items
    }

    fn top_bar(&mut self, ui: &mut Ui, cmds: &mut Vec<Cmd>) {
        let th = self.th;
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, th.bg);
        let tag = self.current.and_then(|sid| self.sessions.iter().find(|s| s.id == sid)).map(|s| s.cfg.tag).unwrap_or(Tag::None);
        let (h, color) = match tag {
            Tag::None => (1.0, th.line),
            t => (2.0, th.tag_color(t)),
        };
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - h), rect.max), 0.0, color);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let u = &mut child;
        u.spacing_mut().item_spacing.x = 4.0;
        let home = crate::widgets::icon_button_sized(u, &th, Icon::Database, "Connections", 28.0, self.current.is_none());
        if home.clicked() {
            cmds.push(Cmd::Home);
        }

        u.add_space(6.0);
        for s in &self.sessions {
            session_pill(u, &th, s, self.current == Some(s.id), cmds);
        }

        let session = self.current.and_then(|sid| self.sessions.iter().find(|s| s.id == sid));
        if let Some(s) = session.filter(|s| s.cfg.engine.has_databases() && !s.databases.is_empty()) {
            u.add_space(8.0);
            database_menu(u, &th, s, cmds);
        }

        u.with_layout(egui::Layout::right_to_left(egui::Align::Center), |u| {
            let ic = pick(th.dark, Icon::Sun, Icon::Moon);
            if icon_button(u, &th, ic, "Toggle theme").clicked() {
                cmds.push(Cmd::ToggleTheme);
            }

            let (r, resp) = u.allocate_exact_size(vec2(150.0, 26.0), Sense::click());
            let fill = pick(resp.hovered(), th.hover, th.panel);
            u.painter().rect(r, 4.0, fill, Stroke::new(1.0, th.line_soft), egui::StrokeKind::Inside);
            icon(u.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(12.0, 12.0)), Icon::Search, th.faint);
            paint(u.painter(), pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, "Go to…", UI - 0.5, 450.0, th.faint, Face::Ui);
            if resp.on_hover_text("Ctrl+K").clicked() {
                cmds.push(Cmd::Palette);
            }
        });
    }

    fn tab_strip(&mut self, ui: &mut Ui, sid: u64, cmds: &mut Vec<Cmd>) {
        let th = self.th;
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, th.panel);
        ui.painter().line_segment([pos2(rect.left(), rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)], Stroke::new(1.0, th.line));
        let s = match self.sessions.iter().find(|s| s.id == sid) {
            Some(s) => s,
            None => return,
        };
        let mut x = rect.left();
        for tab in &s.tabs {
            let title = tab.title();
            let w = (crate::theme::galley(ui.painter(), &title, UI - 0.5, 520.0, th.text, Face::Ui).size().x + 62.0).clamp(96.0, 230.0);
            let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height() - 1.0));
            let resp = ui.interact(r, Id::unique(("tab", tab.id)), Sense::click());
            let on = s.active == Some(tab.id);
            if on {
                ui.painter().rect_filled(r, 0.0, th.bg);
            }

            if resp.hovered() && !on {
                ui.painter().rect_filled(r, 0.0, th.hover);
            }

            ui.painter().line_segment([pos2(r.right() - 0.5, r.top() + 8.0), pos2(r.right() - 0.5, r.bottom() - 8.0)], Stroke::new(1.0, th.line));
            let ic = match &tab.body {
                Body::Table(t) => Icon::for_kind(t.obj.kind),
                Body::Query(_) => Icon::Query,
            };
            icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(14.0, 14.0)), ic, pick(on, th.accent, th.faint));
            let g = clipped(ui.painter(), &title, UI - 0.5, 520.0, pick(on, th.text, th.dim), Face::Ui, w - 58.0);
            ui.painter().galley(pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, th.text);
            let close = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(18.0, 18.0));
            let cresp = ui.interact(close, Id::unique(("tab-close", tab.id)), Sense::click());
            if tab.dirty() && !cresp.hovered() {
                ui.painter().circle_filled(close.center(), 3.5, th.warn);
            }

            if (resp.hovered() || on || cresp.hovered()) && !(tab.dirty() && !cresp.hovered()) {
                if cresp.hovered() {
                    ui.painter().rect_filled(close, 4.0, th.hover);
                }

                icon(ui.painter(), close.shrink(3.0), Icon::Close, pick(cresp.hovered(), th.text, th.faint));
            }

            if cresp.clicked() || resp.middle_clicked() {
                cmds.push(Cmd::CloseTab(tab.id));
            }

            if resp.clicked() && !cresp.hovered() {
                cmds.push(Cmd::ActivateTab(tab.id));
            }

            x = r.right();
        }

        let plus = Rect::from_center_size(pos2(x + 18.0, rect.center().y), vec2(26.0, 26.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(plus));
        if icon_button(&mut child, &th, Icon::Plus, "New query (Ctrl+T)").clicked() {
            cmds.push(Cmd::NewQuery(None));
        }
    }

    fn workspace(&mut self, ui: &mut Ui, sid: u64, cmds: &mut Vec<Cmd>) {
        let th = self.th;
        let status = match self.sessions.iter().find(|s| s.id == sid) {
            Some(s) => match &s.status {
                Status::Connecting => Some((s.cfg.title(), None)),
                Status::Failed(e) => Some((s.cfg.title(), Some(e.clone()))),
                Status::Ready => None,
            },
            None => return,
        };
        if let Some((title, err)) = status {
            connecting_view(ui, &th, &title, err.as_deref(), sid, cmds);

            return;
        }

        let sidebar_w = self.store.prefs.sidebar.max(200.0);
        let panel = egui::Panel::left("sidebar").resizable(true).default_size(sidebar_w).size_range(200.0..=520.0).frame(egui::Frame::NONE.fill(th.panel)).show_separator_line(false).show(ui, |ui| {
            let s = match self.sessions.iter_mut().find(|s| s.id == sid) {
                Some(s) => s,
                None => return,
            };
            let selected = s.selected().cloned();
            let state = crate::sidebar::SideState { tree: &s.tree, collapsed: &mut s.collapsed, filter: &mut s.filter, selected: selected.as_ref(), loading: s.tree_loading, error: s.tree_err.as_deref() };
            crate::sidebar::ui(ui, &th, state, cmds);
        });

        let w = panel.response.rect.width();
        if (w - self.store.prefs.sidebar).abs() > 1.0 {
            self.store.prefs.sidebar = w;
            self.dirty = true;
        }

        let r = panel.response.rect;
        ui.painter().line_segment([pos2(r.right() - 0.5, r.top()), pos2(r.right() - 0.5, r.bottom())], Stroke::new(1.0, th.line));

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let full = ui.max_rect();
            let strip = Rect::from_min_size(full.min, vec2(full.width(), 36.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(strip));
            self.tab_strip(&mut child, sid, cmds);
            let body = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
            self.tab_body(&mut child, sid, cmds);
        });
    }

    fn tab_body(&mut self, ui: &mut Ui, sid: u64, cmds: &mut Vec<Cmd>) {
        let th = self.th;
        let history = self.sessions.iter().find(|s| s.id == sid).and_then(|s| self.store.history.get(&s.cfg.id)).cloned().unwrap_or_default();
        let s = match self.sessions.iter_mut().find(|s| s.id == sid) {
            Some(s) => s,
            None => return,
        };
        let engine = s.cfg.engine;
        let read_only = s.cfg.read_only;
        let dialect = s.driver.as_ref().and_then(|d| d.dialect());
        let words = s.words.clone();
        let tab = match s.active_tab() {
            Some(t) => t,
            None => {
                empty_workspace(ui, &th);

                return;
            }
        };
        match &mut tab.body {
            Body::Table(t) => crate::table::ui(ui, &th, t, &Env { engine, read_only, client_sort: client_sort(engine) }, cmds),
            Body::Query(q) => crate::query::ui(ui, &th, q, &QueryEnv { words: &words, dialect, history: &history }, cmds),
        }
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        for t in self.toasts.iter_mut().filter(|t| t.2 == 0.0) {
            t.2 = now + pick(t.1, 6.0, 2.6);
        }

        self.toasts.retain(|t| t.2 > now);
        if self.toasts.is_empty() {
            return;
        }

        let th = self.th;
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("toasts")));
        let mut y = screen.bottom() - 44.0;
        for (msg, err, _) in self.toasts.iter().rev().take(4) {
            let mut job = egui::text::LayoutJob::single_section(msg.clone(), crate::theme::fmt(UI, 520.0, th.text, Face::Ui));
            job.wrap.max_width = 420.0;
            let g = painter.layout_job(job);
            let size = g.size() + vec2(40.0, 20.0);
            let r = Rect::from_min_size(pos2(screen.right() - size.x - 16.0, y - size.y), size);
            crate::theme::card(&painter, r, 5.0, th.raised);
            painter.rect_stroke(r, 5.0, Stroke::new(1.0, th.line), egui::StrokeKind::Inside);
            icon(&painter, Rect::from_center_size(pos2(r.left() + 16.0, r.top() + 10.0 + UI * 0.6), vec2(12.0, 12.0)), pick(*err, Icon::Close, Icon::Check), pick(*err, th.danger, th.ok));
            painter.galley(pos2(r.left() + 28.0, r.top() + 10.0), g, th.text);
            y = r.top() - 8.0;
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

fn find_obj(tree: &[SchemaNode], want: &ObjRef) -> Option<ObjRef> {
    let hit = |o: &&Obj| o.obj.name == want.name && o.obj.kind.browsable();
    let same = tree.iter().filter(|n| want.schema.as_deref().is_none_or(|s| s == n.name)).flat_map(|n| n.objects.iter()).find(hit);
    let any = || tree.iter().flat_map(|n| n.objects.iter()).find(hit);

    same.or_else(any).map(|o| o.obj.clone())
}

fn client_sort(engine: Engine) -> bool {
    matches!(engine, Engine::Cassandra | Engine::DynamoDb | Engine::Redis)
}

fn session_pill(ui: &mut Ui, th: &Theme, s: &Session, on: bool, cmds: &mut Vec<Cmd>) {
    let title = s.cfg.title();
    let g = crate::theme::galley(ui.painter(), &title, UI - 0.5, 560.0, th.text, Face::Ui);
    let w = (g.size().x + 44.0).min(240.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let fill = match (on, resp.hovered()) {
        (true, _) => th.raised,
        (false, true) => th.hover,
        (false, false) => Color32::TRANSPARENT,
    };
    let stroke = pick(on, Stroke::new(1.0, th.line), Stroke::NONE);
    ui.painter().rect(r, 4.0, fill, stroke, egui::StrokeKind::Inside);
    let g = clipped(ui.painter(), &title, UI - 0.5, 560.0, pick(on, th.text, th.dim), Face::Ui, w - 38.0);
    ui.painter().galley(pos2(r.left() + 11.0, r.center().y - g.size().y / 2.0), g, th.text);
    let dot = match &s.status {
        Status::Connecting => th.warn,
        Status::Failed(_) => th.danger,
        Status::Ready => th.faint,
    };
    if !matches!(s.status, Status::Ready) {
        ui.painter().circle_filled(pos2(r.right() - 26.0, r.center().y), 3.0, dot);
    }

    let close = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(16.0, 16.0));
    let cresp = ui.interact(close, Id::unique(("close-session", s.id)), Sense::click());
    if resp.hovered() || cresp.hovered() || on {
        icon(ui.painter(), close.shrink(3.0), Icon::Close, pick(cresp.hovered(), th.text, th.faint));
    }

    if cresp.clicked() {
        cmds.push(Cmd::CloseSession(s.id));
    }

    if resp.clicked() && !cresp.hovered() {
        cmds.push(Cmd::SwitchSession(s.id));
    }
}

fn database_menu(ui: &mut Ui, th: &Theme, s: &Session, cmds: &mut Vec<Cmd>) {
    let current = match s.cfg.database.is_empty() {
        true => match s.cfg.engine {
            Engine::Redis => "db0".to_string(),
            _ => s.tree.first().map(|n| n.name.clone()).unwrap_or_else(|| "default".into()),
        },
        false => s.cfg.database.clone(),
    };
    let label = crate::theme::rich(&current, UI - 0.5, 520.0, th.text);
    egui::ComboBox::from_id_salt("dbmenu").selected_text(label).width(160.0).height(400.0).show_ui(ui, |ui| {
        for db in &s.databases {
            if ui.selectable_label(*db == current, db).clicked() && *db != current {
                cmds.push(Cmd::SwitchDatabase(db.clone()));
            }
        }
    });
}

fn connecting_view(ui: &mut Ui, th: &Theme, title: &str, err: Option<&str>, sid: u64, cmds: &mut Vec<Cmd>) {
    let r = ui.max_rect();
    ui.painter().rect_filled(r, 0.0, th.bg);
    let c = r.center();
    let err = match err {
        Some(e) => e,
        None => {
            crate::widgets::spinner(ui, th, c - vec2(0.0, 20.0), 10.0);
            paint(ui.painter(), c + vec2(0.0, 12.0), Align2::CENTER_CENTER, &format!("Connecting to {title}…"), UI + 0.5, 520.0, th.dim, Face::Ui);

            return;
        }
    };
    let area = Rect::from_center_size(c, vec2(520.0_f32.min(r.width() - 40.0), 220.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    child.vertical_centered(|ui| {
        crate::widgets::label(ui, th, &format!("Couldn't connect to {title}"), 16.0, 650.0, None);
        ui.add_space(8.0);
        ui.add(egui::Label::new(crate::theme::rich(err, UI, 450.0, th.danger)).wrap());
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - 200.0).max(0.0) / 2.0);
            if crate::widgets::button(ui, th, "Back", crate::widgets::Btn::Normal).clicked() {
                cmds.push(Cmd::CloseSession(sid));
                cmds.push(Cmd::Home);
            }

            if crate::widgets::button(ui, th, "Edit connection", crate::widgets::Btn::Primary).clicked() {
                cmds.push(Cmd::CloseSession(sid));
                cmds.push(Cmd::Home);
            }
        });
    });
}

fn empty_workspace(ui: &mut Ui, th: &Theme) {
    let r = ui.max_rect();
    ui.painter().rect_filled(r, 0.0, th.bg);
    paint(ui.painter(), r.center(), Align2::CENTER_CENTER, "Open a table from the sidebar", UI, 450.0, th.faint, Face::Ui);
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for update in self.bridge.drain() {
            update(self);
        }

        let mut cmds = match self.palette.is_some() {
            true => Vec::new(),
            false => self.shortcuts(&ctx),
        };

        let th = self.th;
        egui::Panel::top("top").exact_size(46.0).frame(egui::Frame::NONE).show_separator_line(false).show(ui, |ui| self.top_bar(ui, &mut cmds));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, th.bg);
            match self.current {
                Some(sid) => self.workspace(ui, sid, &mut cmds),
                None => {
                    let open: Vec<String> = self.sessions.iter().map(|s| s.cfg.id.clone()).collect();
                    crate::home::ui(ui, &th, &mut self.home, &self.store.connections, &open, &mut cmds);
                }
            }
        });

        if let Some(mut p) = self.palette.take() {
            let items = self.palette_items();
            let (done, cmd) = crate::palette::show(&ctx, &th, &mut p, items);
            if let Some(c) = cmd {
                cmds.push(c);
            }

            if !done {
                self.palette = Some(p);
            }
        }

        for c in cmds {
            self.handle(&ctx, c);
        }

        self.draw_toasts(&ctx);
        let now = ctx.input(|i| i.time);
        if self.dirty && now - self.last_save > 3.0 {
            self.store.save();
            self.dirty = false;
            self.last_save = now;
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store.save();
    }
}
