//! Picco's look in one place: the colours of the dark and the light theme,
//! the accent colour, corner radii, row heights and spacing. Everything else
//! asks [`palette`] for its colours instead of naming its own.

use eframe::egui::{self, Color32, CornerRadius, Stroke};
use std::sync::atomic::{AtomicU8, Ordering};

/// Corners of buttons, fields and rows.
pub const RADIUS: u8 = 8;
/// Rows of the left panel.
pub const ROW_HEIGHT: f32 = 34.0;

/// Corners of floating bars, menus and dialogs.
pub const FLOAT_RADIUS: u8 = 12;

/// The accent colours to pick from in Options.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Accent {
    #[default]
    Sky,
    Amber,
    Violet,
    Mint,
}

impl Accent {
    pub const ALL: [Accent; 4] = [Accent::Sky, Accent::Amber, Accent::Violet, Accent::Mint];

    pub fn key(self) -> &'static str {
        match self {
            Accent::Sky => "sky",
            Accent::Amber => "amber",
            Accent::Violet => "violet",
            Accent::Mint => "mint",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == key)
    }

    /// The name shown in Options, to be translated.
    pub fn label(self) -> &'static str {
        match self {
            Accent::Sky => tr_mark!("Sky"),
            Accent::Amber => tr_mark!("Amber"),
            Accent::Violet => tr_mark!("Violet"),
            Accent::Mint => tr_mark!("Mint"),
        }
    }

    /// The colour itself: bright on the dark theme, a deeper shade on the
    /// light one, so text and lines in it stay readable.
    pub fn color(self, dark: bool) -> Color32 {
        match (self, dark) {
            (Accent::Sky, true) => Color32::from_rgb(0x38, 0xbd, 0xf8),
            (Accent::Sky, false) => Color32::from_rgb(0x02, 0x84, 0xc7),
            (Accent::Amber, true) => Color32::from_rgb(0xf5, 0x9e, 0x0b),
            (Accent::Amber, false) => Color32::from_rgb(0xb4, 0x53, 0x09),
            (Accent::Violet, true) => Color32::from_rgb(0xa7, 0x8b, 0xfa),
            (Accent::Violet, false) => Color32::from_rgb(0x6d, 0x28, 0xd9),
            (Accent::Mint, true) => Color32::from_rgb(0x34, 0xd3, 0x99),
            (Accent::Mint, false) => Color32::from_rgb(0x04, 0x78, 0x57),
        }
    }
}

/// Round swatches of the accents, the chosen one ringed; true when the
/// choice changed.
pub fn accent_picker(ui: &mut egui::Ui, chosen: &mut Accent) -> bool {
    let dark = ui.visuals().dark_mode;
    let mut changed = false;
    for accent in Accent::ALL {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
        let name = crate::i18n::tr(accent.label());
        let selected = *chosen == accent;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, name));
        let painter = ui.painter();
        painter.circle_filled(rect.center(), if response.hovered() { 9.0 } else { 8.0 }, accent.color(dark));
        if selected {
            painter.circle_stroke(rect.center(), 11.0, egui::Stroke::new(2.0, ui.visuals().text_color()));
        }
        if response.on_hover_text(name).clicked() && !selected {
            *chosen = accent;
            changed = true;
        }
    }
    changed
}

static ACCENT: AtomicU8 = AtomicU8::new(0);

/// The accent in use; set by [`apply`].
pub fn accent() -> Accent {
    Accent::ALL[ACCENT.load(Ordering::Relaxed) as usize % Accent::ALL.len()]
}

/// Colours of one theme.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // filled in as the screens move to the new design
pub struct Palette {
    pub dark: bool,
    /// Behind the photos in the library.
    pub base: Color32,
    /// The bars and the side panels.
    pub panel: Color32,
    /// Behind the photo in the viewer and the editor.
    pub stage: Color32,
    /// Floating bars, menus, dialogs.
    pub float: Color32,
    /// Hairlines between areas.
    pub line: Color32,
    /// Lines around floating bars and fields.
    pub float_line: Color32,
    /// Search box, switches.
    pub field: Color32,
    /// A row or button under the pointer.
    pub hover: Color32,
    /// The picked part of a switch.
    pub picked: Color32,
    pub text: Color32,
    /// Secondary text: descriptions, counts.
    pub text_soft: Color32,
    /// The quietest text: hints, section titles.
    pub text_faint: Color32,
    pub accent: Color32,
    /// Text and icons on the accent colour.
    pub on_accent: Color32,
    /// The row of the open folder or album: a hint of the accent.
    pub current_row: Color32,
    pub star: Color32,
    pub danger: Color32,
}

impl Palette {
    pub fn new(dark: bool, accent: Accent) -> Self {
        let accent_color = accent.color(dark);
        if dark {
            let panel = Color32::from_rgb(0x16, 0x18, 0x1d);
            Palette {
                dark,
                base: Color32::from_rgb(0x11, 0x13, 0x18),
                panel,
                stage: Color32::from_rgb(0x0b, 0x0c, 0x0f),
                float: Color32::from_rgb(0x1f, 0x22, 0x29),
                line: Color32::from_rgb(0x23, 0x26, 0x2e),
                float_line: Color32::from_rgb(0x34, 0x39, 0x44),
                field: Color32::from_rgb(0x1e, 0x21, 0x28),
                hover: Color32::from_rgb(0x26, 0x2a, 0x33),
                picked: Color32::from_rgb(0x32, 0x37, 0x43),
                text: Color32::from_rgb(0xe8, 0xea, 0xee),
                text_soft: Color32::from_rgb(0xa0, 0xa7, 0xb4),
                text_faint: Color32::from_rgb(0x8a, 0x92, 0xa0),
                accent: accent_color,
                on_accent: Color32::from_rgb(0x06, 0x20, 0x2e),
                current_row: panel.lerp_to_gamma(accent_color, 0.16),
                star: Color32::from_rgb(0xfb, 0xbf, 0x24),
                danger: Color32::from_rgb(0xf8, 0x71, 0x71),
            }
        } else {
            let panel = Color32::from_rgb(0xff, 0xff, 0xff);
            Palette {
                dark,
                base: Color32::from_rgb(0xf5, 0xf6, 0xf8),
                panel,
                stage: Color32::from_rgb(0xe9, 0xeb, 0xef),
                float: Color32::from_rgb(0xff, 0xff, 0xff),
                line: Color32::from_rgb(0xe3, 0xe6, 0xeb),
                float_line: Color32::from_rgb(0xd5, 0xd9, 0xe0),
                field: Color32::from_rgb(0xef, 0xf1, 0xf4),
                hover: Color32::from_rgb(0xe9, 0xec, 0xf0),
                picked: Color32::from_rgb(0xdc, 0xe0, 0xe7),
                text: Color32::from_rgb(0x1b, 0x1e, 0x24),
                text_soft: Color32::from_rgb(0x4b, 0x52, 0x60),
                text_faint: Color32::from_rgb(0x5f, 0x66, 0x73),
                accent: accent_color,
                on_accent: Color32::WHITE,
                current_row: panel.lerp_to_gamma(accent_color, 0.12),
                star: Color32::from_rgb(0xf5, 0x9e, 0x0b),
                danger: Color32::from_rgb(0xdc, 0x26, 0x26),
            }
        }
    }
}

/// The palette of the theme `ui` is drawn in.
pub fn palette(ui: &egui::Ui) -> Palette {
    Palette::new(ui.visuals().dark_mode, accent())
}

/// The palette of the whole window, where there is no `Ui` yet.
pub fn palette_of(ctx: &egui::Context) -> Palette {
    Palette::new(ctx.global_style().visuals.dark_mode, accent())
}

/// The weights of Inter built in besides the regular one, as font families.
pub const MEDIUM: &str = "medium";
pub const SEMIBOLD: &str = "semibold";

/// Text in a weight of Inter ([`MEDIUM`], [`SEMIBOLD`]).
pub fn weight(name: &str, size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(name.into()))
}

/// Puts Inter (assets/fonts, SIL Open Font License) first for all text, with
/// egui's own fonts behind it for the signs Inter lacks; eframe looks into
/// the system's fonts for the rest (Chinese, Arabic and so on).
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallbacks = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, family, bytes) in [
        ("Inter", None, &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..]),
        ("Inter Medium", Some(MEDIUM), &include_bytes!("../assets/fonts/Inter-Medium.ttf")[..]),
        ("Inter SemiBold", Some(SEMIBOLD), &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
        let family = family.map_or(egui::FontFamily::Proportional, |f| egui::FontFamily::Name(f.into()));
        let mut list = vec![name.to_owned()];
        list.extend(fallbacks.iter().cloned());
        fonts.families.insert(family, list);
    }
    // The Lucide icons (ISC license) are a family of their own; see icons.rs.
    let icons = "Lucide".to_owned();
    fonts.font_data.insert(
        icons.clone(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/lucide.ttf"))),
    );
    fonts.families.insert(egui::FontFamily::Name(crate::icons::FAMILY.into()), vec![icons]);
    ctx.set_fonts(fonts);
}

/// Sets the accent and gives the light and the dark style Picco's colours,
/// corners, spacing and text sizes.
pub fn apply(ctx: &egui::Context, accent: Accent) {
    let index = Accent::ALL.iter().position(|a| *a == accent).unwrap_or(0);
    ACCENT.store(index as u8, Ordering::Relaxed);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            let p = Palette::new(theme == egui::Theme::Dark, accent);
            style.visuals = visuals(&p);
            // egui's buttons are tight for a desktop app; their labels get
            // more room. Lists keep egui's own (see `app::list_rows`).
            let spacing = &mut style.spacing;
            spacing.button_padding = egui::vec2(14.0, 7.0);
            spacing.window_margin = egui::Margin::symmetric(10, 8);
            spacing.menu_margin = egui::Margin::same(6);
            spacing.slider_rail_height = 4.0;
            use egui::{FontFamily::Proportional, FontId, TextStyle};
            style.text_styles = [
                (TextStyle::Small, FontId::new(11.0, Proportional)),
                (TextStyle::Body, FontId::new(13.0, Proportional)),
                (TextStyle::Button, FontId::new(13.0, Proportional)),
                (TextStyle::Heading, weight(SEMIBOLD, 18.0)),
                (TextStyle::Monospace, FontId::monospace(12.0)),
            ]
            .into();
        });
    }
}

fn visuals(p: &Palette) -> egui::Visuals {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let radius = CornerRadius::same(RADIUS);
    v.panel_fill = p.base;
    v.window_fill = p.float;
    v.window_stroke = Stroke::new(1.0, p.float_line);
    v.window_corner_radius = CornerRadius::same(FLOAT_RADIUS);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(110) };
    v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(90) };
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.panel.lerp_to_gamma(p.hover, 0.5);
    v.code_bg_color = p.field;
    v.hyperlink_color = p.accent;
    v.weak_text_color = Some(p.text_faint);
    v.warn_fg_color = if p.dark { Color32::from_rgb(0xfb, 0xbf, 0x24) } else { Color32::from_rgb(0xb4, 0x53, 0x09) };
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.current_row.lerp_to_gamma(p.accent, 0.25);
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.slider_trailing_fill = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = radius;
    w.inactive.bg_fill = p.picked;
    w.inactive.weak_bg_fill = p.field;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = radius;
    w.hovered.bg_fill = p.picked;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = Stroke::NONE;
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = p.accent;
    w.active.weak_bg_fill = p.picked;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.5, p.text);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;
    w.open.bg_fill = p.picked;
    w.open.weak_bg_fill = p.picked;
    w.open.bg_stroke = Stroke::NONE;
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = radius;
    v
}

/// The frame of the bars and side panels.
pub fn panel_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(8, 4))
}

/// The frame of the bar at the top of the window, 56 points high.
pub fn top_bar_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(16, 8))
}

/// The frame of the bars around the photo in the viewer: the photo's backdrop.
pub fn stage_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new().fill(p.stage).inner_margin(egui::Margin::symmetric(8, 4))
}
