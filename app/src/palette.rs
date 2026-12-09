use egui::{Align2, Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use crate::app::Cmd;
use crate::theme::{Face, SMALL, Theme, UI, paint, rich};
use crate::widgets::{Icon, icon};

pub struct Item {
    pub label: String,
    pub detail: String,
    pub icon: Icon,
    pub cmd: Cmd,
}

#[derive(Default)]
pub struct Palette {
    pub query: String,
    pub sel: usize,
    pub fresh: bool,
}

fn score(hay: &str, needle: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }

    let h: Vec<char> = hay.to_lowercase().chars().collect();
    let mut s = 0;
    let mut pos = 0;
    let mut first: Option<usize> = None;
    let mut last: Option<usize> = None;
    for c in needle.to_lowercase().chars() {
        let found = h[pos..].iter().position(|x| *x == c)?;
        let at = pos + found;
        s += match last {
            Some(l) if l + 1 == at => 6,
            _ => 1,
        };
        if at == 0 || !h[at - 1].is_alphanumeric() {
            s += 4;
        }

        first = first.or(Some(at));
        last = Some(at);
        pos = at + 1;
    }

    let n = needle.chars().count();
    let span = last.unwrap_or(0) + 1 - first.unwrap_or(0);
    if n > 1 && span > n * 3 {
        return None;
    }

    Some(s * 10 - h.len() as i32 - span as i32)
}

pub fn show(ctx: &egui::Context, th: &Theme, p: &mut Palette, items: Vec<Item>) -> (bool, Option<Cmd>) {
    let mut ranked: Vec<(i32, Item)> = items.into_iter().filter_map(|it| score(&it.label, &p.query).map(|s| (s, it))).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    ranked.truncate(60);
    let n = ranked.len();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) && n > 0 {
        p.sel = (p.sel + 1) % n;
    }

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) && n > 0 {
        p.sel = (p.sel + n - 1) % n;
    }

    let close = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let enter = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    p.sel = p.sel.min(n.saturating_sub(1));
    let mut picked: Option<usize> = None;
    if enter && n > 0 {
        picked = Some(p.sel);
    }

    let screen = ctx.content_rect();
    let width = 600.0_f32.min(screen.width() - 40.0);
    let mut outside = false;
    egui::Area::new(Id::unique("palette")).order(egui::Order::Foreground).fixed_pos(pos2(screen.center().x - width / 2.0, screen.top() + 90.0)).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(6)).corner_radius(10.0).show(ui, |ui| {
            ui.set_width(width);
            let r = ui.add(egui::TextEdit::singleline(&mut p.query).id(Id::unique("palette-input")).hint_text(rich("Jump to a table, run a command…", UI + 1.0, 400.0, th.faint)).font(egui::FontId::proportional(UI + 1.5)).frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 34, right: 10, top: 9, bottom: 9 })).desired_width(f32::INFINITY));
            icon(ui.painter(), Rect::from_center_size(pos2(r.rect.left() + 17.0, r.rect.center().y), vec2(15.0, 15.0)), Icon::Search, th.faint);
            if p.fresh {
                r.request_focus();
                p.fresh = false;
            }

            if r.changed() {
                p.sel = 0;
            }

            let sep = ui.available_rect_before_wrap();
            ui.painter().line_segment([pos2(sep.left() - 6.0, sep.top()), pos2(sep.right() + 6.0, sep.top())], egui::Stroke::new(1.0, th.line));
            ui.add_space(6.0);
            picked = picked.or(list(ui, th, p, &ranked));
        });

        outside = ui.input(|i| i.pointer.any_click()) && !ui.ui_contains_pointer();
    });

    let cmd = picked.and_then(|i| ranked.into_iter().nth(i)).map(|(_, it)| it.cmd);
    let done = close || cmd.is_some() || outside;

    (done, cmd)
}

fn list(ui: &mut Ui, th: &Theme, p: &mut Palette, ranked: &[(i32, Item)]) -> Option<usize> {
    let mut picked = None;
    if ranked.is_empty() {
        ui.add_space(6.0);
        paint(ui.painter(), ui.available_rect_before_wrap().left_top() + vec2(14.0, 10.0), Align2::LEFT_CENTER, "Nothing matches", UI, 450.0, th.faint, Face::Ui);
        ui.add_space(26.0);

        return None;
    }

    egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
        for (i, (_, it)) in ranked.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            if resp.hovered() && ui.input(|i| i.pointer.delta().length() > 0.0) {
                p.sel = i;
            }

            if i == p.sel {
                ui.painter().rect_filled(rect, 6.0, th.sel());
                ui.scroll_to_rect(rect, None);
            }

            icon(ui.painter(), Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(15.0, 15.0)), it.icon, th.dim);
            let r = paint(ui.painter(), pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, &it.label, UI + 0.5, 520.0, th.text, Face::Ui);
            if !it.detail.is_empty() {
                paint(ui.painter(), pos2(r.right() + 10.0, rect.center().y), Align2::LEFT_CENTER, &it.detail, SMALL, 450.0, th.faint, Face::Ui);
            }

            if resp.clicked() {
                picked = Some(i);
            }
        }
    });

    picked
}
