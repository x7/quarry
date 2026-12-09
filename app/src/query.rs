use std::time::Instant;

use egui::{Align2, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use quarry_core::{Batch, Dialect, Output};
use tokio::task::AbortHandle;

use crate::app::Cmd;
use crate::editor::{self, EditorState, Lang, Words};
use crate::grid::{self, Action, GridEvent, GridState};
use crate::store::HistoryItem;
use crate::theme::{Face, MONO, SMALL, Theme, UI, paint};
use crate::widgets::{Btn, Icon, button_icon, fmt_ms, icon_button, thousands};

pub struct QueryTab {
    pub title: String,
    pub sql: String,
    pub editor: EditorState,
    pub lang: Lang,
    pub running: Option<(AbortHandle, Instant)>,
    pub batch: Option<Batch>,
    pub result: usize,
    pub grid: GridState,
    pub split: f32,
    pub history: bool,
    pub ran: String,
}

impl QueryTab {
    pub fn new(title: String, sql: String, lang: Lang) -> Self {
        QueryTab {
            title,
            sql,
            editor: EditorState { focus: true, ..Default::default() },
            lang,
            running: None,
            batch: None,
            result: 0,
            grid: GridState::default(),
            split: 0.42,
            history: false,
            ran: String::new(),
        }
    }

    pub fn current_statement(&self, dialect: Option<Dialect>) -> String {
        if let Some((a, b)) = self.editor.selection {
            return editor::char_slice(&self.sql, a, b);
        }

        let cursor = self.editor.cursor;
        let d = match (self.lang, dialect) {
            (Lang::Sql, Some(d)) => d,
            _ => {
                let (a, b) = editor::paragraph_at(&self.sql, cursor);

                return editor::char_slice(&self.sql, a, b);
            }
        };
        let byte_cursor = self.sql.char_indices().nth(cursor).map(|(b, _)| b).unwrap_or(self.sql.len());
        let ranges = d.split(&self.sql);
        match quarry_core::sql::statement_at(&self.sql, &ranges, byte_cursor) {
            Some((s, e)) => self.sql[s..e].to_string(),
            None => self.sql.clone(),
        }
    }

    pub fn current_output(&self) -> Option<&Output> {
        let b = self.batch.as_ref()?;
        let grids: Vec<&Output> = b.outputs.iter().filter(|o| o.has_grid()).collect();

        grids.get(self.result.min(grids.len().saturating_sub(1))).copied()
    }
}

pub struct QueryEnv<'a> {
    pub words: &'a Words,
    pub dialect: Option<Dialect>,
    pub history: &'a [HistoryItem],
}

pub fn ui(ui: &mut Ui, th: &Theme, tab: &mut QueryTab, env: &QueryEnv, cmds: &mut Vec<Cmd>) {
    let full = ui.available_rect_before_wrap();
    let bar = Rect::from_min_size(full.min, vec2(full.width(), 42.0));
    toolbar(ui, th, tab, bar, env, cmds);

    let body = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max);
    let editor_h = (body.height() * tab.split).clamp(90.0, body.height() - 120.0);
    let ed_rect = Rect::from_min_size(body.min, vec2(body.width(), editor_h));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(ed_rect));
    let out = editor::show(&mut child, th, Id::unique(("editor", tab.title.as_str())), &mut tab.sql, tab.lang, env.words, &mut tab.editor);
    if out.changed {
        cmds.push(Cmd::SaveDraft);
    }

    if out.run_current {
        cmds.push(Cmd::Run(tab.current_statement(env.dialect)));
    }

    if out.run_all {
        cmds.push(Cmd::Run(tab.sql.clone()));
    }

    let handle = Rect::from_min_size(pos2(body.left(), ed_rect.bottom()), vec2(body.width(), 6.0));
    let resp = ui.interact(handle, Id::unique(("split", tab.title.as_str())), Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }

    if resp.dragged() {
        tab.split = ((editor_h + resp.drag_delta().y) / body.height()).clamp(0.12, 0.85);
    }

    ui.painter().rect_filled(handle, 0.0, th.panel);
    ui.painter().line_segment([pos2(handle.left(), handle.top() + 0.5), pos2(handle.right(), handle.top() + 0.5)], Stroke::new(1.0, th.line));
    ui.painter().line_segment([pos2(handle.left(), handle.bottom() - 0.5), pos2(handle.right(), handle.bottom() - 0.5)], Stroke::new(1.0, th.line));

    let res_rect = Rect::from_min_max(pos2(body.left(), handle.bottom()), body.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(res_rect));
    results(&mut child, th, tab, cmds);
    ui.advance_cursor_after_rect(full);

    if tab.history {
        history_popup(ui, th, tab, env, bar, cmds);
    }
}

fn toolbar(ui: &mut Ui, th: &Theme, tab: &mut QueryTab, bar: Rect, env: &QueryEnv, cmds: &mut Vec<Cmd>) {
    ui.painter().rect_filled(bar, 0.0, th.bg);
    ui.painter().line_segment([pos2(bar.left(), bar.bottom() - 0.5), pos2(bar.right(), bar.bottom() - 0.5)], Stroke::new(1.0, th.line));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 7.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let u = &mut child;
    match &tab.running {
        Some((_, started)) => {
            if button_icon(u, th, Some(Icon::Stop), "Stop", Btn::Danger).clicked() {
                cmds.push(Cmd::Stop);
            }

            let secs = started.elapsed().as_secs_f64() * 1000.0;
            crate::widgets::label(u, th, &format!("Running · {}", fmt_ms(secs)), UI, 450.0, Some(th.dim));
            u.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        None => {
            if button_icon(u, th, Some(Icon::Play), "Run", Btn::Primary).on_hover_text("Run statement at cursor or selection (Ctrl+Enter)").clicked() {
                cmds.push(Cmd::Run(tab.current_statement(env.dialect)));
            }

            if button_icon(u, th, None, "Run all", Btn::Normal).on_hover_text("Ctrl+Shift+Enter").clicked() {
                cmds.push(Cmd::Run(tab.sql.clone()));
            }
        }
    }

    u.with_layout(egui::Layout::right_to_left(egui::Align::Center), |u| {
        let hist = crate::widgets::icon_button_sized(u, th, Icon::History, "History", 26.0, tab.history);
        if hist.clicked() {
            tab.history = !tab.history;
        }

        if icon_button(u, th, Icon::Download, "Export result…").clicked() {
            cmds.push(Cmd::Export);
        }

        let hint = match tab.lang {
            Lang::Sql => "SQL",
            Lang::Redis => "Redis commands, one per line",
            Lang::Mongo => "db.collection.find({...})",
            Lang::Flux => "Flux",
            Lang::Console => "",
        };
        crate::widgets::label(u, th, hint, SMALL, 450.0, Some(th.faint));
    });
}

fn results(ui: &mut Ui, th: &Theme, tab: &mut QueryTab, cmds: &mut Vec<Cmd>) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, th.surface);
    let batch = match &tab.batch {
        Some(b) => b.clone(),
        None => {
            let msg = match tab.running.is_some() {
                true => "Running…",
                false => "Run a query to see results here",
            };
            paint(ui.painter(), full.center(), Align2::CENTER_CENTER, msg, UI, 450.0, th.faint, Face::Ui);
            if tab.running.is_some() {
                crate::widgets::spinner(ui, th, full.center() + vec2(0.0, 26.0), 7.0);
            }

            return;
        }
    };

    let grids: Vec<&Output> = batch.outputs.iter().filter(|o| o.has_grid()).collect();
    let tabs_h = 34.0;
    let strip = Rect::from_min_size(full.min, vec2(full.width(), tabs_h));
    ui.painter().rect_filled(strip, 0.0, th.panel);
    ui.painter().line_segment([pos2(strip.left(), strip.bottom() - 0.5), pos2(strip.right(), strip.bottom() - 0.5)], Stroke::new(1.0, th.line));
    let mut x = strip.left() + 8.0;
    let messages_idx = grids.len();
    let mut labels: Vec<String> = grids.iter().enumerate().map(|(i, o)| format!("Result {} · {}", i + 1, thousands(o.rows.len() as u64))).collect();
    labels.push(match &batch.error {
        Some(_) => "Error".to_string(),
        None => "Messages".to_string(),
    });

    if tab.result > messages_idx {
        tab.result = messages_idx;
    }

    if batch.error.is_some() || grids.is_empty() {
        tab.result = match tab.result < messages_idx && batch.error.is_none() {
            true => tab.result,
            false => messages_idx,
        };
    }

    for (i, label) in labels.iter().enumerate() {
        let g = crate::theme::galley(ui.painter(), label, UI - 0.5, 520.0, th.text, Face::Ui);
        let r = Rect::from_min_size(pos2(x, strip.top() + 5.0), vec2(g.size().x + 22.0, tabs_h - 10.0));
        let resp = ui.interact(r, Id::unique(("res-tab", tab.title.as_str(), i)), Sense::click());
        let on = tab.result == i;
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 5.0, crate::app::pick(on, th.raised, th.hover));
        }

        let color = match (i == messages_idx && batch.error.is_some(), on) {
            (true, _) => th.danger,
            (false, true) => th.text,
            (false, false) => th.dim,
        };
        paint(ui.painter(), r.center(), Align2::CENTER_CENTER, label, UI - 0.5, 520.0, color, Face::Ui);
        if resp.clicked() {
            tab.result = i;
            tab.grid.reset();
        }

        x = r.right() + 4.0;
    }

    let total_ms: f64 = batch.outputs.iter().map(|o| o.elapsed_ms).fold(0.0, |a, b| a + b);
    if total_ms > 0.0 {
        paint(ui.painter(), pos2(strip.right() - 12.0, strip.center().y), Align2::RIGHT_CENTER, &fmt_ms(total_ms), SMALL, 450.0, th.faint, Face::Ui);
    }

    let body = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    if tab.result == messages_idx {
        messages(&mut child, th, &batch);

        return;
    }

    let out = grids[tab.result];
    let opts = grid::Opts { editable: false, sortable: false, sort: &[], row_offset: 0, pk: &[], fk: &[] };
    let events = grid::show(&mut child, th, Id::unique(("result-grid", tab.title.as_str(), tab.result)), &mut tab.grid, out, &opts);
    for ev in events {
        if let GridEvent::Menu(a) = ev {
            result_menu(ui, tab, out, a, cmds);
        }
    }

    if out.truncated {
        let r = Rect::from_min_size(pos2(body.right() - 250.0, body.bottom() - 34.0), vec2(236.0, 24.0));
        ui.painter().rect_filled(r, 5.0, th.raised);
        paint(ui.painter(), r.center(), Align2::CENTER_CENTER, "Showing the first 100,000 rows", SMALL, 450.0, th.warn, Face::Ui);
    }
}

fn result_menu(ui: &Ui, tab: &QueryTab, out: &Output, a: Action, cmds: &mut Vec<Cmd>) {
    match a {
        Action::CopyColumn(c) => ui.ctx().copy_text(out.columns[c].name.clone()),
        Action::FilterBy(..) | Action::Inspect | Action::SetNull | Action::SetEmpty | Action::DeleteRows | Action::Duplicate => {}
        other => {
            let obj = quarry_core::ObjRef::new(None, "result", quarry_core::ObjKind::Table);
            cmds.push(Cmd::Copy(crate::table::copy_text(out, tab.grid.sel, &other, &obj)));
        }
    }
}

fn messages(ui: &mut Ui, th: &Theme, batch: &Batch) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(10.0);
        for o in &batch.outputs {
            let detail = match (o.has_grid(), o.affected, &o.message) {
                (true, _, _) => format!("{} rows", thousands(o.rows.len() as u64)),
                (false, Some(n), _) => format!("{} rows affected", thousands(n)),
                (false, None, Some(m)) => m.clone(),
                (false, None, None) => "OK".into(),
            };
            message_row(ui, th, &o.statement, &detail, o.elapsed_ms, th.ok);
        }

        if let (Some(e), failed) = (&batch.error, &batch.failed) {
            ui.add_space(4.0);
            error_box(ui, th, e, failed.as_deref());
        }
    });
}

fn message_row(ui: &mut Ui, th: &Theme, stmt: &str, detail: &str, ms: f64, mark: egui::Color32) {
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.0, mark);
        let first: String = stmt.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ").chars().take(140).collect();
        ui.label(egui::RichText::new(first).monospace().color(th.text));
        crate::widgets::label(ui, th, &format!("{detail} · {}", fmt_ms(ms)), SMALL, 450.0, Some(th.faint));
    });

    ui.add_space(2.0);
}

pub fn error_box(ui: &mut Ui, th: &Theme, e: &str, stmt: Option<&str>) {
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        egui::Frame::new()
            .fill(th.danger.gamma_multiply(0.09))
            .stroke(Stroke::new(1.0, th.danger.gamma_multiply(0.45)))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 30.0).min(900.0));
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(crate::theme::rich(e, UI, 560.0, th.danger)).wrap());
                    if let Some(s) = stmt {
                        ui.add_space(6.0);
                        let short: String = s.chars().take(600).collect();
                        ui.add(egui::Label::new(egui::RichText::new(short).font(egui::FontId::monospace(MONO - 0.5)).color(th.dim)).wrap());
                    }
                });
            });
    });
}

fn history_popup(ui: &mut Ui, th: &Theme, tab: &mut QueryTab, env: &QueryEnv, bar: Rect, cmds: &mut Vec<Cmd>) {
    let area = egui::Area::new(Id::unique(("history", tab.title.as_str()))).order(egui::Order::Foreground).fixed_pos(pos2(bar.right() - 470.0, bar.bottom() + 4.0));
    let resp = area.show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.set_width(456.0);
            ui.set_max_height(420.0);
            if env.history.is_empty() {
                ui.add_space(8.0);
                crate::widgets::label(ui, th, "No queries yet", UI, 450.0, Some(th.faint));
                ui.add_space(8.0);
            }

            egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                for h in env.history.iter().take(100) {
                    let first: String = h.sql.lines().map(str::trim).collect::<Vec<_>>().join(" ").chars().take(70).collect();
                    let color = match h.ok {
                        true => th.text,
                        false => th.danger,
                    };
                    let r = ui.add(egui::Button::new(egui::RichText::new(first).monospace().color(color)).frame(false).min_size(vec2(440.0, 24.0)));
                    if r.clicked() {
                        tab.editor.insert = Some(format!("{}\n", h.sql));
                        tab.history = false;
                        cmds.push(Cmd::SaveDraft);
                    }
                }
            });
        });
    });

    if resp.response.clicked_elsewhere() {
        tab.history = false;
    }
}
