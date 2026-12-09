use std::sync::Arc;

use egui::epaint::text::{FontData, FontDefinitions, FontFamily, FontTweak, HintingTarget, LayoutJob, SmoothHinting, TextFormat};
use egui::{Align2, Color32, Context, CornerRadius, FontId, Galley, Painter, Pos2, Stroke, Vec2};
use quarry_core::{Kind, Tag};

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub line_soft: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub warn: Color32,
    pub ok: Color32,
    pub num: Color32,
    pub json: Color32,
    pub keyword: Color32,
    pub string: Color32,
    pub comment: Color32,
    pub func: Color32,
    pub zebra: Color32,
}

fn hex(s: &str) -> Color32 {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);

    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn dark_theme() -> Theme {
    Theme {
    dark: true,
    bg: hex("#18191b"),
    panel: hex("#1c1d20"),
    surface: hex("#141517"),
    raised: hex("#242528"),
    hover: hex("#2a2b2f"),
    line: hex("#2e3034"),
    line_soft: hex("#222326"),
    text: hex("#e9e7e2"),
    dim: hex("#a4a29c"),
    faint: hex("#6c6b66"),
    accent: hex("#3b78e7"),
    on_accent: hex("#ffffff"),
    danger: hex("#e5675f"),
    warn: hex("#e3a94f"),
    ok: hex("#6cbf7d"),
    num: hex("#8ec8e6"),
    json: hex("#b9a6e8"),
    keyword: hex("#e5a06c"),
    string: hex("#a8cc8c"),
    comment: hex("#6c6b66"),
    func: hex("#dcc580"),
    zebra: Color32::from_rgba_premultiplied(5, 5, 5, 5),
    }
}

fn light_theme() -> Theme {
    Theme {
    dark: false,
    bg: hex("#f4f3ef"),
    panel: hex("#eceae5"),
    surface: hex("#fdfdfc"),
    raised: hex("#ffffff"),
    hover: hex("#e6e4de"),
    line: hex("#d9d6cf"),
    line_soft: hex("#e7e5e0"),
    text: hex("#1d1c1a"),
    dim: hex("#5e5c57"),
    faint: hex("#9b9891"),
    accent: hex("#2b63d1"),
    on_accent: hex("#ffffff"),
    danger: hex("#c8433b"),
    warn: hex("#a86d10"),
    ok: hex("#2f8a46"),
    num: hex("#1d6a9c"),
    json: hex("#6a4cb0"),
    keyword: hex("#b04f22"),
    string: hex("#3b7a32"),
    comment: hex("#9b9891"),
    func: hex("#86680a"),
    zebra: Color32::from_rgba_premultiplied(0, 0, 0, 5),
    }
}

pub const UI: f32 = 13.0;
pub const SMALL: f32 = 11.5;
pub const MONO: f32 = 12.5;

impl Theme {
    pub fn get(dark: bool) -> Theme {
        match dark {
            true => dark_theme(),
            false => light_theme(),
        }
    }

    pub fn alpha(c: Color32, a: f32) -> Color32 {
        c.gamma_multiply(a)
    }

    pub fn sel(&self) -> Color32 {
        Self::alpha(self.accent, 0.16)
    }

    pub fn kind_color(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Binary => self.faint,
            _ => self.text,
        }
    }

    pub fn tag_color(&self, tag: Tag) -> Color32 {
        match tag {
            Tag::None => self.faint,
            Tag::Local => hex("#8d939b"),
            Tag::Dev => hex("#5f9fd6"),
            Tag::Staging => hex("#e3a94f"),
            Tag::Production => hex("#e5675f"),
        }
    }

    pub fn apply(&self, ctx: &Context) {
        let mut style = (*ctx.global_style()).clone();
        let v = &mut style.visuals;
        *v = match self.dark {
            true => egui::Visuals::dark(),
            false => egui::Visuals::light(),
        };
        v.panel_fill = self.bg;
        v.window_fill = self.raised;
        v.extreme_bg_color = self.surface;
        v.faint_bg_color = self.panel;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(5);
        v.window_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if_dark(self.dark, 90, 30)) };
        v.popup_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if_dark(self.dark, 80, 24)) };
        v.selection.bg_fill = Self::alpha(self.accent, 0.35);
        v.selection.stroke = Stroke::new(1.0, self.accent);
        v.hyperlink_color = self.accent;
        v.text_cursor.stroke = Stroke::new(1.5, self.accent);
        v.override_text_color = Some(self.text);
        v.text_options.subpixel_binning = false;

        let r = CornerRadius::same(4);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.panel;
        w.noninteractive.weak_bg_fill = self.panel;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.dim);
        w.noninteractive.corner_radius = r;
        w.inactive.bg_fill = self.raised;
        w.inactive.weak_bg_fill = self.raised;
        w.inactive.bg_stroke = Stroke::new(1.0, self.line);
        w.inactive.fg_stroke = Stroke::new(1.0, self.text);
        w.inactive.corner_radius = r;
        w.hovered.bg_fill = self.hover;
        w.hovered.weak_bg_fill = self.hover;
        w.hovered.bg_stroke = Stroke::new(1.0, self.line.lerp_to_gamma(self.text, 0.15));
        w.hovered.fg_stroke = Stroke::new(1.0, self.text);
        w.hovered.corner_radius = r;
        w.hovered.expansion = 0.0;
        w.active.bg_fill = self.hover;
        w.active.weak_bg_fill = self.hover;
        w.active.bg_stroke = Stroke::new(1.0, self.accent);
        w.active.fg_stroke = Stroke::new(1.0, self.text);
        w.active.corner_radius = r;
        w.active.expansion = 0.0;
        w.open = w.active;

        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(8.0, 6.0);
        s.button_padding = Vec2::new(10.0, 4.0);
        s.interact_size = Vec2::new(24.0, 26.0);
        s.menu_margin = egui::Margin::same(5);
        s.window_margin = egui::Margin::same(14);
        s.scroll = egui::style::ScrollStyle::thin();
        s.scroll.bar_width = 8.0;
        s.combo_height = 300.0;
        s.text_edit_width = 220.0;

        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(UI));
        style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(UI));
        style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(SMALL));
        style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(MONO));
        style.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(17.0));
        style.interaction.selectable_labels = false;
        style.url_in_tooltip = false;

        ctx.set_global_style(style);
    }
}

fn if_dark(dark: bool, a: u8, b: u8) -> u8 {
    match dark {
        true => a,
        false => b,
    }
}

fn crisp() -> FontTweak {
    let smooth = SmoothHinting { light: true, symmetric_rendering: false, preserve_linear_metrics: true };

    FontTweak { hinting: Some(true), hinting_target: HintingTarget::Smooth(smooth), subpixel_binning: Some(false), ..Default::default() }
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let add = |fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_string(), Arc::new(FontData::from_static(bytes).tweak(crisp())));
    };
    add(&mut fonts, "inst", include_bytes!("../assets/fonts/InstrumentSans.ttf"));
    add(&mut fonts, "jbm", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"));
    add(&mut fonts, "jbm-bold", include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"));
    add(&mut fonts, "jbm-italic", include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"));

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "inst".into());
    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.insert(0, "jbm".into());
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.insert(FontFamily::Name("mono-bold".into()), [vec!["jbm-bold".to_string()], fallback.clone()].concat());
    fonts.families.insert(FontFamily::Name("mono-italic".into()), [vec!["jbm-italic".to_string()], fallback].concat());

    ctx.set_fonts(fonts);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Ui,
    Mono,
    MonoBold,
    MonoItalic,
}

pub fn fmt(size: f32, weight: f32, color: Color32, face: Face) -> TextFormat {
    let family = match face {
        Face::Ui => FontFamily::Proportional,
        Face::Mono => FontFamily::Monospace,
        Face::MonoBold => FontFamily::Name("mono-bold".into()),
        Face::MonoItalic => FontFamily::Name("mono-italic".into()),
    };
    let mut f = TextFormat::simple(FontId::new(size, family), color);
    if face == Face::Ui && weight != 400.0 {
        f.coords = egui::epaint::text::VariationCoords::new([(*b"wght", weight)]);
    }

    f
}

pub fn job(text: &str, size: f32, weight: f32, color: Color32, face: Face) -> LayoutJob {
    let mut j = LayoutJob::default();
    j.append(text, 0.0, fmt(size, weight, color, face));
    j.wrap.max_rows = 1;
    j.wrap.break_anywhere = true;

    j
}

pub fn galley(painter: &Painter, text: &str, size: f32, weight: f32, color: Color32, face: Face) -> Arc<Galley> {
    painter.layout_job(job(text, size, weight, color, face))
}

pub fn clipped(painter: &Painter, text: &str, size: f32, weight: f32, color: Color32, face: Face, width: f32) -> Arc<Galley> {
    let mut j = job(text, size, weight, color, face);
    j.wrap.max_width = width.max(1.0);
    j.wrap.overflow_character = Some('…');

    painter.layout_job(j)
}

pub fn paint(painter: &Painter, pos: Pos2, align: Align2, text: &str, size: f32, weight: f32, color: Color32, face: Face) -> egui::Rect {
    let g = galley(painter, text, size, weight, color, face);
    let rect = align.anchor_size(pos, g.size());
    painter.galley(rect.min, g, color);

    rect
}

pub fn rich(text: &str, size: f32, weight: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text).size(size).color(color).variation(*b"wght", weight)
}

pub fn card(p: &egui::Painter, rect: egui::Rect, radius: f32, fill: egui::Color32) {
    let shadow = egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: egui::Color32::from_black_alpha(60) };
    p.add(shadow.as_shape(rect, radius));
    p.rect_filled(rect, radius, fill);
}
