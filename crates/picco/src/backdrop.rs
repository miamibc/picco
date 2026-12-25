//! What is behind the photo in full screen: black, white, or the photo's own
//! average colour, picked with the swatches in the corner or the B key.

use eframe::egui::{self, Color32};
use picco_core::image::DynamicImage;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Backdrop {
    #[default]
    Black,
    White,
    /// The average colour of the photo on screen.
    Photo,
}

/// How long the swatches stay after the pointer last moved, in seconds.
const LINGER: f32 = 2.5;

impl Backdrop {
    pub const ALL: [Backdrop; 3] = [Backdrop::Black, Backdrop::White, Backdrop::Photo];

    pub fn key(self) -> &'static str {
        match self {
            Backdrop::Black => "black",
            Backdrop::White => "white",
            Backdrop::Photo => "photo",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.key() == key)
    }

    /// The name shown, to be translated.
    pub fn label(self) -> &'static str {
        match self {
            Backdrop::Black => tr_mark!("Black backdrop"),
            Backdrop::White => tr_mark!("White backdrop"),
            Backdrop::Photo => tr_mark!("The photo's average color"),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Backdrop::Black => Backdrop::White,
            Backdrop::White => Backdrop::Photo,
            Backdrop::Photo => Backdrop::Black,
        }
    }

    /// The colour itself; `average` is the photo's.
    pub fn color(self, average: Color32) -> Color32 {
        match self {
            Backdrop::Black => Color32::BLACK,
            Backdrop::White => Color32::WHITE,
            Backdrop::Photo => average,
        }
    }
}

/// The average colour of a picture.
pub fn average(img: &DynamicImage) -> Color32 {
    let small = if img.width().max(img.height()) > 64 { img.thumbnail(64, 64).to_rgb8() } else { img.to_rgb8() };
    let mut sum = [0u64; 3];
    for pixel in small.pixels() {
        for (sum, &value) in sum.iter_mut().zip(&pixel.0) {
            *sum += u64::from(value);
        }
    }
    let count = u64::from(small.width() * small.height()).max(1);
    let [r, g, b] = sum.map(|s| (s / count) as u8);
    Color32::from_rgb(r, g, b)
}

/// Text that reads well on `color`.
pub fn text_on(color: Color32) -> Color32 {
    if color.intensity() > 0.5 { Color32::from_gray(0x20) } else { Color32::from_gray(0xe0) }
}

/// The swatches in the top right corner of `stage`, there while the pointer
/// moves.
pub fn swatches(ui: &egui::Ui, stage: egui::Rect, chosen: &mut Backdrop, average: Color32) {
    let still_for = ui.input(|i| i.pointer.time_since_last_movement());
    let id = egui::Id::unique("backdrop swatches");
    if still_for > LINGER {
        return;
    }
    ui.ctx().request_repaint_after_secs(LINGER - still_for + 0.05);
    let p = crate::theme::palette(ui);
    egui::Area::new(id).pivot(egui::Align2::RIGHT_TOP).fixed_pos(stage.right_top() + egui::vec2(-20.0, 20.0)).show(
        ui.ctx(),
        |ui| {
            egui::Frame::new()
                .fill(p.float)
                .stroke(egui::Stroke::new(1.0, p.float_line))
                .corner_radius(crate::theme::FLOAT_RADIUS)
                .inner_margin(6)
                .show(ui, |ui| ui.horizontal(|ui| picker(ui, chosen, average)));
        },
    );
}

/// The backdrops as round swatches, the chosen one ringed.
fn picker(ui: &mut egui::Ui, chosen: &mut Backdrop, average: Color32) {
    let p = crate::theme::palette(ui);
    ui.spacing_mut().item_spacing.x = 4.0;
    for backdrop in Backdrop::ALL {
        let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(28.0), egui::Sense::click());
        let (selected, name) = (*chosen == backdrop, crate::i18n::tr(backdrop.label()));
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, name));
        let radius = if response.hovered() { 9.0 } else { 8.0 };
        let edge = egui::Stroke::new(1.0, p.text_faint);
        ui.painter().circle(rect.center(), radius, backdrop.color(average), edge);
        if selected {
            ui.painter().circle_stroke(rect.center(), 12.0, egui::Stroke::new(2.0, p.accent));
        }
        if response.on_hover_text(format!("{name} (B)")).clicked() {
            *chosen = backdrop;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_a_picture() {
        let mut img = picco_core::image::RgbImage::from_pixel(10, 10, picco_core::image::Rgb([0, 0, 200]));
        for x in 0..10 {
            for y in 0..5 {
                img.put_pixel(x, y, picco_core::image::Rgb([100, 0, 0]));
            }
        }
        assert_eq!(average(&img.into()), Color32::from_rgb(50, 0, 100));
    }

    #[test]
    fn keys_come_back() {
        for backdrop in Backdrop::ALL {
            assert_eq!(Backdrop::from_key(backdrop.key()), Some(backdrop));
        }
    }
}
