//! Short messages that float up in the bottom right corner and go away by
//! themselves: what was done, and, for longer, what went wrong. Clicks go
//! through them to whatever is underneath.

use eframe::egui;

/// Seconds a message stays, and an error.
const SHOWN: f64 = 4.0;
const SHOWN_ERROR: f64 = 10.0;
/// Seconds it takes to fade out.
const FADE: f64 = 0.3;
/// Messages on screen at once, newest at the bottom.
const ON_SCREEN: usize = 3;
/// Messages remembered, shown or not.
const KEPT: usize = 20;
const WIDTH: f32 = 380.0;

struct Toast {
    text: String,
    error: bool,
    /// When it first showed (egui time); none until then.
    shown_at: Option<f64>,
}

impl Toast {
    fn life(&self) -> f64 {
        if self.error { SHOWN_ERROR } else { SHOWN }
    }

    /// How visible it is at `now`: 1, then down to 0 as it fades.
    fn opacity(&self, now: f64) -> f32 {
        let age = self.shown_at.map_or(0.0, |at| now - at);
        ((self.life() - age) / FADE).clamp(0.0, 1.0) as f32
    }
}

#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
}

impl Toasts {
    pub fn say(&mut self, text: impl Into<String>) {
        self.push(text.into(), false);
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.push(text.into(), true);
    }

    fn push(&mut self, text: String, error: bool) {
        // The same words again only start the clock again.
        self.list.retain(|t| t.text != text);
        self.list.push(Toast { text, error, shown_at: None });
        if self.list.len() > KEPT {
            self.list.remove(0);
        }
    }

    /// The latest message.
    #[cfg(test)]
    pub fn last(&self) -> &str {
        self.list.last().map_or("", |t| t.text.as_str())
    }

    /// Draws the messages in the bottom right corner of `area`, above `below`
    /// (the selection bar) where they would cover it; `busy`, while something
    /// runs (a folder scan), stays under them with a spinner.
    pub fn show(&mut self, ctx: &egui::Context, area: egui::Rect, below: Option<egui::Rect>, busy: Option<&str>) {
        let now = ctx.input(|i| i.time);
        for toast in &mut self.list {
            toast.shown_at.get_or_insert(now);
        }
        let live: Vec<usize> = (0..self.list.len()).filter(|&i| self.list[i].opacity(now) > 0.0).collect();
        let live = &live[live.len().saturating_sub(ON_SCREEN)..];
        if live.is_empty() && busy.is_none() {
            return;
        }
        let p = crate::theme::palette_of(ctx);
        let frame = |error: bool| {
            egui::Frame::new()
                .fill(p.float)
                .stroke(egui::Stroke::new(1.0, if error { p.danger } else { p.float_line }))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(90),
                })
        };
        let mut bottom = area.bottom() - 16.0;
        if let Some(bar) = below.filter(|bar| bar.right() > area.right() - 16.0 - WIDTH) {
            bottom = bottom.min(bar.top() - 8.0);
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(egui::pos2(area.right() - 16.0, bottom))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if let Some(busy) = busy {
                        frame(false).show(ui, |ui| {
                            ui.set_max_width(WIDTH);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.add(egui::Label::new(egui::RichText::new(busy).color(p.text)).wrap());
                            });
                        });
                    }
                    for &i in live.iter().rev() {
                        let toast = &self.list[i];
                        ui.scope(|ui| {
                            ui.multiply_opacity(toast.opacity(now));
                            frame(toast.error).show(ui, |ui| {
                                ui.set_max_width(WIDTH);
                                ui.add(egui::Label::new(egui::RichText::new(&toast.text).color(p.text)).wrap());
                            });
                        });
                    }
                });
            });
        // Wake up for the next fade, then to draw it.
        let next = live
            .iter()
            .map(|&i| &self.list[i])
            .map(|t| t.shown_at.unwrap_or(now) + t.life() - FADE - now)
            .fold(f64::INFINITY, f64::min);
        if next <= 0.0 {
            ctx.request_repaint();
        } else if next.is_finite() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(next));
        }
    }
}
