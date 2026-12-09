use std::collections::{BTreeSet, HashMap};

use egui::{Align2, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use quarry_core::{Browse, Cell, Column, Edit, Engine, Filter, Kind, ObjKind, ObjRef, Op, Output, Row, Structure};

use crate::app::Cmd;
use crate::editor::{Lang, highlight};
use crate::grid::{self, Action, GridEvent, GridState, RowState, Sel, Source};
use crate::theme::{Face, MONO, SMALL, Theme, UI, paint};
use crate::widgets::{Btn, Icon, button, button_icon, icon_button, segmented, thousands};

#[derive(Default)]
pub struct Changes {
    pub cells: HashMap<(usize, usize), Cell>,
    pub deleted: BTreeSet<usize>,
    pub inserted: Vec<Row>,
}

impl Changes {
    pub fn count(&self) -> usize {
        let rows: BTreeSet<usize> = self.cells.keys().map(|(r, _)| *r).collect();

        rows.len() + self.deleted.len() + self.inserted.len()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }
}

pub struct TableTab {
    pub obj: ObjRef,
    pub view: usize,
    pub st: Option<Structure>,
    pub data: Option<Output>,
    pub loading: bool,
    pub err: Option<String>,
    pub req: Browse,
    pub total: Option<u64>,
    pub filters: Vec<Filter>,
    pub raw: String,
    pub filter_open: bool,
    pub grid: GridState,
    pub changes: Changes,
    pub elapsed: f64,
    pub inspector: bool,
    pub detail: Option<Output>,
    pub detail_key: Option<String>,
    pub detail_grid: GridState,
    pub editable: bool,
    pub struct_grids: [GridState; 3],
    pub busy: bool,
}

impl TableTab {
    pub fn new(obj: ObjRef, page: u64, view: usize) -> Self {
        TableTab {
            obj,
            view,
            st: None,
            data: None,
            loading: true,
            err: None,
            req: Browse { limit: page, ..Default::default() },
            total: None,
            filters: Vec::new(),
            raw: String::new(),
            filter_open: false,
            grid: GridState::default(),
            changes: Changes::default(),
            elapsed: 0.0,
            inspector: false,
            detail: None,
            detail_key: None,
            detail_grid: GridState::default(),
            editable: false,
            struct_grids: Default::default(),
            busy: false,
        }
    }

    pub fn title(&self) -> String {
        self.obj.name.clone()
    }

    pub fn build_edits(&self) -> Vec<Edit> {
        let (data, st) = match (&self.data, &self.st) {
            (Some(d), Some(s)) => (d, s),
            _ => return Vec::new(),
        };
        let pk = st.primary_key();
        let key_of = |r: usize| -> Vec<(String, Cell)> { pk.iter().map(|k| (k.clone(), data.col(k).and_then(|i| data.rows[r][i].clone()))).collect() };
        let mut edits = Vec::new();
        let mut rows: BTreeSet<usize> = self.changes.cells.keys().map(|(r, _)| *r).collect();
        rows.retain(|r| !self.changes.deleted.contains(r));
        for r in rows {
            let set: Vec<(String, Cell)> = self.changes.cells.iter().filter(|((rr, _), _)| *rr == r).map(|((_, c), v)| (data.columns[*c].name.clone(), v.clone())).collect();
            edits.push(Edit::Update { key: key_of(r), set });
        }

        for r in &self.changes.deleted {
            edits.push(Edit::Delete { key: key_of(*r) });
        }

        for row in &self.changes.inserted {
            let values = data.columns.iter().zip(row).filter(|(_, v)| v.is_some()).map(|(c, v)| (c.name.clone(), v.clone())).collect();
            edits.push(Edit::Insert { values });
        }

        edits
    }

    fn set_cell(&mut self, r: usize, c: usize, value: Cell) {
        let base = self.data.as_ref().map(|d| d.rows.len()).unwrap_or(0);
        if r >= base {
            if let Some(row) = self.changes.inserted.get_mut(r - base) {
                row[c] = value;
            }

            return;
        }

        let original = self.data.as_ref().and_then(|d| d.rows[r][c].clone());
        match original == value {
            true => self.changes.cells.remove(&(r, c)),
            false => self.changes.cells.insert((r, c), value),
        };
    }

    fn add_row(&mut self, from: Option<usize>) {
        let data = match &self.data {
            Some(d) => d,
            None => return,
        };
        let pk = self.st.as_ref().map(|s| s.primary_key()).unwrap_or_default();
        let view = View { data, changes: &self.changes };
        let row: Row = (0..data.columns.len())
            .map(|c| {
                let skip = pk.contains(&data.columns[c].name) && from.is_some();
                match (from, skip) {
                    (Some(r), false) => view.value(r, c).map(str::to_string),
                    _ => None,
                }
            })
            .collect();
        let idx = data.rows.len() + self.changes.inserted.len();
        self.changes.inserted.push(row);
        self.grid.sel = Some(Sel::cell(idx, 0));
        self.grid.reveal = true;
    }

    fn delete_rows(&mut self) {
        let base = self.data.as_ref().map(|d| d.rows.len()).unwrap_or(0);
        let mut drop_inserted = Vec::new();
        for r in grid::selected_rows(self.grid.sel) {
            match r >= base {
                true => drop_inserted.push(r - base),
                false => toggle(&mut self.changes.deleted, r),
            }
        }

        for i in drop_inserted.into_iter().rev() {
            if i < self.changes.inserted.len() {
                self.changes.inserted.remove(i);
            }
        }
    }
}

fn toggle(set: &mut BTreeSet<usize>, r: usize) {
    if !set.remove(&r) {
        set.insert(r);
    }
}

pub struct View<'a> {
    pub data: &'a Output,
    pub changes: &'a Changes,
}

impl Source for View<'_> {
    fn columns(&self) -> &[Column] {
        &self.data.columns
    }

    fn len(&self) -> usize {
        self.data.rows.len() + self.changes.inserted.len()
    }

    fn value(&self, r: usize, c: usize) -> Option<&str> {
        let base = self.data.rows.len();
        if r >= base {
            return self.changes.inserted.get(r - base)?.get(c)?.as_deref();
        }

        match self.changes.cells.get(&(r, c)) {
            Some(v) => v.as_deref(),
            None => self.data.rows.get(r)?.get(c)?.as_deref(),
        }
    }

    fn state(&self, r: usize) -> RowState {
        if r >= self.data.rows.len() {
            return RowState::Inserted;
        }

        match self.changes.deleted.contains(&r) {
            true => RowState::Deleted,
            false => RowState::Normal,
        }
    }

    fn edited(&self, r: usize, c: usize) -> bool {
        self.changes.cells.contains_key(&(r, c))
    }
}

pub struct Env {
    pub engine: Engine,
    pub read_only: bool,
    pub client_sort: bool,
}

pub fn ui(ui: &mut Ui, th: &Theme, tab: &mut TableTab, env: &Env, cmds: &mut Vec<Cmd>) {
    toolbar(ui, th, tab, env, cmds);
    if tab.filter_open && tab.view == 0 {
        filter_bar(ui, th, tab, cmds);
    }

    let status_h = 28.0;
    let body = ui.available_rect_before_wrap();
    let body = Rect::from_min_max(body.min, pos2(body.max.x, body.max.y - status_h));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    match tab.view {
        0 => data_view(&mut child, th, tab, env, cmds),
        1 => structure_view(&mut child, th, tab),
        _ => ddl_view(&mut child, th, tab, env, cmds),
    }

    let status = Rect::from_min_max(pos2(body.left(), body.bottom()), pos2(body.right(), body.bottom() + status_h));
    status_bar(ui, th, tab, status);
    ui.advance_cursor_after_rect(status);
}

fn toolbar(ui: &mut Ui, th: &Theme, tab: &mut TableTab, env: &Env, cmds: &mut Vec<Cmd>) {
    let rect = ui.available_rect_before_wrap();
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 42.0));
    ui.painter().rect_filled(bar, 0.0, th.bg);
    ui.painter().line_segment([pos2(bar.left(), bar.bottom() - 0.5), pos2(bar.right(), bar.bottom() - 0.5)], Stroke::new(1.0, th.line));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 7.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let ui2 = &mut child;
    let views: &[(&str, usize)] = match (tab.obj.kind, env.engine) {
        (ObjKind::Function | ObjKind::Procedure | ObjKind::Sequence, _) => &[("Definition", 2)],
        (_, Engine::Redis) => &[("Data", 0)],
        _ => &[("Data", 0), ("Structure", 1), ("Definition", 2)],
    };
    if !views.iter().any(|(_, v)| *v == tab.view) {
        tab.view = views[0].1;
    }

    let labels: Vec<&str> = views.iter().map(|(l, _)| *l).collect();
    let mut idx = views.iter().position(|(_, v)| *v == tab.view).unwrap_or(0);
    if segmented(ui2, th, &mut idx, &labels) {
        tab.view = views[idx].1;
    }

    if tab.view != 0 {
        ui.advance_cursor_after_rect(bar);

        return;
    }

    ui2.add_space(6.0);
    let nfilters = tab.req.filters.len() + usize::from(!tab.req.raw.trim().is_empty());
    let label = match nfilters {
        0 => "Filter".to_string(),
        n => format!("Filter · {n}"),
    };
    let kind = match nfilters {
        0 => Btn::Ghost,
        _ => Btn::Normal,
    };
    if button_icon(ui2, th, Some(Icon::Filter), &label, kind).clicked() {
        tab.filter_open = !tab.filter_open;
        if tab.filter_open && tab.filters.is_empty() && tab.req.filters.is_empty() {
            let first = tab.data.as_ref().and_then(|d| d.columns.first()).map(|c| c.name.clone()).unwrap_or_default();
            tab.filters.push(Filter { column: first, op: Op::Eq, value: String::new() });
        }
    }

    let can_edit = tab.editable && !env.read_only;
    ui2.add_enabled_ui(can_edit, |ui| {
        if button_icon(ui, th, Some(Icon::Plus), "Row", Btn::Ghost).on_hover_text("Insert a row").clicked() {
            tab.add_row(None);
        }

        let has_sel = tab.grid.sel.is_some();
        ui.add_enabled_ui(has_sel, |ui| {
            if button_icon(ui, th, Some(Icon::Trash), "Delete", Btn::Ghost).on_hover_text("Mark selected rows for deletion").clicked() {
                tab.delete_rows();
            }
        });
    });

    let pending = tab.changes.count();
    if pending > 0 {
        ui2.add_space(8.0);
        let (dot, _) = ui2.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
        ui2.painter().circle_filled(dot.center(), 3.5, th.warn);
        crate::widgets::label(ui2, th, &format!("{pending} pending"), UI, 520.0, Some(th.warn));
        if button_icon(ui2, th, Some(Icon::Undo), "Discard", Btn::Ghost).clicked() {
            tab.changes = Changes::default();
        }

        let commit = button_icon(ui2, th, Some(Icon::Check), "Commit", Btn::Primary).on_hover_text("Ctrl+S");
        if commit.clicked() {
            cmds.push(Cmd::Commit);
        }
    }

    ui2.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if icon_button(ui, th, Icon::Inspector, "Row inspector (Space)").clicked() {
            tab.inspector = !tab.inspector;
        }

        if icon_button(ui, th, Icon::Refresh, "Reload (Ctrl+R)").clicked() {
            cmds.push(Cmd::Reload);
        }

        if icon_button(ui, th, Icon::Download, "Export…").clicked() {
            cmds.push(Cmd::Export);
        }

        ui.add_space(6.0);
        pager(ui, th, tab, cmds);
    });

    ui.advance_cursor_after_rect(bar);
}

fn pager(ui: &mut Ui, th: &Theme, tab: &mut TableTab, cmds: &mut Vec<Cmd>) {
    let shown = tab.data.as_ref().map(|d| d.rows.len() as u64).unwrap_or(0);
    let more = shown >= tab.req.limit;
    let at_end = tab.total.map(|t| tab.req.offset + shown >= t).unwrap_or(!more);
    ui.add_enabled_ui(!at_end, |ui| {
        if icon_button(ui, th, Icon::Right, "Next page").clicked() {
            tab.req.offset += tab.req.limit;
            cmds.push(Cmd::Reload);
        }
    });

    let label = match (shown, tab.total) {
        (0, _) => "No rows".to_string(),
        (n, Some(t)) => format!("{}–{} of {}", thousands(tab.req.offset + 1), thousands(tab.req.offset + n), thousands(t)),
        (n, None) => format!("{}–{}", thousands(tab.req.offset + 1), thousands(tab.req.offset + n)),
    };
    crate::widgets::label(ui, th, &label, UI - 0.5, 450.0, Some(th.dim));
    ui.add_enabled_ui(tab.req.offset > 0, |ui| {
        if icon_button(ui, th, Icon::Left, "Previous page").clicked() {
            tab.req.offset = tab.req.offset.saturating_sub(tab.req.limit);
            cmds.push(Cmd::Reload);
        }
    });
}

fn filter_bar(ui: &mut Ui, th: &Theme, tab: &mut TableTab, cmds: &mut Vec<Cmd>) {
    let cols: Vec<String> = tab.st.as_ref().map(|s| s.columns.iter().map(|c| c.name.clone()).collect()).unwrap_or_default();
    let cols = match cols.is_empty() {
        true => tab.data.as_ref().map(|d| d.columns.iter().map(|c| c.name.clone()).collect()).unwrap_or_default(),
        false => cols,
    };
    let rows = tab.filters.len() + 1;
    let h = rows as f32 * 34.0 + 12.0;
    let rect = ui.available_rect_before_wrap();
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), h));
    ui.painter().rect_filled(bar, 0.0, th.panel);
    ui.painter().line_segment([pos2(bar.left(), bar.bottom() - 0.5), pos2(bar.right(), bar.bottom() - 0.5)], Stroke::new(1.0, th.line));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 6.0))));
    let u = &mut child;
    let mut remove = None;
    let mut apply = false;
    for (i, f) in tab.filters.iter_mut().enumerate() {
        u.horizontal(|u| {
            u.set_height(28.0);
            egui::ComboBox::from_id_salt(("fcol", i)).width(180.0).selected_text(crate::theme::rich(&f.column, UI, 450.0, th.text)).show_ui(u, |u| {
                for c in &cols {
                    u.selectable_value(&mut f.column, c.clone(), c);
                }
            });

            egui::ComboBox::from_id_salt(("fop", i)).width(110.0).selected_text(f.op.label()).show_ui(u, |u| {
                for op in Op::ALL {
                    u.selectable_value(&mut f.op, op, op.label());
                }
            });

            if !f.op.unary() {
                let hint = match f.op {
                    Op::In => "a, b, c",
                    _ => "value",
                };
                let r = crate::widgets::mono_input(u, th, &mut f.value, hint, 260.0);
                apply |= r.lost_focus() && u.input(|i| i.key_pressed(egui::Key::Enter));
            }

            if icon_button(u, th, Icon::Close, "Remove").clicked() {
                remove = Some(i);
            }
        });
    }

    if let Some(i) = remove {
        tab.filters.remove(i);
    }

    u.horizontal(|u| {
        u.set_height(28.0);
        if button_icon(u, th, Some(Icon::Plus), "Condition", Btn::Ghost).clicked() {
            tab.filters.push(Filter { column: cols.first().cloned().unwrap_or_default(), op: Op::Eq, value: String::new() });
        }

        crate::widgets::label(u, th, "or", UI, 400.0, Some(th.faint));
        let hint = match tab.req.limit {
            _ if cols.is_empty() => "raw condition",
            _ => "raw condition, e.g. price > 10",
        };
        let r = crate::widgets::mono_input(u, th, &mut tab.raw, hint, 300.0);
        apply |= r.lost_focus() && u.input(|i| i.key_pressed(egui::Key::Enter));
        if button(u, th, "Apply", Btn::Primary).clicked() {
            apply = true;
        }

        if button(u, th, "Clear", Btn::Ghost).clicked() {
            tab.filters.clear();
            tab.raw.clear();
            apply = true;
        }
    });

    if apply {
        tab.req.filters = tab.filters.iter().filter(|f| !f.column.is_empty() && (f.op.unary() || !f.value.is_empty())).cloned().collect();
        tab.req.raw = tab.raw.clone();
        tab.req.offset = 0;
        tab.total = None;
        cmds.push(Cmd::Reload);
    }

    ui.advance_cursor_after_rect(bar);
}

fn center_message(ui: &mut Ui, th: &Theme, text: &str, color: egui::Color32) {
    let rect = ui.available_rect_before_wrap();
    ui.painter().rect_filled(rect, 0.0, th.surface);
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), crate::theme::fmt(UI, 450.0, color, Face::Ui));
    job.wrap.max_width = (rect.width() - 80.0).min(680.0);
    let wrapped = ui.painter().layout_job(job);
    let pos = rect.center() - wrapped.size() / 2.0;
    ui.painter().galley(pos, wrapped, color);
}

fn data_view(ui: &mut Ui, th: &Theme, tab: &mut TableTab, env: &Env, cmds: &mut Vec<Cmd>) {
    if let Some(e) = tab.err.clone() {
        center_message(ui, th, &e, th.danger);

        return;
    }

    let data = match &tab.data {
        Some(d) => d,
        None => {
            let r = ui.available_rect_before_wrap();
            ui.painter().rect_filled(r, 0.0, th.surface);
            crate::widgets::spinner(ui, th, r.center(), 9.0);

            return;
        }
    };
    if data.columns.is_empty() {
        center_message(ui, th, "This object has no columns to show.", th.dim);

        return;
    }

    let insp_w = match tab.inspector {
        true => 340.0,
        false => 0.0,
    };
    let full = ui.available_rect_before_wrap();
    let grid_rect = Rect::from_min_max(full.min, pos2(full.max.x - insp_w, full.max.y));
    let editable = tab.editable && !env.read_only;
    let events = {
        let view = View { data, changes: &tab.changes };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(grid_rect));
        let pk = tab.st.as_ref().map(|s| s.primary_key()).unwrap_or_default();
        let fk: Vec<String> = tab.st.iter().flat_map(|s| s.foreign_keys.iter().flat_map(|f| f.columns.clone())).collect();
        let opts = grid::Opts { editable, sortable: true, sort: &tab.req.sort, row_offset: tab.req.offset, pk: &pk, fk: &fk };
        let id = Id::unique(("table-grid", &tab.obj));
        let ev = grid::show(&mut child, th, id, &mut tab.grid, &view, &opts);
        if tab.loading {
            crate::widgets::spinner(&mut child, th, pos2(grid_rect.right() - 24.0, grid_rect.top() + 15.0), 6.0);
        }

        ev
    };
    handle_events(ui, tab, env, events, cmds);

    if tab.inspector {
        let r = Rect::from_min_max(pos2(full.max.x - insp_w, full.min.y), full.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        inspector(&mut child, th, tab, editable, env);
    }
}

fn handle_events(ui: &Ui, tab: &mut TableTab, env: &Env, events: Vec<GridEvent>, cmds: &mut Vec<Cmd>) {
    for ev in events {
        match ev {
            GridEvent::Edit { row, col, value } => tab.set_cell(row, col, value),
            GridEvent::Paste { row, col, text } => paste(tab, row, col, &text),
            GridEvent::Sort { col, add } => sort_by(tab, col, add, env, cmds),
            GridEvent::Menu(a) => menu(ui, tab, a, cmds),
            GridEvent::SelectionChanged => cmds.push(Cmd::SelectionChanged),
        }
    }
}

fn paste(tab: &mut TableTab, row: usize, col: usize, text: &str) {
    let ncols = tab.data.as_ref().map(|d| d.columns.len()).unwrap_or(0);
    let total = tab.data.as_ref().map(|d| d.rows.len()).unwrap_or(0) + tab.changes.inserted.len();
    for (i, line) in crate::export::parse_tsv(text).into_iter().enumerate() {
        for (j, v) in line.into_iter().enumerate() {
            let (r, c) = (row + i, col + j);
            if r >= total || c >= ncols {
                continue;
            }

            let value = match v.as_str() {
                "NULL" => None,
                _ => Some(v),
            };
            tab.set_cell(r, c, value);
        }
    }
}

fn sort_by(tab: &mut TableTab, col: usize, add: bool, env: &Env, cmds: &mut Vec<Cmd>) {
    let name = match tab.data.as_ref().and_then(|d| d.columns.get(col)) {
        Some(c) => c.name.clone(),
        None => return,
    };
    let current = tab.req.sort.iter().position(|(n, _)| *n == name);
    match (current, add) {
        (Some(i), _) if tab.req.sort[i].1 => tab.req.sort[i].1 = false,
        (Some(i), _) => {
            tab.req.sort.remove(i);
        }
        (None, true) => tab.req.sort.push((name, true)),
        (None, false) => tab.req.sort = vec![(name, true)],
    }

    if env.client_sort {
        sort_locally(tab);

        return;
    }

    tab.req.offset = 0;
    cmds.push(Cmd::Reload);
}

pub fn sort_locally(tab: &mut TableTab) {
    let data = match tab.data.as_mut() {
        Some(d) => d,
        None => return,
    };
    let keys: Vec<(usize, bool, Kind)> = tab.req.sort.iter().filter_map(|(n, asc)| data.col(n).map(|i| (i, *asc, data.columns[i].kind))).collect();
    data.rows.sort_by(|a, b| {
        for (i, asc, kind) in &keys {
            let ord = compare(&a[*i], &b[*i], *kind);
            let ord = match asc {
                true => ord,
                false => ord.reverse(),
            };
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        }

        std::cmp::Ordering::Equal
    });
}

fn compare(a: &Cell, b: &Cell, kind: Kind) -> std::cmp::Ordering {
    let num = |v: &Cell| v.as_deref().and_then(|s| s.parse::<f64>().ok());
    match (kind.numeric(), num(a), num(b)) {
        (true, Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        _ => a.cmp(b),
    }
}

fn menu(ui: &Ui, tab: &mut TableTab, a: Action, cmds: &mut Vec<Cmd>) {
    let data = match &tab.data {
        Some(d) => d,
        None => return,
    };
    let view = View { data, changes: &tab.changes };
    match a {
        Action::Copy | Action::CopyHeaders | Action::CopyCsv | Action::CopyJson | Action::CopyInsert => {
            cmds.push(Cmd::Copy(copy_text(&view, tab.grid.sel, &a, &tab.obj)));
        }
        Action::CopyColumn(c) => ui.ctx().copy_text(data.columns[c].name.clone()),
        Action::SetNull | Action::SetEmpty => {
            let value = match a {
                Action::SetEmpty => Some(String::new()),
                _ => None,
            };
            let sel = match tab.grid.sel {
                Some(s) => s,
                None => return,
            };
            let ncols = data.columns.len();
            let (r0, r1) = sel.row_range();
            let (c0, c1) = sel.col_range(ncols);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    tab.set_cell(r, c, value.clone());
                }
            }
        }
        Action::DeleteRows => tab.delete_rows(),
        Action::Duplicate => {
            let r = tab.grid.sel.map(|s| s.head.0);
            tab.add_row(r);
        }
        Action::FilterBy(c, v) => {
            let op = match v {
                None => Op::IsNull,
                Some(_) => Op::Eq,
            };
            let f = Filter { column: data.columns[c].name.clone(), op, value: v.unwrap_or_default() };
            tab.filters = vec![f.clone()];
            tab.req.filters = vec![f];
            tab.req.offset = 0;
            tab.filter_open = true;
            tab.total = None;
            cmds.push(Cmd::Reload);
        }
        Action::FollowKey(c, v) => follow_key(tab, &data.columns[c].name, v, cmds),
        Action::Inspect => tab.inspector = !tab.inspector,
    }
}

pub fn copy_text(src: &dyn Source, sel: Option<Sel>, a: &Action, obj: &ObjRef) -> String {
    let b = crate::export::block(src, sel);
    match a {
        Action::CopyHeaders => crate::export::tsv(&b, true),
        Action::CopyCsv => crate::export::csv(&b),
        Action::CopyJson => crate::export::json(&b),
        Action::CopyInsert => crate::export::inserts(&b, &quarry_core::Dialect::POSTGRES, &quarry_core::Dialect::POSTGRES.table(obj)),
        _ => crate::export::tsv(&b, false),
    }
}

fn inspector(ui: &mut Ui, th: &Theme, tab: &mut TableTab, editable: bool, env: &Env) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, th.panel);
    ui.painter().line_segment([pos2(rect.left() + 0.5, rect.top()), pos2(rect.left() + 0.5, rect.bottom())], Stroke::new(1.0, th.line));
    let row = match tab.grid.sel {
        Some(s) => s.head.0,
        None => {
            paint(ui.painter(), rect.center(), Align2::CENTER_CENTER, "Select a row", UI, 450.0, th.faint, Face::Ui);

            return;
        }
    };
    let data = match &tab.data {
        Some(d) => d,
        None => return,
    };
    let ncols = data.columns.len();
    let mut edits: Vec<(usize, Cell)> = Vec::new();
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(14.0, 10.0))));
    let view = View { data, changes: &tab.changes };
    let deleted = view.state(row) == RowState::Deleted;
    let title = match env.engine {
        Engine::Redis => view.value(row, 0).unwrap_or("").to_string(),
        _ => format!("Row {}", tab.req.offset + row as u64 + 1),
    };
    let nullable: Vec<bool> = data.columns.iter().map(|c| column_nullable(tab.st.as_ref(), &c.name)).collect();
    crate::widgets::label(&mut inner, th, &title, 14.0, 620.0, None);
    inner.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("inspector").auto_shrink([false, false]).show(&mut inner, |ui| {
        if env.engine == Engine::Redis {
            redis_detail(ui, th, tab.detail.as_ref(), &mut tab.detail_grid);
            ui.add_space(10.0);
        }

        for c in 0..ncols {
            let col = &data.columns[c];
            let current = view.value(row, c).map(str::to_string);
            let can_null = editable && !deleted && current.is_some() && nullable[c];
            ui.horizontal(|ui| {
                crate::widgets::label(ui, th, &col.name, UI - 0.5, 600.0, Some(th.dim));
                crate::widgets::label(ui, th, &col.type_name.to_lowercase(), SMALL - 0.5, 400.0, Some(th.faint));
                if can_null && null_link(ui, th) {
                    edits.push((c, None));
                }
            });

            let mut text = current.clone().map(|v| crate::value_pretty(&v, col.kind)).unwrap_or_default();
            let lines = text.lines().count().clamp(1, 14);
            let hint = match current.is_none() {
                true => "NULL",
                false => "",
            };
            let edit = egui::TextEdit::multiline(&mut text)
                .font(egui::FontId::monospace(MONO))
                .desired_rows(lines)
                .desired_width(f32::INFINITY)
                .hint_text(egui::RichText::new(hint).italics().color(th.faint))
                .interactive(editable && !deleted);
            let r = ui.add(edit);
            if r.changed() {
                edits.push((c, Some(text)));
            }

            ui.add_space(8.0);
        }
    });

    for (c, v) in edits {
        tab.set_cell(row, c, v);
    }
}

fn null_link(ui: &mut Ui, th: &Theme) -> bool {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let r = ui.add(egui::Label::new(crate::theme::rich("set NULL", SMALL - 0.5, 520.0, th.faint)).sense(Sense::click()));
        if r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        r.clicked()
    })
    .inner
}

fn column_nullable(st: Option<&Structure>, name: &str) -> bool {
    st.and_then(|s| s.columns.iter().find(|c| c.name == name)).map(|c| c.nullable).unwrap_or(true)
}

fn redis_detail(ui: &mut Ui, th: &Theme, detail: Option<&Output>, gs: &mut GridState) {
    let out = match detail {
        Some(o) if o.has_grid() => o,
        _ => return,
    };
    crate::widgets::label(ui, th, "Contents", UI - 0.5, 600.0, Some(th.dim));
    let h = (out.rows.len() as f32 * grid::ROW_H + grid::HEAD_H + 4.0).min(280.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let opts = grid::Opts { editable: false, sortable: false, sort: &[], row_offset: 0, pk: &[], fk: &[] };
    grid::show(&mut child, th, Id::unique("redis-detail"), gs, out, &opts);
}

pub fn structure_output(st: &Structure, which: usize) -> Output {
    let rows: Vec<Vec<String>> = match which {
        0 => st.columns.iter().map(|c| column_row(st, c)).collect(),
        1 => st.indexes.iter().map(index_row).collect(),
        _ => st.foreign_keys.iter().map(|f| vec![f.name.clone(), f.columns.join(", "), refers(f), f.on_delete.clone().unwrap_or_default()]).collect(),
    };
    let heads: &[&str] = match which {
        0 => &["column", "type", "not null", "default", "key", "references", "extra", "comment"],
        1 => &["index", "columns", "kind", "method"],
        _ => &["constraint", "columns", "references", "on delete"],
    };

    drop_empty(heads, rows)
}

fn column_row(st: &Structure, c: &quarry_core::ColumnInfo) -> Vec<String> {
    let fk = st.foreign_keys.iter().find(|f| f.columns.contains(&c.name));
    let unique = st.indexes.iter().any(|i| i.unique && !i.primary && i.columns == [c.name.clone()]);
    let key = match (c.primary || st.primary_key().contains(&c.name), fk.is_some(), unique) {
        (true, _, _) => "PK",
        (false, true, _) => "FK",
        (false, false, true) => "UNIQUE",
        _ => "",
    };
    let not_null = match c.nullable {
        true => "",
        false => "✓",
    };

    vec![
        c.name.clone(),
        c.type_name.clone(),
        not_null.to_string(),
        c.default.clone().unwrap_or_default(),
        key.to_string(),
        fk.map(refers).unwrap_or_default(),
        c.extra.clone().unwrap_or_default(),
        c.comment.clone().unwrap_or_default(),
    ]
}

fn index_row(i: &quarry_core::IndexInfo) -> Vec<String> {
    let kind = match (i.primary, i.unique) {
        (true, _) => "primary",
        (false, true) => "unique",
        _ => "",
    };

    vec![i.name.clone(), i.columns.join(", "), kind.to_string(), i.method.clone().unwrap_or_default()]
}

fn refers(f: &quarry_core::ForeignKey) -> String {
    format!("{}({})", f.ref_table, f.ref_columns.join(", "))
}

fn drop_empty(heads: &[&str], rows: Vec<Vec<String>>) -> Output {
    let keep: Vec<usize> = (0..heads.len()).filter(|c| *c < 2 || rows.iter().any(|r| !r[*c].is_empty())).collect();
    let cols = keep.iter().map(|c| Column::new(heads[*c], "")).collect();
    let rows = rows.into_iter().map(|r| keep.iter().map(|c| Some(r[*c].clone())).collect()).collect();

    Output::rows_only(cols, rows)
}

fn structure_view(ui: &mut Ui, th: &Theme, tab: &mut TableTab) {
    let st = match &tab.st {
        Some(s) => s.clone(),
        None => {
            let r = ui.available_rect_before_wrap();
            ui.painter().rect_filled(r, 0.0, th.surface);
            crate::widgets::spinner(ui, th, r.center(), 9.0);

            return;
        }
    };
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, th.bg);
    let sections = [("Columns", 0usize), ("Indexes", 1), ("Foreign keys", 2)];
    let outs: Vec<Output> = sections.iter().map(|(_, i)| structure_output(&st, *i)).collect();
    let heights: Vec<f32> = outs.iter().map(|o| (o.rows.len().max(1) as f32) * grid::ROW_H + grid::HEAD_H + 4.0).collect();
    egui::ScrollArea::vertical().id_salt(("structure", &tab.obj)).auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(12.0);
        for (k, (label, _)) in sections.iter().enumerate() {
            if k > 0 && outs[k].rows.is_empty() {
                continue;
            }

            ui.horizontal(|ui| {
                ui.add_space(16.0);
                crate::widgets::label(ui, th, label, 13.5, 620.0, None);
                crate::widgets::label(ui, th, &outs[k].rows.len().to_string(), UI - 1.0, 450.0, Some(th.faint));
            });

            ui.add_space(4.0);
            let w = ui.available_width() - 32.0;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), heights[k].min(520.0)), Sense::hover());
            let inner = Rect::from_min_size(pos2(rect.left() + 16.0, rect.top()), vec2(w, rect.height()));
            ui.painter().rect_stroke(inner.expand(0.5), 6.0, Stroke::new(1.0, th.line), egui::StrokeKind::Outside);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            let opts = grid::Opts { editable: false, sortable: false, sort: &[], row_offset: 0, pk: &[], fk: &[] };
            grid::show(&mut child, th, Id::unique(("struct-grid", &tab.obj, k)), &mut tab.struct_grids[k], &outs[k], &opts);
            ui.add_space(18.0);
        }
    });
}

fn ddl_view(ui: &mut Ui, th: &Theme, tab: &mut TableTab, env: &Env, cmds: &mut Vec<Cmd>) {
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, th.surface);
    let ddl = match tab.st.as_ref() {
        Some(s) => s.ddl.clone().unwrap_or_else(|| "-- no definition available".into()),
        None => {
            crate::widgets::spinner(ui, th, full.center(), 9.0);

            return;
        }
    };
    let lang = match env.engine {
        Engine::Elasticsearch | Engine::DynamoDb | Engine::MongoDb => Lang::Mongo,
        _ => Lang::Sql,
    };
    let bar = Rect::from_min_size(full.min + vec2(full.width() - 190.0, 10.0), vec2(180.0, 28.0));
    egui::ScrollArea::both().id_salt(("ddl", &tab.obj)).auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            let mut job = highlight(th, &ddl, lang, MONO + 0.5);
            job.wrap.max_width = f32::INFINITY;
            let g = ui.painter().layout_job(job);
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, th.text);
        });

        ui.add_space(14.0);
    });

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Center)));
    if button_icon(&mut child, th, Some(Icon::Copy), "Copy", Btn::Normal).clicked() {
        cmds.push(Cmd::Copy(ddl.clone()));
    }

    if button_icon(&mut child, th, Some(Icon::Query), "Open in editor", Btn::Normal).clicked() {
        cmds.push(Cmd::NewQuery(Some(ddl)));
    }
}

fn follow_key(tab: &TableTab, col: &str, value: String, cmds: &mut Vec<Cmd>) {
    let fk = match tab.st.as_ref().and_then(|s| s.foreign_keys.iter().find(|f| f.columns.iter().any(|c| c == col))) {
        Some(f) => f,
        None => return,
    };
    let idx = fk.columns.iter().position(|c| c == col).unwrap_or(0);
    let target = fk.ref_columns.get(idx).cloned().unwrap_or_default();
    let (schema, name) = match fk.ref_table.rsplit_once('.') {
        Some((s, n)) => (Some(s.trim_matches('"').to_string()), n.trim_matches('"').to_string()),
        None => (tab.obj.schema.clone(), fk.ref_table.clone()),
    };
    let obj = ObjRef::new(schema.as_deref(), &name, ObjKind::Table);

    cmds.push(Cmd::OpenFiltered(obj, Filter { column: target, op: Op::Eq, value }));
}

fn structure_summary(st: &Structure) -> String {
    let parts = [(st.columns.len(), "column"), (st.indexes.len(), "index"), (st.foreign_keys.len(), "foreign key")];
    let txt: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, w)| plural(*n, w)).collect();

    txt.join(" · ")
}

fn plural(n: usize, word: &str) -> String {
    match (n, word) {
        (1, w) => format!("1 {w}"),
        (n, "index") => format!("{n} indexes"),
        (n, w) => format!("{n} {w}s"),
    }
}

fn status_bar(ui: &mut Ui, th: &Theme, tab: &TableTab, rect: Rect) {
    let p = ui.painter();
    p.rect_filled(rect, 0.0, th.panel);
    p.line_segment([pos2(rect.left(), rect.top() + 0.5), pos2(rect.right(), rect.top() + 0.5)], Stroke::new(1.0, th.line));
    let y = rect.center().y;
    let mut x = rect.left() + 12.0;
    let mut item = |text: &str, color: egui::Color32| {
        let r = paint(p, pos2(x, y), Align2::LEFT_CENTER, text, SMALL, 450.0, color, Face::Ui);
        x = r.right() + 16.0;
    };
    if let Some(st) = tab.st.as_ref().filter(|_| tab.view != 0) {
        item(&structure_summary(st), th.dim);
    }

    if let Some(d) = tab.data.as_ref().filter(|_| tab.view == 0) {
        let n = d.rows.len() as u64;
        let rows = match n {
            1 => "1 row".to_string(),
            _ => format!("{} rows", thousands(n)),
        };
        item(&rows, th.dim);
        item(&crate::widgets::fmt_ms(tab.elapsed), th.faint);
    }

    if let Some(s) = tab.grid.sel.filter(|_| tab.view == 0) {
        let ncols = tab.data.as_ref().map(|d| d.columns.len()).unwrap_or(0);
        let (r0, r1) = s.row_range();
        let (c0, c1) = s.col_range(ncols);
        let n = (r1 - r0 + 1) * (c1 - c0 + 1);
        let text = match (s.rows, n) {
            (true, _) => format!("{} rows selected", r1 - r0 + 1),
            (false, 1) => format!("R{} C{}", r0 + 1, c0 + 1),
            (false, n) => format!("{n} cells"),
        };
        item(&text, th.faint);
    }

    let has_pk = tab.st.as_ref().is_some_and(|s| !s.primary_key().is_empty());
    if !tab.editable && tab.st.is_some() && tab.view == 0 && matches!(tab.obj.kind, ObjKind::Table | ObjKind::Collection) {
        let why = match has_pk {
            true => "read-only",
            false => "read-only: no primary key",
        };
        item(why, th.faint);
    }

    let right = format!("{} · {}", tab.obj.display(), match tab.view {
        0 => "data",
        1 => "structure",
        _ => "definition",
    });

    paint(p, pos2(rect.right() - 12.0, y), Align2::RIGHT_CENTER, &right, SMALL, 450.0, th.faint, Face::Ui);
}
