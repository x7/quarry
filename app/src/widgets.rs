use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use quarry_core::ObjKind;

use crate::theme::{Face, Theme, UI, paint};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Table,
    View,
    Function,
    Sequence,
    Collection,
    Index,
    Key,
    Measurement,
    Database,
    ChevronRight,
    ChevronDown,
    Plus,
    Close,
    Search,
    Refresh,
    Play,
    Stop,
    Filter,
    Sun,
    Moon,
    Trash,
    Check,
    Copy,
    Download,
    Left,
    Right,
    Inspector,
    Plug,
    Query,
    History,
    Undo,
}

impl Icon {
    pub fn for_kind(kind: ObjKind) -> Icon {
        match kind {
            ObjKind::Table => Icon::Table,
            ObjKind::View | ObjKind::MatView => Icon::View,
            ObjKind::Function | ObjKind::Procedure => Icon::Function,
            ObjKind::Sequence | ObjKind::Type => Icon::Sequence,
            ObjKind::Collection => Icon::Collection,
            ObjKind::Index => Icon::Index,
            ObjKind::Keyspace => Icon::Key,
            ObjKind::Measurement => Icon::Measurement,
        }
    }
}

pub fn icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) / 16.0;
    let p = |x: f32, y: f32| pos2(c.x + (x - 8.0) * s, c.y + (y - 8.0) * s);
    let stroke = Stroke::new(1.3 * s.max(0.85), color);
    let line = |a: Pos2, b: Pos2| {
        painter.line_segment([a, b], stroke);
    };
    let poly = |pts: Vec<Pos2>| {
        painter.add(Shape::line(pts, stroke));
    };
    let r = |x0: f32, y0: f32, x1: f32, y1: f32, rad: u8| {
        painter.rect_stroke(Rect::from_min_max(p(x0, y0), p(x1, y1)), CornerRadius::same(rad), stroke, StrokeKind::Middle);
    };

    match icon {
        Icon::Table => {
            r(2.5, 3.0, 13.5, 13.0, 2);
            line(p(2.5, 6.5), p(13.5, 6.5));
            line(p(6.5, 6.5), p(6.5, 13.0));
        }
        Icon::View => {
            r(2.5, 3.0, 13.5, 13.0, 2);
            line(p(5.0, 7.0), p(11.0, 7.0));
            line(p(5.0, 9.5), p(9.0, 9.5));
        }
        Icon::Function => {
            poly(vec![p(10.5, 3.0), p(8.8, 3.0), p(7.6, 4.4), p(6.6, 12.0), p(5.4, 13.2), p(4.0, 13.2)]);
            line(p(5.2, 7.2), p(10.0, 7.2));
        }
        Icon::Sequence => {
            line(p(6.0, 3.0), p(5.0, 13.0));
            line(p(11.0, 3.0), p(10.0, 13.0));
            line(p(3.0, 6.3), p(13.0, 6.3));
            line(p(2.7, 9.8), p(12.7, 9.8));
        }
        Icon::Collection => {
            poly(vec![p(6.0, 2.8), p(4.6, 3.6), p(4.6, 7.0), p(3.2, 8.0), p(4.6, 9.0), p(4.6, 12.4), p(6.0, 13.2)]);
            poly(vec![p(10.0, 2.8), p(11.4, 3.6), p(11.4, 7.0), p(12.8, 8.0), p(11.4, 9.0), p(11.4, 12.4), p(10.0, 13.2)]);
        }
        Icon::Index => {
            line(p(3.0, 4.5), p(13.0, 4.5));
            line(p(3.0, 8.0), p(11.0, 8.0));
            line(p(3.0, 11.5), p(9.0, 11.5));
        }
        Icon::Key => {
            painter.circle_stroke(p(5.5, 8.0), 2.8 * s, stroke);
            line(p(8.3, 8.0), p(13.5, 8.0));
            line(p(11.5, 8.0), p(11.5, 10.5));
            line(p(13.5, 8.0), p(13.5, 10.0));
        }
        Icon::Measurement => {
            poly(vec![p(2.5, 11.5), p(5.5, 7.0), p(8.5, 9.5), p(13.5, 4.0)]);
        }
        Icon::Database => {
            painter.add(Shape::ellipse_stroke(p(8.0, 4.5), vec2(5.0 * s, 1.8 * s), stroke));
            line(p(3.0, 4.5), p(3.0, 11.5));
            line(p(13.0, 4.5), p(13.0, 11.5));
            poly((0..=12).map(|i| {
                let t = std::f32::consts::PI * i as f32 / 12.0;
                p(8.0 - 5.0 * t.cos(), 11.5 + 1.8 * t.sin())
            }).collect());
        }
        Icon::ChevronRight => poly(vec![p(6.5, 4.0), p(10.5, 8.0), p(6.5, 12.0)]),
        Icon::ChevronDown => poly(vec![p(4.0, 6.5), p(8.0, 10.5), p(12.0, 6.5)]),
        Icon::Plus => {
            line(p(8.0, 3.5), p(8.0, 12.5));
            line(p(3.5, 8.0), p(12.5, 8.0));
        }
        Icon::Close => {
            line(p(4.5, 4.5), p(11.5, 11.5));
            line(p(11.5, 4.5), p(4.5, 11.5));
        }
        Icon::Search => {
            painter.circle_stroke(p(7.0, 7.0), 4.0 * s, stroke);
            line(p(10.0, 10.0), p(13.0, 13.0));
        }
        Icon::Refresh => {
            poly((0..=14).map(|i| {
                let t = 0.35 + 1.55 * std::f32::consts::PI * i as f32 / 14.0;
                p(8.0 + 4.8 * t.cos(), 8.0 - 4.8 * t.sin())
            }).collect());
            poly(vec![p(10.6, 2.2), p(12.0, 4.6), p(9.4, 5.6)]);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![p(5.0, 3.5), p(12.5, 8.0), p(5.0, 12.5)], color, Stroke::NONE));
        }
        Icon::Stop => {
            painter.rect_filled(Rect::from_min_max(p(4.5, 4.5), p(11.5, 11.5)), CornerRadius::same(1), color);
        }
        Icon::Filter => poly(vec![p(2.5, 3.5), p(13.5, 3.5), p(9.3, 8.5), p(9.3, 12.8), p(6.7, 11.6), p(6.7, 8.5), p(2.5, 3.5)]),
        Icon::Sun => {
            painter.circle_stroke(c, 2.8 * s, stroke);
            for i in 0..8 {
                let a = std::f32::consts::TAU * i as f32 / 8.0;
                line(p(8.0 + 4.6 * a.cos(), 8.0 + 4.6 * a.sin()), p(8.0 + 6.2 * a.cos(), 8.0 + 6.2 * a.sin()));
            }
        }
        Icon::Moon => {
            poly((0..=16).map(|i| {
                let t = -2.2 + 4.4 * i as f32 / 16.0;
                p(8.0 + 5.2 * (t + 1.57).cos() * -1.0, 8.0 + 5.2 * (t + 1.57).sin())
            }).collect());
            poly((0..=12).map(|i| {
                let t = -1.25 + 2.5 * i as f32 / 12.0;
                p(5.8 + 4.2 * t.cos(), 8.0 + 4.2 * t.sin())
            }).collect());
        }
        Icon::Trash => {
            line(p(3.0, 4.5), p(13.0, 4.5));
            poly(vec![p(4.5, 4.5), p(5.3, 13.2), p(10.7, 13.2), p(11.5, 4.5)]);
            poly(vec![p(6.3, 4.5), p(6.3, 2.8), p(9.7, 2.8), p(9.7, 4.5)]);
        }
        Icon::Check => poly(vec![p(3.0, 8.5), p(6.5, 12.0), p(13.0, 4.5)]),
        Icon::Copy => {
            r(5.5, 5.5, 13.0, 13.0, 2);
            poly(vec![p(10.5, 5.5), p(10.5, 3.0), p(3.0, 3.0), p(3.0, 10.5), p(5.5, 10.5)]);
        }
        Icon::Download => {
            line(p(8.0, 2.5), p(8.0, 10.0));
            poly(vec![p(4.8, 7.0), p(8.0, 10.2), p(11.2, 7.0)]);
            poly(vec![p(3.0, 10.5), p(3.0, 13.0), p(13.0, 13.0), p(13.0, 10.5)]);
        }
        Icon::Left => poly(vec![p(10.0, 3.5), p(5.5, 8.0), p(10.0, 12.5)]),
        Icon::Right => poly(vec![p(6.0, 3.5), p(10.5, 8.0), p(6.0, 12.5)]),
        Icon::Inspector => {
            r(2.5, 3.0, 13.5, 13.0, 2);
            line(p(9.5, 3.0), p(9.5, 13.0));
        }
        Icon::Plug => {
            line(p(6.0, 2.5), p(6.0, 5.5));
            line(p(10.0, 2.5), p(10.0, 5.5));
            poly(vec![p(3.8, 5.5), p(12.2, 5.5), p(12.2, 8.0), p(10.0, 10.8), p(6.0, 10.8), p(3.8, 8.0), p(3.8, 5.5)]);
            line(p(8.0, 10.8), p(8.0, 13.5));
        }
        Icon::Query => {
            poly(vec![p(5.5, 4.5), p(2.5, 8.0), p(5.5, 11.5)]);
            poly(vec![p(10.5, 4.5), p(13.5, 8.0), p(10.5, 11.5)]);
            line(p(9.0, 3.5), p(7.0, 12.5));
        }
        Icon::History => {
            poly((0..=16).map(|i| {
                let t = -0.6 + 1.75 * std::f32::consts::PI * i as f32 / 16.0;
                p(8.0 + 5.0 * t.cos(), 8.0 + 5.0 * t.sin())
            }).collect());
            poly(vec![p(8.0, 5.0), p(8.0, 8.2), p(10.2, 9.6)]);
        }
        Icon::Undo => {
            poly(vec![p(5.5, 3.5), p(2.8, 6.2), p(5.5, 8.9)]);
            poly(vec![p(2.8, 6.2), p(10.0, 6.2), p(13.0, 9.0), p(10.0, 12.2), p(6.0, 12.2)]);
        }
    }
}

pub fn icon_button(ui: &mut Ui, th: &Theme, ic: Icon, tip: &str) -> Response {
    icon_button_sized(ui, th, ic, tip, 26.0, false)
}

pub fn icon_button_sized(ui: &mut Ui, th: &Theme, ic: Icon, tip: &str, size: f32, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hovered = resp.hovered() && ui.is_enabled();
    if hovered || active {
        ui.painter().rect_filled(rect, CornerRadius::same(5), th.hover);
    }

    let col = match (ui.is_enabled(), hovered || active) {
        (false, _) => th.faint,
        (true, true) => th.text,
        (true, false) => th.dim,
    };
    icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(15.0)), ic, col);
    if tip.is_empty() {
        return resp;
    }

    resp.on_hover_text(tip)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Normal,
    Ghost,
    Danger,
}

pub fn button(ui: &mut Ui, th: &Theme, label: &str, kind: Btn) -> Response {
    button_icon(ui, th, None, label, kind)
}

pub fn button_icon(ui: &mut Ui, th: &Theme, ic: Option<Icon>, label: &str, kind: Btn) -> Response {
    let g = crate::theme::galley(ui.painter(), label, UI, 520.0, th.text, Face::Ui);
    let icon_w = match ic {
        Some(_) => 20.0,
        None => 0.0,
    };
    let size = vec2(g.size().x + 22.0 + icon_w, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    let hover = resp.hovered() && enabled;
    let (fill, stroke, fg) = match kind {
        Btn::Primary => (lift(th.accent, hover, th), Stroke::NONE, th.on_accent),
        Btn::Danger => (lift(th.danger, hover, th), Stroke::NONE, Color32::WHITE),
        Btn::Normal => (pick(hover, th.hover, th.raised), Stroke::new(1.0, th.line), th.text),
        Btn::Ghost => (pick(hover, th.hover, Color32::TRANSPARENT), Stroke::NONE, th.text),
    };
    let fill = match enabled {
        true => fill,
        false => fill.gamma_multiply(0.5),
    };
    let fg = match enabled {
        true => fg,
        false => th.faint,
    };
    ui.painter().rect(rect, CornerRadius::same(4), fill, stroke, StrokeKind::Inside);
    let mut x = rect.left() + 11.0;
    if let Some(i) = ic {
        icon(ui.painter(), Rect::from_center_size(pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)), i, fg);
        x += icon_w;
    }

    paint(ui.painter(), pos2(x, rect.center().y), Align2::LEFT_CENTER, label, UI, 520.0, fg, Face::Ui);

    resp
}

fn pick(cond: bool, a: Color32, b: Color32) -> Color32 {
    match cond {
        true => a,
        false => b,
    }
}

fn lift(c: Color32, hover: bool, th: &Theme) -> Color32 {
    let target = match th.dark {
        true => Color32::WHITE,
        false => Color32::BLACK,
    };

    pick(hover, c.lerp_to_gamma(target, 0.1), c)
}

pub fn segmented(ui: &mut Ui, th: &Theme, current: &mut usize, labels: &[&str]) -> bool {
    let painter = ui.painter().clone();
    let gs: Vec<_> = labels.iter().map(|l| crate::theme::galley(&painter, l, UI - 0.5, 520.0, th.text, Face::Ui)).collect();
    let widths: Vec<f32> = gs.iter().map(|g| g.size().x + 20.0).collect();
    let total = vec2(widths.iter().sum::<f32>() + 4.0, 26.0);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    painter.rect(rect, CornerRadius::same(4), th.surface, Stroke::new(1.0, th.line_soft), StrokeKind::Inside);

    let mut changed = false;
    let mut x = rect.left() + 2.0;
    for (i, w) in widths.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(*w, rect.height() - 4.0));
        let resp = ui.interact(r, ui.scope_id().with(("seg", labels[i])), Sense::click());
        let on = *current == i;
        if on {
            painter.rect(r, CornerRadius::same(3), th.raised, Stroke::new(1.0, th.line), StrokeKind::Inside);
        }

        let col = match (on, resp.hovered()) {
            (true, _) => th.text,
            (false, true) => th.text,
            (false, false) => th.dim,
        };
        paint(&painter, r.center(), Align2::CENTER_CENTER, labels[i], UI - 0.5, 520.0, col, Face::Ui);
        if resp.clicked() && !on {
            *current = i;
            changed = true;
        }

        x += w;
    }

    changed
}

pub fn input(ui: &mut Ui, th: &Theme, value: &mut String, hint: &str, width: f32) -> Response {
    let edit = egui::TextEdit::singleline(value)
        .hint_text(crate::theme::rich(hint, UI, 400.0, th.faint))
        .desired_width(width)
        .margin(vec2(8.0, 5.0))
        .font(egui::FontId::proportional(UI));

    ui.add(edit)
}

pub fn mono_input(ui: &mut Ui, th: &Theme, value: &mut String, hint: &str, width: f32) -> Response {
    let edit = egui::TextEdit::singleline(value)
        .hint_text(egui::RichText::new(hint).color(th.faint).monospace())
        .desired_width(width)
        .margin(vec2(8.0, 5.0))
        .font(egui::FontId::monospace(crate::theme::MONO));

    ui.add(edit)
}

pub fn label(ui: &mut Ui, th: &Theme, text: &str, size: f32, weight: f32, color: Option<Color32>) -> Response {
    ui.label(crate::theme::rich(text, size, weight, color.unwrap_or(th.text)))
}

pub fn spinner(ui: &mut Ui, th: &Theme, center: Pos2, radius: f32) {
    let t = ui.input(|i| i.time) as f32;
    let pts: Vec<Pos2> = (0..=18)
        .map(|i| {
            let a = t * 5.0 + i as f32 / 18.0 * 4.4;
            pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    ui.painter().add(Shape::line(pts, Stroke::new(1.6, th.accent)));
    ui.ctx().request_repaint();
}

pub fn fmt_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1000.0).replace(".0k", "k"),
        1_000_000..=999_999_999 => format!("{:.1}M", n as f64 / 1e6).replace(".0M", "M"),
        _ => format!("{:.1}B", n as f64 / 1e9).replace(".0B", "B"),
    }
}

pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }

        out.push(ch);
    }

    out
}

pub fn fmt_ms(ms: f64) -> String {
    match ms {
        m if m < 1.0 => format!("{:.2} ms", m),
        m if m < 1000.0 => format!("{:.0} ms", m),
        m => format!("{:.2} s", m / 1000.0),
    }
}
