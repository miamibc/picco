//! The rows of the left panel: an icon, a name and a count, as in the
//! design; section titles in small capitals with a button beside them.

use crate::icons;
use crate::theme::{Palette, RADIUS, ROW_HEIGHT, SEMIBOLD, weight};
use eframe::egui;

/// One row of the left panel.
pub struct NavRow<'a> {
    icon: Option<char>,
    label: &'a str,
    count: Option<String>,
    selected: bool,
    faint: bool,
    depth: usize,
    /// Rows with something under them get an arrow: open or closed.
    pub open: Option<bool>,
}

impl<'a> NavRow<'a> {
    pub fn new(icon: Option<char>, label: &'a str) -> Self {
        NavRow { icon, label, count: None, selected: false, faint: false, depth: 0, open: None }
    }

    pub fn count(self, count: usize) -> Self {
        self.count_text(count.to_string())
    }

    pub fn count_text(mut self, text: String) -> Self {
        self.count = Some(text);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Greyed: a folder on the way to others, with no photos of its own.
    pub fn faint(mut self) -> Self {
        self.faint = true;
        self
    }

    /// How far in it is, under the row it belongs to.
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }
}

/// Draws a row; its response, and whether its arrow was clicked.
pub fn nav_row(ui: &mut egui::Ui, p: &Palette, row: NavRow<'_>) -> (egui::Response, bool) {
    let indent = row.depth as f32 * 16.0;
    let (rect, response) = ui
        .horizontal(|ui| {
            ui.add_space(indent);
            ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click())
        })
        .inner;
    // The count goes into the name, so a screen reader says it too.
    let label = match &row.count {
        Some(count) => format!("{}  ({count})", row.label),
        None => row.label.to_owned(),
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, row.selected, &label));

    let fill = if row.selected {
        p.current_row
    } else if response.hovered() {
        p.hover
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS - 1, fill);
    let mut x = rect.left() + 10.0;
    let middle = rect.center().y;
    if let Some(icon) = row.icon {
        let color = if row.selected { p.text } else { p.text_soft };
        icons::paint(painter, egui::pos2(x + 8.5, middle), icon, 17.0, color);
        x += 17.0 + 10.0;
    }
    let mut right = rect.right() - 10.0;
    let mut toggled = false;
    if let Some(open) = row.open {
        let at = egui::pos2(right - 7.0, middle);
        let arrow = ui.interact(
            egui::Rect::from_center_size(at, egui::vec2(24.0, 24.0)),
            response.id.with("open"),
            egui::Sense::click(),
        );
        toggled = arrow.clicked();
        let color = if arrow.hovered() { p.text } else { p.text_faint };
        icons::paint(ui.painter(), at, if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 14.0, color);
        right -= 14.0 + 8.0;
    }
    let painter = ui.painter();
    if let Some(count) = &row.count {
        let color = if row.selected { p.text_soft } else { p.text_faint };
        let galley = painter.layout_no_wrap(count.clone(), egui::FontId::proportional(12.0), color);
        right -= galley.size().x;
        painter.galley(egui::pos2(right, middle - galley.size().y / 2.0), galley, color);
        right -= 8.0;
    }
    let font = if row.selected { weight(crate::theme::MEDIUM, 13.0) } else { egui::FontId::proportional(13.0) };
    let color = if row.faint { p.text_faint } else { p.text };
    let mut job = egui::text::LayoutJob::simple_singleline(row.label.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(egui::pos2(x, middle - galley.size().y / 2.0), galley, color);
    (response, toggled)
}

/// A section title in small capitals with a button at its right (an
/// icon named `name`); the button's response.
pub fn nav_header(ui: &mut egui::Ui, p: &Palette, title: &str, icon: char, name: &str) -> egui::Response {
    header_row(ui, p, title, |ui| icons::named(small_button(ui, icon), name))
}

/// Like [`nav_header`], with a menu under the button.
pub fn nav_header_menu(
    ui: &mut egui::Ui,
    p: &Palette,
    title: &str,
    icon: char,
    name: &str,
    menu: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    header_row(ui, p, title, |ui| {
        let button = egui::Button::new(icons::atom(icon)).frame_when_inactive(false).min_size(egui::vec2(24.0, 24.0));
        let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, menu);
        icons::named(response, name)
    })
}

fn small_button(ui: &mut egui::Ui, icon: char) -> egui::Response {
    ui.add(egui::Button::new(icons::atom(icon)).frame_when_inactive(false).min_size(egui::vec2(24.0, 24.0)))
}

fn header_row(
    ui: &mut egui::Ui,
    p: &Palette,
    title: &str,
    button: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let inner = ui.horizontal(|ui| {
        ui.add_space(10.0);
        let mut job = egui::text::LayoutJob::default();
        let format = egui::TextFormat {
            font_id: weight(SEMIBOLD, 11.0),
            color: p.text_faint,
            extra_letter_spacing: 0.7,
            ..Default::default()
        };
        job.append(&title.to_uppercase(), 0.0, format);
        ui.label(job);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            ui.spacing_mut().button_padding = egui::vec2(4.0, 4.0);
            button(ui)
        })
        .inner
    });
    ui.add_space(5.0);
    inner.inner
}
