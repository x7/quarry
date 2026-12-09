use egui::{Align2, Color32, CursorIcon, Event, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use quarry_core::{Cell, Column};

use crate::theme::{Face, MONO, SMALL, Theme, clipped, paint};

pub const ROW_H: f32 = 25.0;
pub const HEAD_H: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowState {
    Normal,
    Inserted,
    Deleted,
}

pub trait Source {
    fn columns(&self) -> &[Column];
    fn len(&self) -> usize;
    fn value(&self, r: usize, c: usize) -> Option<&str>;

    fn state(&self, _r: usize) -> RowState {
        RowState::Normal
    }

    fn edited(&self, _r: usize, _c: usize) -> bool {
        false
    }
}

impl Source for quarry_core::Output {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    fn len(&self) -> usize {
        self.rows.len()
    }

    fn value(&self, r: usize, c: usize) -> Option<&str> {
        self.rows.get(r)?.get(c)?.as_deref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sel {
    pub anchor: (usize, usize),
    pub head: (usize, usize),
    pub rows: bool,
}

impl Sel {
    pub fn cell(r: usize, c: usize) -> Sel {
        Sel { anchor: (r, c), head: (r, c), rows: false }
    }

    pub fn row_range(&self) -> (usize, usize) {
        (self.anchor.0.min(self.head.0), self.anchor.0.max(self.head.0))
    }

    pub fn col_range(&self, ncols: usize) -> (usize, usize) {
        if self.rows {
            return (0, ncols.saturating_sub(1));
        }

        (self.anchor.1.min(self.head.1), self.anchor.1.max(self.head.1))
    }

    pub fn contains(&self, r: usize, c: usize, ncols: usize) -> bool {
        let (r0, r1) = self.row_range();
        let (c0, c1) = self.col_range(ncols);

        r >= r0 && r <= r1 && c >= c0 && c <= c1
    }
}

pub struct Editing {
    pub row: usize,
    pub col: usize,
    pub buf: String,
    pub fresh: bool,
    pub select: bool,
}

#[derive(Default)]
pub struct GridState {
    pub widths: Vec<f32>,
    pub sel: Option<Sel>,
    pub editing: Option<Editing>,
    resizing: Option<(usize, f32, f32)>,
    selecting: bool,
    pub reveal: bool,
}

impl GridState {
    pub fn reset(&mut self) {
        self.widths.clear();
        self.sel = None;
        self.editing = None;
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Copy,
    CopyHeaders,
    CopyCsv,
    CopyJson,
    CopyInsert,
    CopyColumn(usize),
    SetNull,
    SetEmpty,
    DeleteRows,
    Duplicate,
    FilterBy(usize, Option<String>),
    FollowKey(usize, String),
    Inspect,
}

#[derive(Clone, Debug)]
pub enum GridEvent {
    Edit { row: usize, col: usize, value: Cell },
    Paste { row: usize, col: usize, text: String },
    Sort { col: usize, add: bool },
    Menu(Action),
    SelectionChanged,
}

pub struct Opts<'a> {
    pub editable: bool,
    pub sortable: bool,
    pub sort: &'a [(String, bool)],
    pub row_offset: u64,
    pub pk: &'a [String],
    pub fk: &'a [String],
}

fn preview(v: &str) -> String {
    let mut out: String = v.chars().take(240).collect();
    if out.contains(['\n', '\r', '\t']) {
        out = out.replace("\r\n", " ↵ ").replace(['\n', '\r'], " ↵ ").replace('\t', "  ");
    }

    out
}

fn auto_width(painter: &egui::Painter, th: &Theme, src: &dyn Source, c: usize) -> f32 {
    let col = &src.columns()[c];
    let ty = clipped(painter, &col.type_name.to_lowercase(), 10.5, 400.0, th.faint, Face::Mono, 120.0).size().x;
    let head = clipped(painter, &col.name, 12.5, 600.0, th.text, Face::Ui, 1000.0).size().x + ty + 60.0;
    let mut best: usize = 0;
    for r in 0..src.len().min(60) {
        let n = src.value(r, c).map(|v| preview(v).chars().count()).unwrap_or(4);
        best = best.max(n);
    }

    let body = best as f32 * 7.6 + 22.0;

    head.max(body).clamp(64.0, 400.0)
}

fn gutter_width(len: usize, offset: u64) -> f32 {
    let digits = ((len as u64 + offset).max(1) as f64).log10().floor() as f32 + 1.0;

    (digits * 7.6 + 22.0).max(40.0)
}

struct Geo {
    origin: Pos2,
    gutter: f32,
    xs: Vec<f32>,
    view: Rect,
}

impl Geo {
    fn col_at(&self, x: f32) -> Option<usize> {
        let cx = x - self.origin.x;
        if cx < self.gutter {
            return None;
        }

        self.xs.windows(2).position(|w| cx >= w[0] && cx < w[1])
    }

    fn row_at(&self, y: f32) -> Option<usize> {
        let cy = y - self.origin.y - HEAD_H;
        if cy < 0.0 {
            return None;
        }

        Some((cy / ROW_H) as usize)
    }

    fn cell_rect(&self, r: usize, c: usize) -> Rect {
        let x0 = self.origin.x + self.xs[c];
        let y0 = self.origin.y + HEAD_H + r as f32 * ROW_H;

        Rect::from_min_max(pos2(x0, y0), pos2(self.origin.x + self.xs[c + 1], y0 + ROW_H))
    }

    fn header_y(&self) -> f32 {
        self.view.top()
    }

    fn gutter_x(&self) -> f32 {
        self.view.left()
    }
}

pub fn show(ui: &mut Ui, th: &Theme, id: Id, st: &mut GridState, src: &dyn Source, opts: &Opts) -> Vec<GridEvent> {
    let mut events = Vec::new();
    let ncols = src.columns().len();
    let painter = ui.painter().clone();
    if st.widths.len() != ncols {
        st.widths = (0..ncols).map(|c| auto_width(&painter, th, src, c)).collect();
    }

    let gutter = gutter_width(src.len(), opts.row_offset);
    let mut xs = vec![gutter];
    for w in &st.widths {
        xs.push(xs.last().copied().unwrap_or(0.0) + w);
    }

    let total = vec2(xs.last().copied().unwrap_or(gutter) + 60.0, HEAD_H + src.len() as f32 * ROW_H + 6.0);
    let bg = th.surface;
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0.0, bg);

    egui::ScrollArea::both().id_salt(id.with("scroll")).auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
        let origin = ui.max_rect().min;
        ui.set_min_size(total);
        let view = Rect::from_min_size(origin + viewport.min.to_vec2(), viewport.size());
        let geo = Geo { origin, gutter, xs, view };
        let resp = ui.interact(view, id, Sense::click_and_drag());
        interact(ui, th, st, src, opts, &geo, &resp, &mut events);
        keyboard(ui, st, src, opts, &geo, &resp, &mut events);
        reveal(ui, st, src.columns().len(), &geo);
        draw(ui, th, st, src, opts, &geo);
        edit_overlay(ui, th, st, &geo, resp.id, &mut events);
        context_menu(st, src, opts, &resp, &mut events);
    });

    events
}

fn interact(ui: &mut Ui, th: &Theme, st: &mut GridState, src: &dyn Source, opts: &Opts, geo: &Geo, resp: &egui::Response, events: &mut Vec<GridEvent>) {
    let ncols = src.columns().len();
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let shift = ui.input(|i| i.modifiers.shift);
    let pos = match pointer {
        Some(p) if geo.view.contains(p) || st.resizing.is_some() || st.selecting => p,
        _ => return,
    };
    let in_header = pos.y < geo.header_y() + HEAD_H;
    let in_gutter = pos.x < geo.gutter_x() + geo.gutter;
    let edge = (0..ncols).find(|c| (pos.x - (geo.origin.x + geo.xs[c + 1])).abs() < 4.0);

    if in_header && edge.is_some() && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    if st.resizing.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let pressed = ui.input(|i| i.pointer.primary_pressed()) && resp.hovered();
    let down = ui.input(|i| i.pointer.primary_down());
    if !down {
        st.resizing = None;
        st.selecting = false;
    }

    if let Some((c, w0, x0)) = st.resizing {
        st.widths[c] = (w0 + pos.x - x0).max(44.0);

        return;
    }

    if in_header && pressed && edge.is_some() {
        let c = edge.unwrap_or(0);
        st.resizing = Some((c, st.widths[c], pos.x));

        return;
    }

    if in_header && resp.double_clicked() && edge.is_some() {
        let c = edge.unwrap_or(0);
        st.widths[c] = auto_width(ui.painter(), th, src, c);

        return;
    }

    if in_header && resp.clicked() && !in_gutter && opts.sortable {
        if let Some(c) = geo.col_at(pos.x) {
            events.push(GridEvent::Sort { col: c, add: shift });
        }

        return;
    }

    if in_header && in_gutter && resp.clicked() && src.len() > 0 {
        st.sel = Some(Sel { anchor: (0, 0), head: (src.len() - 1, ncols.saturating_sub(1)), rows: true });
        events.push(GridEvent::SelectionChanged);

        return;
    }

    if in_header {
        return;
    }

    let row = geo.row_at(pos.y).map(|r| r.min(src.len().saturating_sub(1)));
    let col = match in_gutter {
        true => Some(0),
        false => geo.col_at(pos.x).or(Some(ncols.saturating_sub(1))),
    };
    let (r, c) = match (row, col, src.len() > 0) {
        (Some(r), Some(c), true) => (r, c),
        _ => return,
    };

    if pressed {
        resp.request_focus();
        commit_edit(st, events);
        let rows = in_gutter;
        st.sel = match (shift, st.sel) {
            (true, Some(s)) => Some(Sel { head: (r, c), ..s }),
            _ => Some(Sel { anchor: (r, c), head: (r, c), rows }),
        };
        st.selecting = true;
        events.push(GridEvent::SelectionChanged);
    }

    if st.selecting && down && !pressed {
        if let Some(s) = st.sel.as_mut() {
            if s.head != (r, c) {
                s.head = (r, c);
                events.push(GridEvent::SelectionChanged);
            }
        }
    }

    if resp.secondary_clicked() && !st.sel.is_some_and(|s| s.contains(r, c, ncols)) {
        st.sel = Some(Sel { anchor: (r, c), head: (r, c), rows: in_gutter });
        events.push(GridEvent::SelectionChanged);
    }

    if resp.double_clicked() && !in_gutter {
        start_edit(st, src, opts, r, c);
        if st.editing.is_none() {
            events.push(GridEvent::Menu(Action::Inspect));
        }
    }
}

fn start_edit(st: &mut GridState, src: &dyn Source, opts: &Opts, r: usize, c: usize) {
    if !opts.editable || src.state(r) == RowState::Deleted {
        return;
    }

    let buf = src.value(r, c).unwrap_or("").to_string();
    st.editing = Some(Editing { row: r, col: c, buf, fresh: true, select: true });
}

fn commit_edit(st: &mut GridState, events: &mut Vec<GridEvent>) {
    let ed = match st.editing.take() {
        Some(e) => e,
        None => return,
    };
    events.push(GridEvent::Edit { row: ed.row, col: ed.col, value: Some(ed.buf) });
}

fn moved(sel: Sel, dr: i64, dc: i64, extend: bool, rows: usize, cols: usize) -> Sel {
    let (r, c) = sel.head;
    let nr = (r as i64 + dr).clamp(0, rows.saturating_sub(1) as i64) as usize;
    let nc = (c as i64 + dc).clamp(0, cols.saturating_sub(1) as i64) as usize;
    match extend {
        true => Sel { head: (nr, nc), ..sel },
        false => Sel::cell(nr, nc),
    }
}

fn keyboard(ui: &mut Ui, st: &mut GridState, src: &dyn Source, opts: &Opts, geo: &Geo, resp: &egui::Response, events: &mut Vec<GridEvent>) {
    if !resp.has_focus() || st.editing.is_some() {
        return;
    }

    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false }));
    let (rows, cols) = (src.len(), src.columns().len());
    let sel = match st.sel {
        Some(s) => s,
        None => {
            if rows > 0 && ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowRight)) {
                st.sel = Some(Sel::cell(0, 0));
            }

            return;
        }
    };

    let page = (geo.view.height() / ROW_H).floor() as i64 - 2;
    let input = ui.input(|i| i.clone());
    let shift = input.modifiers.shift;
    let keys: [(Key, i64, i64); 8] = [
        (Key::ArrowUp, -1, 0),
        (Key::ArrowDown, 1, 0),
        (Key::ArrowLeft, 0, -1),
        (Key::ArrowRight, 0, 1),
        (Key::PageUp, -page, 0),
        (Key::PageDown, page, 0),
        (Key::Home, 0, -(cols as i64)),
        (Key::End, 0, cols as i64),
    ];
    for (k, dr, dc) in keys {
        if input.key_pressed(k) {
            st.sel = Some(moved(sel, dr, dc, shift, rows, cols));
            st.reveal = true;
            events.push(GridEvent::SelectionChanged);
        }
    }

    if input.key_pressed(Key::Tab) {
        st.sel = Some(moved(sel, 0, if_shift(shift), false, rows, cols));
        st.reveal = true;
        events.push(GridEvent::SelectionChanged);
    }

    if input.modifiers.command && input.key_pressed(Key::A) && rows > 0 {
        st.sel = Some(Sel { anchor: (0, 0), head: (rows - 1, cols - 1), rows: false });
        events.push(GridEvent::SelectionChanged);
    }

    if input.key_pressed(Key::Enter) || input.key_pressed(Key::F2) {
        start_edit(st, src, opts, sel.head.0, sel.head.1);
    }

    if (input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace)) && opts.editable {
        let action = match sel.rows {
            true => Action::DeleteRows,
            false => Action::SetNull,
        };
        events.push(GridEvent::Menu(action));
    }

    if input.key_pressed(Key::Space) && input.modifiers.is_none() {
        events.push(GridEvent::Menu(Action::Inspect));
    }

    for ev in &input.events {
        match ev {
            Event::Copy => events.push(GridEvent::Menu(Action::Copy)),
            Event::Paste(text) if opts.editable => events.push(GridEvent::Paste { row: sel.head.0.min(sel.anchor.0), col: sel.head.1.min(sel.anchor.1), text: text.clone() }),
            Event::Text(t) if opts.editable && !input.modifiers.command && !t.trim().is_empty() => {
                st.editing = Some(Editing { row: sel.head.0, col: sel.head.1, buf: t.clone(), fresh: true, select: false });
            }
            _ => {}
        }
    }
}

fn reveal(ui: &Ui, st: &mut GridState, cols: usize, geo: &Geo) {
    let s = match st.sel.filter(|_| st.reveal) {
        Some(s) => s,
        None => return,
    };
    st.reveal = false;
    let mut rect = geo.cell_rect(s.head.0, s.head.1.min(cols.saturating_sub(1)));
    rect.min.y -= HEAD_H;
    rect.min.x -= geo.gutter;
    ui.scroll_to_rect(rect, None);
}

fn if_shift(shift: bool) -> i64 {
    match shift {
        true => -1,
        false => 1,
    }
}

fn draw(ui: &Ui, th: &Theme, st: &GridState, src: &dyn Source, opts: &Opts, geo: &Geo) {
    let p = ui.painter_at(geo.view);
    let ncols = src.columns().len();
    let rows = src.len();
    let first = ((geo.view.top() - geo.origin.y - HEAD_H).max(0.0) / ROW_H) as usize;
    let last = (((geo.view.bottom() - geo.origin.y) / ROW_H) as usize + 1).min(rows);
    let c_first = (0..ncols).find(|c| geo.origin.x + geo.xs[c + 1] >= geo.view.left() + geo.gutter).unwrap_or(ncols);
    let c_last = (0..ncols).rev().find(|c| geo.origin.x + geo.xs[*c] <= geo.view.right()).map(|c| c + 1).unwrap_or(0);
    let cols = src.columns();
    let line = Stroke::new(1.0, th.line_soft);

    for r in first..last {
        let y0 = geo.origin.y + HEAD_H + r as f32 * ROW_H;
        let row_rect = Rect::from_min_max(pos2(geo.view.left(), y0), pos2(geo.view.right(), y0 + ROW_H));
        let state = src.state(r);
        let tint = match state {
            RowState::Inserted => Some(th.ok.gamma_multiply(0.12)),
            RowState::Deleted => Some(th.danger.gamma_multiply(0.12)),
            RowState::Normal if r % 2 == 1 => Some(th.zebra),
            RowState::Normal => None,
        };
        if let Some(t) = tint {
            p.rect_filled(row_rect, 0.0, t);
        }

        for c in c_first..c_last.min(ncols) {
            let rect = geo.cell_rect(r, c);
            draw_cell(&p, th, src, &cols[c], rect, r, c, st);
        }

        p.line_segment([pos2(geo.view.left(), y0 + ROW_H - 0.5), pos2(geo.origin.x + geo.xs[ncols], y0 + ROW_H - 0.5)], line);
        if state == RowState::Deleted {
            p.line_segment([pos2(geo.origin.x + geo.gutter, y0 + ROW_H / 2.0), pos2(geo.origin.x + geo.xs[ncols], y0 + ROW_H / 2.0)], Stroke::new(1.0, th.danger.gamma_multiply(0.7)));
        }
    }

    for c in c_first..c_last.min(ncols) {
        let x = geo.origin.x + geo.xs[c + 1] - 0.5;
        let bottom = (geo.origin.y + HEAD_H + rows as f32 * ROW_H).min(geo.view.bottom());
        p.line_segment([pos2(x, geo.view.top()), pos2(x, bottom)], line);
    }

    draw_selection(&p, th, st, ncols, geo, first, last);
    draw_gutter(&p, th, st, rows, opts, geo, first, last);
    draw_header(&p, th, src, opts, geo, c_first, c_last.min(ncols));
}

#[allow(clippy::too_many_arguments)]
fn draw_cell(p: &egui::Painter, th: &Theme, src: &dyn Source, col: &Column, rect: Rect, r: usize, c: usize, st: &GridState) {
    if src.edited(r, c) {
        p.rect_filled(rect.shrink(0.5), 0.0, th.warn.gamma_multiply(0.16));
    }

    if st.editing.as_ref().is_some_and(|e| e.row == r && e.col == c) {
        return;
    }

    let inner = rect.shrink2(vec2(8.0, 0.0));
    let value = src.value(r, c);
    let (text, color, face) = match value {
        None => ("NULL".to_string(), th.faint, Face::MonoItalic),
        Some("") => ("".to_string(), th.faint, Face::Mono),
        Some(v) => (preview(v), th.kind_color(col.kind), Face::Mono),
    };
    let g = clipped(p, &text, MONO, 400.0, color, face, inner.width());
    let x = match col.kind.numeric() && value.is_some() {
        true => inner.right() - g.size().x,
        false => inner.left(),
    };
    p.galley(pos2(x, inner.center().y - g.size().y / 2.0), g, color);
}

fn draw_selection(p: &egui::Painter, th: &Theme, st: &GridState, ncols: usize, geo: &Geo, first: usize, last: usize) {
    let sel = match st.sel {
        Some(s) if ncols > 0 => s,
        _ => return,
    };
    let (r0, r1) = sel.row_range();
    let (c0, c1) = sel.col_range(ncols);
    if r1 < first || r0 > last {
        return;
    }

    let a = geo.cell_rect(r0, c0);
    let b = geo.cell_rect(r1, c1.min(ncols - 1));
    let rect = Rect::from_min_max(a.min, b.max);
    p.rect_filled(rect, 0.0, th.sel());
    p.rect_stroke(rect, 0.0, Stroke::new(1.0, th.accent.gamma_multiply(0.7)), StrokeKind::Inside);
    if !sel.rows {
        let head = geo.cell_rect(sel.head.0, sel.head.1.min(ncols - 1));
        p.rect_stroke(head, 0.0, Stroke::new(1.6, th.accent), StrokeKind::Inside);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_gutter(p: &egui::Painter, th: &Theme, st: &GridState, rows: usize, opts: &Opts, geo: &Geo, first: usize, last: usize) {
    let x0 = geo.gutter_x();
    let bottom = (geo.origin.y + HEAD_H + rows as f32 * ROW_H).min(geo.view.bottom());
    let rect = Rect::from_min_max(pos2(x0, geo.view.top()), pos2(x0 + geo.gutter, bottom));
    p.rect_filled(rect, 0.0, th.panel);
    p.line_segment([pos2(rect.right() - 0.5, rect.top()), pos2(rect.right() - 0.5, rect.bottom())], Stroke::new(1.0, th.line));
    let range = st.sel.map(|s| s.row_range());
    for r in first..last.min(rows) {
        let y = geo.origin.y + HEAD_H + r as f32 * ROW_H;
        let on = range.is_some_and(|(a, b)| r >= a && r <= b);
        if on {
            p.rect_filled(Rect::from_min_max(pos2(x0, y), pos2(rect.right() - 1.0, y + ROW_H)), 0.0, th.sel());
        }

        let col = match on {
            true => th.text,
            false => th.faint,
        };
        paint(p, pos2(rect.right() - 9.0, y + ROW_H / 2.0), Align2::RIGHT_CENTER, &(r as u64 + 1 + opts.row_offset).to_string(), SMALL, 400.0, col, Face::Mono);
    }
}

fn draw_header(p: &egui::Painter, th: &Theme, src: &dyn Source, opts: &Opts, geo: &Geo, c0: usize, c1: usize) {
    let y0 = geo.header_y();
    let bar = Rect::from_min_max(pos2(geo.view.left(), y0), pos2(geo.view.right(), y0 + HEAD_H));
    p.rect_filled(bar, 0.0, th.panel);
    p.line_segment([pos2(bar.left(), bar.bottom() - 0.5), pos2(bar.right(), bar.bottom() - 0.5)], Stroke::new(1.0, th.line));
    let cols = src.columns();
    for c in c0..c1 {
        let x0 = geo.origin.x + geo.xs[c];
        let x1 = geo.origin.x + geo.xs[c + 1];
        let rect = Rect::from_min_max(pos2(x0, y0), pos2(x1, y0 + HEAD_H));
        let col = &cols[c];
        let sort = opts.sort.iter().position(|(n, _)| *n == col.name);
        let reserve = match sort {
            Some(_) => 22.0,
            None => 10.0,
        };
        let lead = key_mark(p, th, rect, opts, &col.name);
        let name = clipped(p, &col.name, 12.5, 600.0, th.text, Face::Ui, rect.width() - 10.0 - reserve - lead);
        let name_w = name.size().x;
        p.galley(pos2(rect.left() + 9.0 + lead, rect.center().y - name.size().y / 2.0), name, th.text);
        let type_room = rect.width() - name_w - 26.0 - reserve - lead;
        if type_room > 30.0 && !col.type_name.is_empty() {
            let t = clipped(p, &col.type_name.to_lowercase(), 10.5, 400.0, th.faint, Face::Mono, type_room);
            p.galley(pos2(rect.left() + 15.0 + name_w + lead, rect.center().y - t.size().y / 2.0 + 0.5), t, th.faint);
        }

        if let Some(i) = sort {
            let r = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), Vec2::splat(11.0));
            draw_arrow(p, r, opts.sort[i].1, th.accent);
        }

        p.line_segment([pos2(x1 - 0.5, rect.top() + 6.0), pos2(x1 - 0.5, rect.bottom() - 6.0)], Stroke::new(1.0, th.line));
    }

    let corner = Rect::from_min_size(pos2(geo.gutter_x(), y0), vec2(geo.gutter, HEAD_H));
    p.rect_filled(corner, 0.0, th.panel);
    p.line_segment([pos2(corner.right() - 0.5, corner.top()), pos2(corner.right() - 0.5, corner.bottom())], Stroke::new(1.0, th.line));
    p.line_segment([pos2(corner.left(), corner.bottom() - 0.5), pos2(corner.right(), corner.bottom() - 0.5)], Stroke::new(1.0, th.line));
}

fn key_mark(p: &egui::Painter, th: &Theme, rect: Rect, opts: &Opts, name: &str) -> f32 {
    let is = |list: &[String]| list.iter().any(|k| k == name);
    let color = match (is(opts.pk), is(opts.fk)) {
        (true, _) => th.warn,
        (false, true) => th.dim,
        _ => return 0.0,
    };
    let r = Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(12.0));
    crate::widgets::icon(p, r, crate::widgets::Icon::Key, color);

    16.0
}

fn draw_arrow(p: &egui::Painter, r: Rect, up: bool, color: Color32) {
    let (a, b, c) = match up {
        true => (pos2(r.left(), r.bottom() - 2.0), pos2(r.center().x, r.top() + 2.0), pos2(r.right(), r.bottom() - 2.0)),
        false => (pos2(r.left(), r.top() + 2.0), pos2(r.center().x, r.bottom() - 2.0), pos2(r.right(), r.top() + 2.0)),
    };
    p.add(egui::Shape::line(vec![a, b, c], Stroke::new(1.5, color)));
}

fn edit_overlay(ui: &mut Ui, th: &Theme, st: &mut GridState, geo: &Geo, grid_id: Id, events: &mut Vec<GridEvent>) {
    let ed = match st.editing.as_mut() {
        Some(e) => e,
        None => return,
    };
    if ed.col + 1 >= geo.xs.len() {
        st.editing = None;

        return;
    }

    let rect = geo.cell_rect(ed.row, ed.col).expand2(vec2(0.0, 1.0));
    ui.painter().rect_filled(rect, 0.0, th.raised);
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.5, th.accent), StrokeKind::Inside);
    let edit_id = Id::unique("grid-cell-editor");
    let font_h = ui.fonts_mut(|f| f.row_height(&egui::FontId::monospace(MONO)));
    let pad_y = ((rect.height() - font_h) / 2.0).max(0.0);
    let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    let tab = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab));
    let escape = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let pad = egui::Margin { left: 8, right: 8, top: pad_y.floor() as i8, bottom: pad_y.ceil() as i8 };
    let text = egui::TextEdit::singleline(&mut ed.buf).id(edit_id).frame(egui::Frame::NONE.inner_margin(pad)).font(egui::FontId::monospace(MONO)).desired_width(rect.width() - 16.0).lock_focus(true);
    let resp = ui.put(rect, text);
    if ed.fresh {
        resp.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
            let n = ed.buf.chars().count();
            let from = match ed.select {
                true => 0,
                false => n,
            };
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(from), egui::text::CCursor::new(n))));
            state.store(ui.ctx(), edit_id);
        }

        ed.fresh = false;

        return;
    }

    if escape {
        st.editing = None;
        ui.memory_mut(|m| m.request_focus(grid_id));

        return;
    }

    let (row, col) = (ed.row, ed.col);
    if enter || tab {
        ui.memory_mut(|m| m.request_focus(grid_id));
    }

    if enter || tab || resp.lost_focus() {
        commit_edit(st, events);
        st.sel = Some(Sel::cell(row, (col + tab as usize).min(geo.xs.len().saturating_sub(2))));
    }
}

fn context_menu(st: &mut GridState, src: &dyn Source, opts: &Opts, resp: &egui::Response, events: &mut Vec<GridEvent>) {
    let sel = st.sel;
    resp.context_menu(|ui| {
        ui.set_min_width(200.0);
        let mut pick = |ui: &mut Ui, label: &str, a: Action| {
            if ui.button(label).clicked() {
                events.push(GridEvent::Menu(a));
                ui.close();
            }
        };
        pick(ui, "Copy", Action::Copy);
        pick(ui, "Copy with headers", Action::CopyHeaders);
        ui.menu_button("Copy as", |ui| {
            pick(ui, "CSV", Action::CopyCsv);
            pick(ui, "JSON", Action::CopyJson);
            pick(ui, "SQL INSERT", Action::CopyInsert);
        });

        if let Some(s) = sel {
            let c = s.head.1.min(src.columns().len().saturating_sub(1));
            pick(ui, "Copy column name", Action::CopyColumn(c));
            ui.separator();
            let v = src.value(s.head.0, c).map(str::to_string);
            let label = format!("Filter {} = {}", src.columns()[c].name, preview(v.as_deref().unwrap_or("NULL")).chars().take(24).collect::<String>());
            if let Some(v) = v.clone().filter(|_| opts.fk.contains(&src.columns()[c].name)) {
                pick(ui, "Go to referenced row", Action::FollowKey(c, v));
            }

            pick(ui, &label, Action::FilterBy(c, v));
            pick(ui, "Open in inspector", Action::Inspect);
        }

        if !opts.editable {
            return;
        }

        ui.separator();
        pick(ui, "Set NULL", Action::SetNull);
        pick(ui, "Set empty", Action::SetEmpty);
        pick(ui, "Duplicate row", Action::Duplicate);
        pick(ui, "Delete row", Action::DeleteRows);
    });
}

pub fn selected_rows(sel: Option<Sel>) -> Vec<usize> {
    match sel {
        Some(s) => {
            let (a, b) = s.row_range();
            (a..=b).collect()
        }
        None => Vec::new(),
    }
}

