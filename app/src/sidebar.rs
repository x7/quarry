use std::collections::HashSet;

use egui::{Align2, Id, Rect, Sense, Ui, pos2, vec2};
use quarry_core::{Obj, ObjKind, SchemaNode};

use crate::app::Cmd;
use crate::theme::{Face, SMALL, Theme, UI, clipped, paint};
use crate::widgets::{Icon, fmt_count, icon, icon_button};

const ROW: f32 = 26.0;

enum Line<'a> {
    Schema(&'a SchemaNode, bool, usize),
    Group(String, ObjKind, bool, usize),
    Item(&'a Obj, usize),
}

pub struct SideState<'a> {
    pub tree: &'a [SchemaNode],
    pub collapsed: &'a mut HashSet<String>,
    pub filter: &'a mut String,
    pub selected: Option<&'a quarry_core::ObjRef>,
    pub loading: bool,
    pub error: Option<&'a str>,
}

fn kinds_in(node: &SchemaNode) -> Vec<ObjKind> {
    let mut out: Vec<ObjKind> = Vec::new();
    for o in &node.objects {
        if !out.contains(&o.obj.kind) {
            out.push(o.obj.kind);
        }
    }

    out.sort_by_key(|k| *k as u8);

    out
}

fn flatten<'a>(tree: &'a [SchemaNode], collapsed: &HashSet<String>, filter: &str) -> Vec<Line<'a>> {
    let f = filter.to_lowercase();
    let single = tree.len() == 1;
    let mut lines = Vec::new();
    for node in tree {
        let key = format!("s:{}", node.name);
        let open = !collapsed.contains(&key) || !f.is_empty();
        let base = match single {
            true => 0,
            false => 1,
        };
        if !single {
            lines.push(Line::Schema(node, open, node.objects.len()));
        }

        if !open {
            continue;
        }

        add_groups(&mut lines, node, collapsed, &f, base);
    }

    lines
}

fn add_groups<'a>(lines: &mut Vec<Line<'a>>, node: &'a SchemaNode, collapsed: &HashSet<String>, f: &str, base: usize) {
    for kind in kinds_in(node) {
        let items: Vec<&Obj> = node.objects.iter().filter(|o| o.obj.kind == kind && (f.is_empty() || o.obj.name.to_lowercase().contains(f))).collect();
        if items.is_empty() {
            continue;
        }

        let key = format!("g:{}:{}", node.name, kind.label());
        let shut_by_default = kind == ObjKind::Sequence;
        let open = collapsed.contains(&key) == shut_by_default || !f.is_empty();
        lines.push(Line::Group(format!("{}:{}", node.name, kind.label()), kind, open, items.len()));
        if !open {
            continue;
        }

        lines.extend(items.into_iter().map(|o| Line::Item(o, base + 1)));
    }
}

pub fn ui(ui: &mut Ui, th: &Theme, s: SideState, cmds: &mut Vec<Cmd>) {
    let full = ui.max_rect();
    ui.expand_to_include_rect(full);
    ui.painter().rect_filled(full, 0.0, th.panel);

    let top = Rect::from_min_size(full.min, vec2(full.width(), 44.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(top.shrink2(vec2(10.0, 8.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let search = egui::TextEdit::singleline(s.filter)
        .hint_text(crate::theme::rich("Filter objects", UI, 400.0, th.faint))
        .desired_width(full.width() - 52.0)
        .margin(vec2(26.0, 5.0))
        .id(Id::unique("sidebar-filter"));
    let r = child.add(search);
    icon(child.painter(), Rect::from_center_size(pos2(r.rect.left() + 13.0, r.rect.center().y), vec2(13.0, 13.0)), Icon::Search, th.faint);
    if icon_button(&mut child, th, Icon::Refresh, "Refresh").clicked() {
        cmds.push(Cmd::RefreshTree);
    }

    let body = Rect::from_min_max(pos2(full.left(), top.bottom()), full.max);
    if s.loading && s.tree.is_empty() {
        crate::widgets::spinner(ui, th, body.center_top() + vec2(0.0, 40.0), 7.0);

        return;
    }

    if let Some(e) = s.error {
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink(14.0)));
        crate::widgets::label(&mut c, th, e, SMALL, 450.0, Some(th.danger));

        return;
    }

    let lines = flatten(s.tree, s.collapsed, s.filter);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    let mut toggles: Vec<String> = Vec::new();
    child.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("tree").auto_shrink([false, false]).show_rows(&mut child, ROW, lines.len(), |ui, range| {
        for line in &lines[range] {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            match line {
                Line::Schema(node, open, n) => {
                    if row_header(ui, th, rect, &resp, &node.name, *open, *n, 0, false) {
                        toggles.push(format!("s:{}", node.name));
                    }
                }
                Line::Group(key, kind, open, n) => {
                    let indent = match s.tree.len() {
                        1 => 0,
                        _ => 1,
                    };
                    if row_header(ui, th, rect, &resp, kind.label(), *open, *n, indent, true) {
                        toggles.push(format!("g:{key}"));
                    }
                }
                Line::Item(obj, depth) => item(ui, th, rect, &resp, obj, *depth, s.selected == Some(&obj.obj), cmds),
            }
        }
    });

    for t in toggles {
        if !s.collapsed.remove(&t) {
            s.collapsed.insert(t);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn row_header(ui: &Ui, th: &Theme, rect: Rect, resp: &egui::Response, label: &str, open: bool, n: usize, depth: usize, group: bool) -> bool {
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(vec2(6.0, 1.0)), 4.0, th.hover);
    }

    let x = rect.left() + 12.0 + depth as f32 * 14.0;
    let chev = match open {
        true => Icon::ChevronDown,
        false => Icon::ChevronRight,
    };
    icon(ui.painter(), Rect::from_center_size(pos2(x + 5.0, rect.center().y), vec2(11.0, 11.0)), chev, th.faint);
    let (size, weight, color, text) = match group {
        true => (SMALL - 0.5, 620.0, th.faint, label.to_uppercase()),
        false => (UI, 620.0, th.text, label.to_string()),
    };
    let r = paint(ui.painter(), pos2(x + 16.0, rect.center().y), Align2::LEFT_CENTER, &text, size, weight, color, Face::Ui);
    paint(ui.painter(), pos2(r.right() + 7.0, rect.center().y), Align2::LEFT_CENTER, &n.to_string(), SMALL - 0.5, 450.0, th.faint.gamma_multiply(0.8), Face::Ui);

    resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn item(ui: &Ui, th: &Theme, rect: Rect, resp: &egui::Response, obj: &Obj, depth: usize, selected: bool, cmds: &mut Vec<Cmd>) {
    let bg = rect.shrink2(vec2(6.0, 1.0));
    if selected {
        ui.painter().rect_filled(bg, 4.0, th.sel());
    }

    if resp.hovered() && !selected {
        ui.painter().rect_filled(bg, 4.0, th.hover);
    }

    let x = rect.left() + 12.0 + depth as f32 * 14.0;
    let color = match selected {
        true => th.accent,
        false => th.faint,
    };
    icon(ui.painter(), Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(14.0, 14.0)), crate::widgets::Icon::for_kind(obj.obj.kind), color);
    let counted = matches!(obj.obj.kind, ObjKind::Table | ObjKind::MatView | ObjKind::Collection | ObjKind::Keyspace | ObjKind::Measurement);
    let count = obj.rows.filter(|_| counted).map(fmt_count).unwrap_or_default();
    let cw = match count.is_empty() {
        true => 0.0,
        false => count.len() as f32 * 6.4 + 14.0,
    };
    let g = clipped(ui.painter(), &obj.obj.name, UI, 450.0, th.text, Face::Ui, rect.right() - x - 30.0 - cw);
    ui.painter().galley(pos2(x + 20.0, rect.center().y - g.size().y / 2.0), g, th.text);
    if !count.is_empty() {
        paint(ui.painter(), pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, &count, SMALL - 0.5, 450.0, th.faint, Face::Mono);
    }

    if resp.clicked() {
        cmds.push(Cmd::Open(obj.obj.clone(), 0));
    }

    let target = obj.obj.clone();
    resp.context_menu(|ui| {
        ui.set_min_width(190.0);
        let browsable = target.kind.browsable();
        if browsable && ui.button("Open data").clicked() {
            cmds.push(Cmd::Open(target.clone(), 0));
            ui.close();
        }

        if browsable && ui.button("Structure").clicked() {
            cmds.push(Cmd::Open(target.clone(), 1));
            ui.close();
        }

        if ui.button("Definition").clicked() {
            cmds.push(Cmd::Open(target.clone(), 2));
            ui.close();
        }

        ui.separator();
        if browsable && ui.button("Query in new tab").clicked() {
            cmds.push(Cmd::QueryObject(target.clone()));
            ui.close();
        }

        if ui.button("Copy name").clicked() {
            cmds.push(Cmd::Copy(target.name.clone()));
            ui.close();
        }
    });
}
