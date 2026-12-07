//! The strips of photos: the one under the photo in the viewer, as in
//! Picasa's Edit View, and the tray's. Only the thumbnails in sight are
//! drawn, so long folders stay quick.

use crate::grid::{self, FileRef};
use crate::icons;
use crate::thumbs::{Thumb, ThumbCache};
use eframe::egui;
use picco_core::library::MediaFile;
use picco_core::media::MediaKind;

/// Height of a cell, thumbnail plus margin.
pub const CELL: f32 = 64.0;

const PIN_GREEN: egui::Color32 = egui::Color32::from_rgb(47, 158, 91);

/// What happened to a thumbnail in the strip.
pub enum Pick {
    Clicked(FileRef),
    DoubleClicked(FileRef),
}

/// Fills the right-click menu of a thumbnail.
pub type ContextMenu<'a> = &'a mut dyn FnMut(&mut egui::Ui, FileRef);

/// Draws the strip and returns the photo clicked, if any. The current photo
/// is scrolled to the middle whenever it changes; `pinned` photos get a green
/// pin, as held photos did in Picasa's tray. `label` names each thumbnail for
/// screen readers, from the file name.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    items: &[(FileRef, &MediaFile)],
    current: Option<FileRef>,
    pinned: &[FileRef],
    thumbs: &mut ThumbCache,
    label: impl Fn(&str) -> String,
    mut menu: Option<ContextMenu>,
) -> Option<Pick> {
    let centered_on = ui.scope_id().with("filmstrip centered on");
    let mut area = egui::ScrollArea::horizontal().id_salt("filmstrip").auto_shrink([false, true]);
    if let Some(current) = current
        && ui.data(|d| d.get_temp::<FileRef>(centered_on)) != Some(current)
        && let Some(index) = items.iter().position(|(at, _)| *at == current)
    {
        let offset = (index as f32 + 0.5) * CELL - ui.available_width() / 2.0;
        // Never past the end: the scroll area would show that for a frame
        // and then jump back, which jerks the strip near the last photos.
        let end = (items.len() as f32 * CELL - ui.available_width()).max(0.0);
        area = area.horizontal_scroll_offset(offset.clamp(0.0, end));
        ui.data_mut(|d| d.insert_temp(centered_on, current));
    }

    let mut clicked = None;
    area.show_viewport(ui, |ui, viewport| {
        // A strip shorter than the window sits in the middle.
        let length = items.len() as f32 * CELL;
        let pad = ((ui.available_width() - length) / 2.0).max(0.0);
        let (strip, _) = ui.allocate_exact_size(egui::vec2(length + pad, CELL), egui::Sense::hover());
        let first = ((viewport.min.x - pad) / CELL).floor().max(0.0) as usize;
        let last = (((viewport.max.x - pad) / CELL).ceil().max(0.0) as usize).min(items.len());
        for (i, &(at, file)) in items.iter().enumerate().take(last).skip(first) {
            let left = strip.min.x + pad + i as f32 * CELL;
            let rect = egui::Rect::from_min_size(egui::pos2(left, strip.min.y), egui::vec2(CELL, CELL));
            let response = ui.interact(rect, ui.scope_id().with(("filmstrip", at)), egui::Sense::click());
            let painter = ui.painter_at(rect);
            let inner = rect.shrink(4.0);
            if Some(at) == current {
                painter.rect_filled(rect, 4.0, ui.visuals().selection.bg_fill);
            } else if response.hovered() {
                painter.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            let image = match thumbs.get(&file.path, file.kind, &file.meta) {
                Thumb::Ready(texture) => {
                    let size = texture.size_vec2();
                    let scale = (inner.width() / size.x).min(inner.height() / size.y);
                    let image = egui::Rect::from_center_size(inner.center(), size * scale);
                    painter.image(texture.id(), image, grid::full_uv(), egui::Color32::WHITE);
                    image
                }
                Thumb::Pending | Thumb::Failed => {
                    painter.rect_filled(inner, 2.0, ui.visuals().faint_bg_color);
                    inner
                }
            };
            if file.meta.star {
                grid::paint_star(&painter, inner.left_bottom() + egui::vec2(1.0, -1.0), 12.0);
            }
            if pinned.contains(&at) {
                let center = image.right_top() + egui::vec2(-5.0, 5.0);
                painter.circle(center, 4.5, PIN_GREEN, egui::Stroke::new(1.5, egui::Color32::WHITE));
            }
            if file.kind == MediaKind::Video {
                icons::paint(
                    &painter,
                    inner.right_bottom() - egui::vec2(8.0, 8.0),
                    icons::PLAY,
                    11.0,
                    egui::Color32::WHITE,
                );
            }
            let name = file.name();
            let label = label(&name);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, Some(at) == current, &label));
            let response = response.on_hover_text(&name);
            if response.double_clicked() {
                clicked = Some(Pick::DoubleClicked(at));
            } else if response.clicked() && Some(at) != current {
                clicked = Some(Pick::Clicked(at));
            }
            if let Some(menu) = menu.as_mut() {
                response.context_menu(|ui| menu(ui, at));
            }
        }
    });
    clicked
}

/// A thumbnail's height in the strip under the photo, the room around it for
/// the current one's ring, the gap between two, and the widest shape.
const FILM_HEIGHT: f32 = 46.0;
const RING_ROOM: f32 = 4.0;
const FILM_GAP: f32 = 5.0;
const FILM_WIDEST: f32 = 1.6;
/// How much the other thumbnails show, against the current one's 1.
const DIMMED: f32 = 0.55;

/// The strip under the photo: `counter` ("3 of 14"), then the photos in
/// their own shapes, the `current` one ringed in the accent and the others
/// dimmed until hovered. Returns the photo clicked, if any.
pub fn under_photo(
    ui: &mut egui::Ui,
    items: &[(FileRef, &MediaFile)],
    current: FileRef,
    thumbs: &mut ThumbCache,
    counter: &str,
) -> Option<Pick> {
    let p = crate::theme::palette(ui);
    // Whole pixels, so a thumbnail a hair off its usual shape moves nothing.
    let widths: Vec<f32> =
        items.iter().map(|(_, f)| (FILM_HEIGHT * grid::aspect(thumbs, f).min(FILM_WIDEST)).round()).collect();
    let mut starts = Vec::with_capacity(widths.len());
    let mut x = RING_ROOM;
    for width in &widths {
        starts.push(x);
        x += width + FILM_GAP;
    }
    let length = x - FILM_GAP + RING_ROOM;

    // The counter keeps its width as the numbers change, so the strip
    // after it does not shift.
    let text = |s: &str| {
        egui::WidgetText::from(egui::RichText::new(s).size(12.0).color(p.text_soft)).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        )
    };
    let widest = counter.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>();
    let words = text(counter);
    let counter_width = text(&widest).size().x.max(words.size().x);
    let gap = 10.0;
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let room = ui.available_width();
        ui.add_space(((room - counter_width - gap - length) / 2.0).max(0.0));
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(counter_width, FILM_HEIGHT + 2.0 * RING_ROOM), egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, counter));
        let at = egui::pos2(rect.right() - words.size().x, rect.center().y - words.size().y / 2.0);
        ui.painter().galley(at, words, p.text_soft);
        ui.add_space(gap);

        let view = ui.available_width().min(length);
        let centered_on = ui.scope_id().with("filmstrip centered on");
        let mut area = egui::ScrollArea::horizontal().id_salt("filmstrip").auto_shrink([true, true]).max_width(view);
        if ui.data(|d| d.get_temp::<FileRef>(centered_on)) != Some(current)
            && let Some(i) = items.iter().position(|(at, _)| *at == current)
        {
            // Never past the end: the scroll area would show that for a
            // frame and then jump back, which jerks the strip.
            let offset = starts[i] + widths[i] / 2.0 - view / 2.0;
            area = area.horizontal_scroll_offset(offset.clamp(0.0, (length - view).max(0.0)));
            ui.data_mut(|d| d.insert_temp(centered_on, current));
        }
        // Its spring would pull a strip set to the end back over frames.
        ui.spacing_mut().scroll.kinetic.rubber_band = false;
        area.show_viewport(ui, |ui, viewport| {
            let (strip, _) =
                ui.allocate_exact_size(egui::vec2(length, FILM_HEIGHT + 2.0 * RING_ROOM), egui::Sense::hover());
            let first = starts.partition_point(|&s| s < viewport.min.x - FILM_HEIGHT * FILM_WIDEST);
            let last = starts.partition_point(|&s| s < viewport.max.x);
            for i in first..last {
                let (at, file) = items[i];
                let rect = egui::Rect::from_min_size(
                    strip.min + egui::vec2(starts[i], RING_ROOM),
                    egui::vec2(widths[i], FILM_HEIGHT),
                );
                let response = ui.interact(rect, ui.scope_id().with(("filmstrip", at)), egui::Sense::click());
                let is_current = at == current;
                let shown = if is_current || response.hovered() { 1.0 } else { DIMMED };
                match thumbs.get(&file.path, file.kind, &file.meta) {
                    Thumb::Ready(texture) => {
                        egui::Image::from_texture(texture)
                            .uv(grid::cover_uv(texture.size_vec2(), rect.size()))
                            .corner_radius(4)
                            .tint(egui::Color32::WHITE.gamma_multiply(shown))
                            .paint_at(ui, rect);
                    }
                    Thumb::Pending | Thumb::Failed => {
                        ui.painter().rect_filled(rect, 4.0, p.field.gamma_multiply(shown));
                    }
                }
                if is_current {
                    let ring = egui::Stroke::new(2.0, p.accent);
                    ui.painter().rect_stroke(rect.expand(3.0), 6.0, ring, egui::StrokeKind::Middle);
                }
                if file.kind == MediaKind::Video {
                    let white = egui::Color32::WHITE.gamma_multiply(shown);
                    icons::paint(ui.painter(), rect.right_bottom() - egui::vec2(8.0, 8.0), icons::PLAY, 11.0, white);
                }
                let name = file.name();
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_current, &name));
                let response = response.on_hover_text(&name);
                if response.double_clicked() {
                    clicked = Some(Pick::DoubleClicked(at));
                } else if response.clicked() && !is_current {
                    clicked = Some(Pick::Clicked(at));
                }
            }
        });
    });
    clicked
}
