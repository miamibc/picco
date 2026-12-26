//! Full-size view of one photo with the edit panel.
//!
//! The photo is decoded once into a working copy; edits are then rendered
//! from that copy in the background, so slider changes preview quickly.

use crate::backdrop::Backdrop;
use crate::effect_previews::{self, EffectPreviews};
use crate::grid;
use crate::icons;
use crate::info;
use crate::player::{Player, PlayerAction};
use crate::star;
use crate::tools::{self, CropTool, RedEyeTool, Tool, ToolAction};
use eframe::egui;
use picco_core::adjust;
use picco_core::effects::{self, Group};
use picco_core::filters::{Filter, FilterStack, Value};
use picco_core::image::DynamicImage;
use picco_core::image::imageops::FilterType;
use picco_core::library::MediaFile;
use picco_core::media::MediaKind;
use picco_core::meta::PhotoMeta;
use picco_core::render;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, OnceLock};

/// Longest side of the working copy; larger photos are downscaled for display.
const WORKING_SIDE: u32 = 2560;
/// Longest side of the smaller copy edits are previewed on while a slider
/// moves, so the picture keeps up with it.
const PREVIEW_SIDE: u32 = 1280;

/// Strongest zoom, in screen pixels per photo pixel.
const MAX_ZOOM: f32 = 3.0;
/// The least zoom the slider, Ctrl+wheel and the percent button go to; Fit
/// may show a big photo smaller still.
const MIN_ZOOM: f32 = 0.3;

/// Wheel travel, in points, that moves to the next or previous photo.
const WHEEL_STEP: f32 = 40.0;
/// The round Previous and Next buttons beside the photo: their radius, how
/// far in from the stage's edges, and the room they keep free beside a
/// fitted photo.
const SIDE_RADIUS: f32 = 22.0;
const SIDE_INSET: f32 = 20.0;
const SIDE_ROOM: f32 = 88.0;
/// The edit panel's width, and the margin a fitted photo keeps beside it.
const EDIT_PANEL_WIDTH: f32 = 340.0;
const EDIT_MARGIN: egui::Vec2 = egui::vec2(40.0, 24.0);

pub enum ViewerAction {
    Previous,
    Next,
    First,
    Last,
    /// Switch full-screen viewing (F11) on or off.
    FullScreen(bool),
    Close,
    ToggleStar,
    Rotate(i8),
    SetCaption(Option<String>),
    SetFilters(FilterStack),
    Slideshow,
    /// Delete: to the trash (or out of the album), then on to the next photo.
    Delete,
    /// Show or hide the Properties panel (Alt+Enter).
    ToggleInfo,
    Export,
    OpenInEditor,
    LocateOnDisk,
    /// Writes the edits into the file, the original kept; or into a copy.
    Save,
    SaveCopy,
    /// A new file was created in the folder (a saved video frame).
    FileAdded(PathBuf),
    Status(String),
}

/// Photos prepared ahead on each side of the one on screen.
pub const AHEAD: usize = 2;
/// Compare pressed for longer than this, in seconds, was held, not clicked.
const HOLD: f64 = 0.3;

/// A photo decoded and rendered with its edits, ready to show.
struct Prepared {
    base: Arc<DynamicImage>,
    /// Working-copy pixels per photo pixel.
    scale: f32,
    texture: (RenderKey, egui::TextureHandle),
    /// The picture with the photo's saved edits, which `texture` may only
    /// preview.
    key: RenderKey,
    /// The smaller copy, when the picture was first made from it.
    preview: Option<PreviewInfo>,
    /// The sharp picture still being made after a preview.
    sharp: Option<(Receiver<Rendered>, Stop)>,
}

/// The working copy decoded, its scale and a first picture of the photo with
/// its edits, or why decoding failed.
type PreparedResult = Result<Made, String>;

struct Made {
    base: Arc<DynamicImage>,
    scale: f32,
    image: egui::ColorImage,
}

/// The smaller copy, its size, and working-copy pixels per pixel of it.
type PreviewInfo = (PreviewCopy, [u32; 2], f32);

/// Tells a render in the background to give up once dropped.
struct Stop(Arc<AtomicBool>);

impl Stop {
    fn new() -> (Self, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        (Self(Arc::clone(&flag)), flag)
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A rendered picture.
type Rendered = egui::ColorImage;

/// Width and height in pixels.
type Size = (u32, u32);

/// What a texture shows: the file plus the edits it was rendered with.
type RenderKey = (PathBuf, String);
/// The smaller copy for previews, made by the first render that wants it.
type PreviewCopy = Arc<OnceLock<DynamicImage>>;
/// The start of a photo's edit stack and the picture it makes, before the
/// rotation.
type KeptRender = (PathBuf, Vec<Filter>, Arc<DynamicImage>);
/// Pictures kept for the smaller copy and for the working copy.
type KeptRenders = Arc<Mutex<[Vec<KeptRender>; 2]>>;
/// How many pictures are kept for each copy.
const KEPT: usize = 4;

/// A photo turning a quarter after Rotate. Until the turned picture is
/// made, the one on screen before it spins into its place.
struct Spin {
    path: PathBuf,
    texture: egui::TextureHandle,
    /// The render key of `texture`; a picture with another one is the
    /// turned photo.
    key: String,
    /// The photo's size, as `shown_size` gives it for `texture`.
    size: egui::Vec2,
    /// Quarter turns from the picture in `texture`: where the spin starts
    /// (past zero when Rotate came again mid-turn) and where it ends.
    from: f32,
    to: f32,
    started: f64,
}

impl Spin {
    /// Quarter turns from the picture in `texture` at `now`.
    fn at(&self, now: f64) -> f32 {
        self.from + (self.to - self.from) * crate::player::spun(self.started, now)
    }
}

/// The tabs of the edit panel.
#[derive(Default, Clone, Copy, PartialEq)]
enum EditTab {
    #[default]
    Basic,
    Tuning,
    Effects,
}

/// How the photo is zoomed; the user picks it, and it stays from photo to photo.
#[derive(Default, Clone, Copy, PartialEq)]
enum ZoomMode {
    /// The whole photo in the window.
    #[default]
    Fit,
    /// One photo pixel per screen pixel.
    Actual,
    /// The user's own zoom, from the slider, Ctrl+wheel or the percent button.
    Custom,
}

/// Room under the photo for the floating bar, and how far up it floats.
const BAR_ROOM: f32 = 80.0;
const BAR_LIFT: f32 = 20.0;

#[derive(Default)]
pub struct Viewer {
    /// Working copy and its size relative to the original photo.
    base: Option<(PathBuf, Arc<DynamicImage>, f32)>,
    /// The working copy and picture being made for the photo on screen.
    base_loading: Option<(RenderKey, Receiver<PreparedResult>)>,
    /// Neighbours of the photo on screen (and the one just left), prepared
    /// so paging through shows each at once, without a blank frame.
    ahead: std::collections::HashMap<PathBuf, Result<Prepared, String>>,
    ahead_jobs: std::collections::HashMap<PathBuf, (RenderKey, Receiver<PreparedResult>)>,
    texture: Option<(RenderKey, egui::TextureHandle)>,
    /// The picture being rendered, whether it previews edits not saved yet,
    /// and what makes it give up when dropped.
    rendering: Option<(RenderKey, Receiver<Rendered>, bool, Stop)>,
    /// The working copy made smaller for previews, made once when first
    /// wanted, and how many working-copy pixels one of its pixels stands for.
    preview: Option<(PathBuf, PreviewCopy, [u32; 2], f32)>,
    /// Starts of edit stacks already rendered: each render begins from the
    /// longest one it shares, so trying out the edit on top, or adding one,
    /// does not apply all the edits under it again.
    kept: KeptRenders,
    error: Option<String>,
    caption: String,
    caption_for: Option<PathBuf>,
    /// Uncommitted edits while a slider is being dragged.
    draft: Option<(PathBuf, FilterStack)>,
    editing: bool,
    /// The edit panel's tab, kept from photo to photo.
    edit_tab: EditTab,
    /// The levels of the photo with its edits, for the Tuning tab.
    levels: crate::info::Levels,
    /// The photo with each effect, for the Effects tab.
    effect_previews: EffectPreviews,
    /// The open Crop or Straighten tool and the file it belongs to.
    tool: Option<(PathBuf, Tool)>,
    player: Player,
    /// Screen pixels per photo pixel (1.0 is 1:1); `None` fits the window.
    zoom: Option<f32>,
    /// Fit, 1:1 or a zoom of the user's: changed only by the user, kept from
    /// photo to photo. `zoom` follows from it each frame.
    zoom_mode: ZoomMode,
    /// The user's zoom, for [`ZoomMode::Custom`] and the percent button.
    custom_zoom: Option<f32>,
    /// Offset of the zoomed photo's centre from the middle of the view.
    pan: egui::Vec2,
    /// The zoom that fits the photo, as of the last frame.
    fit_zoom: f32,
    /// Wheel travel not yet turned into a photo change.
    wheel: f32,
    /// The file the zoom, pan and detail belong to.
    view_for: Option<PathBuf>,
    /// The photo at full resolution with its edits, for zooming past the
    /// working copy.
    detail: Option<(RenderKey, egui::TextureHandle)>,
    detail_job: Option<(RenderKey, Receiver<egui::ColorImage>)>,
    /// The photo without its edits (rotation kept), for before/after.
    original: Option<(RenderKey, egui::TextureHandle)>,
    original_job: Option<(RenderKey, Receiver<egui::ColorImage>)>,
    /// Whether the original is shown alone: Compare is held down this frame.
    show_original: bool,
    /// Since when Compare is pressed.
    compare_pressed: Option<f64>,
    /// Comparing with the original: how far across the photo the line
    /// between the two is, 0 to 1.
    compare: Option<f32>,
    /// The photo cropped and straightened but without its other edits, so
    /// that it lies exactly over the edited one while comparing.
    aligned: Option<(RenderKey, egui::TextureHandle)>,
    aligned_job: Option<(RenderKey, Receiver<egui::ColorImage>)>,
    /// Full-screen viewing: just the photo, no panels.
    full_screen: bool,
    /// What is behind the photo in full screen.
    pub backdrop: Backdrop,
    /// The average colour of the picture on screen, and of which one.
    average: Option<(RenderKey, egui::Color32)>,
    /// Edits taken off by Undo, newest last, for Redo. Any other edit
    /// clears them, as in every editor.
    redo: Vec<Filter>,
    /// Pixel size from the file header, for the info line.
    header_size: Option<(PathBuf, Option<Size>)>,
    /// Where the Star button was this frame, for the star to fly from.
    star_button: Option<egui::Rect>,
    /// The star flying onto a photo just starred.
    star_flight: Option<star::Flight>,
    /// The badge vanishing from a photo just unstarred.
    star_puff: Option<star::Puff>,
    /// The space the photo or video is shown in.
    photo_area: Option<egui::Rect>,
    /// The photo turning after Rotate.
    spin: Option<Spin>,
    /// The whole stage, the floating bar's too, last frame.
    stage: Option<egui::Rect>,
    /// Where in the listing the photo is, on the bar; the filmstrip shows
    /// it when it is there.
    pub counter_on_bar: bool,
    /// How wide the floating bar is with its words; narrower than that,
    /// some go.
    bar_width: f32,
    /// Starring shows no flying star (Options > Animations off).
    pub still: bool,
    /// The photo's thumbnail, with its edits, shown until the photo is ready.
    pub placeholder: Option<egui::TextureHandle>,
    /// The crop aspect last picked, for the next crop.
    crop_shape: tools::CropShape,
}

impl Viewer {
    pub fn show(&mut self, ui: &mut egui::Ui, file: &MediaFile, position: (usize, usize)) -> Option<ViewerAction> {
        self.star_button = None;
        let action = self.show_photo(ui, file, position);
        let now = ui.input(|i| i.time);
        let Some(area) = self.photo_area else { return action };
        if let Some(ViewerAction::Rotate(turns)) = action {
            self.start_spin(now, file, turns);
        }
        if matches!(action, Some(ViewerAction::ToggleStar)) && !self.still {
            if file.meta.star {
                self.star_flight = None;
                self.star_puff = Some(star::Puff::new(now));
            } else {
                let from = self.star_button.map_or(area.center_bottom(), |r| r.center());
                self.star_flight = Some(star::Flight::new(now, from));
                self.star_puff = None;
            }
        }
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("star")));
        // The badge is painted from its left bottom corner (see `picture`).
        let badge = area.left_bottom() + egui::vec2(24.0, -26.0);
        if let Some(flight) = &self.star_flight {
            if flight.paint(&painter, now, area, badge) {
                ui.ctx().request_repaint();
            } else {
                self.star_flight = None;
            }
        }
        if let Some(puff) = &self.star_puff {
            if puff.paint(&painter, now, badge) {
                ui.ctx().request_repaint();
            } else {
                self.star_puff = None;
            }
        }
        action
    }

    /// Stops a playing video, when the viewer is left.
    pub fn stop_video(&mut self) {
        self.player.stop();
    }

    #[cfg(test)]
    pub fn star_flying(&self) -> bool {
        self.star_flight.is_some()
    }

    #[cfg(test)]
    pub fn star_puffing(&self) -> bool {
        self.star_puff.is_some()
    }

    fn show_photo(&mut self, ui: &mut egui::Ui, file: &MediaFile, position: (usize, usize)) -> Option<ViewerAction> {
        // A draft ends with another photo, or once the app saved it.
        if self.draft.as_ref().is_some_and(|(path, stack)| path != &file.path || stack == &file.meta.filters) {
            self.draft = None;
        }
        if self.tool.as_ref().is_some_and(|(path, _)| path != &file.path) {
            self.tool = None;
        }
        if self.view_for.as_ref() != Some(&file.path) {
            self.view_for = Some(file.path.clone());
            // A star flying for the photo before would land on this one.
            self.star_flight = None;
            self.star_puff = None;
            // The zoom mode stays; the new photo starts in its middle.
            self.pan = egui::Vec2::ZERO;
            self.wheel = 0.0;
            self.detail = None;
            self.detail_job = None;
            self.original = None;
            self.original_job = None;
            self.aligned = None;
            self.aligned_job = None;
            self.compare = None;
            self.redo.clear();
            let size =
                (file.kind == MediaKind::Photo).then(|| picco_core::image::image_dimensions(&file.path).ok()).flatten();
            self.header_size = Some((file.path.clone(), size));
        }
        if self.caption_for.as_ref() != Some(&file.path) {
            self.caption = file.meta.caption.clone().unwrap_or_default();
            self.caption_for = Some(file.path.clone());
        }
        let mut action = None;

        if self.full_screen {
            self.show_original = false;
        } else {
            let p = crate::theme::palette(ui);
            let frame =
                crate::theme::stage_frame(&p).inner_margin(egui::Margin { left: 16, right: 16, top: 2, bottom: 12 });
            if !self.is_editing(file) {
                egui::Panel::bottom("viewer_caption").frame(frame).show_separator_line(false).show(ui, |ui| {
                    if let Some(a) = self.caption_field(ui, file) {
                        action = Some(a);
                    }
                });
            }
            if let Some(a) = self.floating_bar(ui, file, position) {
                action = Some(a);
            }
        }
        if file.kind == MediaKind::Video {
            // Videos get the player instead of the photo editor.
            self.player.still = self.still;
            self.player.bottom_room = if self.full_screen { 0.0 } else { BAR_ROOM };
            let mut player_action = self.player.show(ui, file).map(from_player);
            self.photo_area = self.player.area();
            self.stage = self.photo_area.map(|a| a.with_max_y(a.max.y + self.player.bottom_room));
            if let Some(area) = self.photo_area {
                self.paint_star_badge(ui, area, file.meta.star);
                if !self.full_screen {
                    player_action = player_action.or(self.side_buttons(ui, area, position));
                }
            }
            return action.or(player_action).or_else(|| self.navigation_keys(ui, file));
        }
        self.player.stop();
        if !self.full_screen && self.is_editing(file) {
            let frame = crate::theme::panel_frame(&crate::theme::palette(ui)).inner_margin(14);
            egui::Panel::right("edit_panel").resizable(false).exact_size(EDIT_PANEL_WIDTH).frame(frame).show(
                ui,
                |ui| {
                    if let Some(a) = self.edit_panel(ui, file) {
                        action = Some(a);
                    }
                },
            );
        }
        // Until the app saves the new edits, they are what to show; else the
        // picture before them would be rendered for a moment.
        if let Some(ViewerAction::SetFilters(stack)) = &action {
            self.draft = Some((file.path.clone(), stack.clone()));
        }

        let meta = self.effective_meta(file);
        self.update_rendering(ui.ctx(), file, &meta);
        self.update_original(ui.ctx(), file);
        self.update_aligned(ui.ctx(), &file.path, &meta);
        let picture_action = egui::CentralPanel::no_frame().show(ui, |ui| self.picture(ui, &meta, position)).inner;
        self.update_detail(ui.ctx(), file, &meta);
        if action.is_none() && picture_action.is_some() {
            return picture_action;
        }

        // Shortcuts only when no text field is taking the keys.
        let keys_free = action.is_none() && !ui.ctx().egui_wants_keyboard_input();
        // Tool panels have no text fields, so Enter and Esc always reach the tool,
        // even while one of its sliders has keyboard focus.
        if action.is_none() && self.tool.is_some() {
            let (apply, cancel) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            let tool_action = if cancel {
                Some(ToolAction::Cancel)
            } else if apply {
                match &self.tool {
                    Some((_, Tool::Crop(crop))) => crop.apply(file.meta.rotate),
                    Some((_, Tool::Straighten { amount })) => {
                        (*amount != 0.0).then(|| ToolAction::Apply(tools::straighten_filter(*amount)))
                    }
                    Some((_, Tool::RedEye(tool))) => tool.filter().map(ToolAction::Apply),
                    Some((_, Tool::Effect { spec, params, .. })) => {
                        Some(ToolAction::Apply(effects::to_filter(spec, params)))
                    }
                    None => None,
                }
            } else {
                None
            };
            return tool_action.and_then(|a| self.finish_tool(a, file));
        }
        if keys_free {
            action = self.navigation_keys(ui, file);
        }
        action
    }

    /// Keys shared by photos and videos, ignored while a text field has focus
    /// (which has its own Ctrl+Z).
    fn navigation_keys(&mut self, ui: &egui::Ui, file: &MediaFile) -> Option<ViewerAction> {
        if ui.ctx().egui_wants_keyboard_input() {
            return None;
        }
        let (undo, redo) = ui.input(|i| {
            let command = i.modifiers.command;
            (
                command && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                command && (i.key_pressed(egui::Key::Y) || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
            )
        });
        if file.kind != MediaKind::Video {
            if undo {
                return self.undo(file);
            }
            if redo {
                return self.redo(file);
            }
        }
        if self.compare.is_some() && !self.full_screen && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.compare = None;
            return None;
        }
        if self.editing && !self.full_screen && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.editing = false;
            return None;
        }
        ui.input(|i| {
            let f = i.key_pressed(egui::Key::F) && i.modifiers.is_none();
            if self.full_screen && i.key_pressed(egui::Key::B) && i.modifiers.is_none() {
                self.backdrop = self.backdrop.next();
                None
            } else if f || i.key_pressed(egui::Key::F11) || (self.full_screen && i.key_pressed(egui::Key::Escape)) {
                Some(ViewerAction::FullScreen(!self.full_screen))
            } else if i.key_pressed(egui::Key::Escape) {
                Some(ViewerAction::Close)
            } else if i.key_pressed(egui::Key::Home) {
                Some(ViewerAction::First)
            } else if i.key_pressed(egui::Key::End) {
                Some(ViewerAction::Last)
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                Some(ViewerAction::Previous)
            } else if i.key_pressed(egui::Key::ArrowRight) {
                Some(ViewerAction::Next)
            } else if i.key_pressed(egui::Key::S) && i.modifiers.is_none() {
                Some(ViewerAction::ToggleStar)
            } else if i.key_pressed(egui::Key::Delete) && i.modifiers.is_none() {
                Some(ViewerAction::Delete)
            } else if i.key_pressed(egui::Key::R) && i.modifiers.command {
                Some(ViewerAction::Rotate(if i.modifiers.shift { -1 } else { 1 }))
            } else {
                None
            }
        })
    }

    /// The bar floating over the bottom of the stage: star, rotations, Edit,
    /// slideshow, where in the listing, Original and the zoom. Where the
    /// stage was last frame, so Original holds before the photo is drawn.
    fn floating_bar(&mut self, ui: &mut egui::Ui, file: &MediaFile, position: (usize, usize)) -> Option<ViewerAction> {
        let Some(stage) = self.stage else {
            self.show_original = false;
            return None;
        };
        let p = crate::theme::palette(ui);
        let compact = stage.width() - 40.0 < self.bar_width;
        let shade = if ui.visuals().dark_mode { 120 } else { 36 };
        let frame = egui::Frame::new()
            .fill(p.float)
            .stroke(egui::Stroke::new(1.0, p.float_line))
            .corner_radius(crate::theme::FLOAT_RADIUS)
            .inner_margin(6)
            .shadow(egui::Shadow {
                offset: [0, 14],
                blur: 40,
                spread: 0,
                color: egui::Color32::from_black_alpha(shade),
            });
        let mut action = None;
        let bar = egui::Area::new(egui::Id::unique("viewer bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(stage.center().x, stage.bottom() - BAR_LIFT))
            .show(ui.ctx(), |ui| {
                frame.show(ui, |ui| {
                    let row = egui::Layout::left_to_right(egui::Align::Center);
                    ui.allocate_ui_with_layout(egui::vec2(0.0, 38.0), row, |ui| {
                        action = self.bar_buttons(ui, file, position, compact);
                    })
                    .response
                })
            });
        if !compact {
            self.bar_width = bar.response.rect.width();
        }
        action
    }

    fn bar_buttons(
        &mut self,
        ui: &mut egui::Ui,
        file: &MediaFile,
        position: (usize, usize),
        compact: bool,
    ) -> Option<ViewerAction> {
        let p = crate::theme::palette(ui);
        let mut action = None;
        ui.spacing_mut().item_spacing.x = 2.0;
        let divider = |ui: &mut egui::Ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(13.0, 22.0), egui::Sense::hover());
            ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0, p.float_line));
        };
        if self.is_editing(file) {
            // The comparison with the original, then the zoom.
            if self.tool.is_none() {
                self.compare_button(ui, file, true);
                divider(ui);
            } else {
                self.show_original = false;
            }
            let percent = self.zoom.unwrap_or(self.fit_zoom) * 100.0;
            ui.add_space(4.0);
            ui.label(egui::RichText::new(format!("{percent:.0}%")).color(p.text_soft));
            ui.add_space(6.0);
            return None;
        }
        let square = egui::vec2(38.0, 38.0);
        let icon_button = |ui: &mut egui::Ui, icon: egui::Atom<'static>, name: &str| {
            icons::named(ui.add(egui::Button::new(icon).frame_when_inactive(false).min_size(square)), name)
        };
        let (icon, name) = if file.meta.star {
            (icons::atom_in(icons::STAR, p.star), tr!("Starred"))
        } else {
            (icons::atom(icons::STAR), tr!("Star"))
        };
        let star = icon_button(ui, icon, name);
        self.star_button = Some(star.rect);
        if star.on_hover_text("S").clicked() {
            action = Some(ViewerAction::ToggleStar);
        }
        if icon_button(ui, icons::atom(icons::ROTATE_LEFT), tr!("Rotate counterclockwise (Ctrl+Shift+R)")).clicked() {
            action = Some(ViewerAction::Rotate(-1));
        }
        if icon_button(ui, icons::atom(icons::ROTATE_RIGHT), tr!("Rotate clockwise (Ctrl+R)")).clicked() {
            action = Some(ViewerAction::Rotate(1));
        }
        divider(ui);
        // Greyed out for videos rather than hidden, so the bar does not jump.
        let photo = file.kind != MediaKind::Video;
        let ink = p.on_accent;
        let edit = if compact {
            egui::Button::new(icons::atom_in(icons::EDIT, ink))
        } else {
            let words = egui::RichText::new(tr!("Edit")).font(crate::theme::weight(crate::theme::SEMIBOLD, 13.0));
            egui::Button::new((icons::atom_in(icons::EDIT, ink), words.color(ink)))
        };
        let edit = ui
            .add_enabled(photo, edit.fill(p.accent).min_size(square))
            .on_hover_text(tr!("Show the edit panel"))
            .on_disabled_hover_text(tr!("Videos are not edited in Picco"));
        let edit = if compact { icons::named(edit, tr!("Edit")) } else { edit };
        if edit.clicked() {
            self.editing = true;
        }
        let slideshow = if compact {
            egui::Button::new(icons::atom(icons::PLAY))
        } else {
            egui::Button::new((icons::atom(icons::PLAY), tr!("Slideshow")))
        };
        let slideshow = ui.add(slideshow.frame_when_inactive(false).min_size(square)).on_hover_text("Ctrl+4");
        let slideshow = if compact { icons::named(slideshow, tr!("Slideshow")) } else { slideshow };
        if slideshow.clicked() {
            action = Some(ViewerAction::Slideshow);
        }
        divider(ui);
        if !compact && self.counter_on_bar {
            ui.label(egui::RichText::new(counter(position)).color(p.text_soft));
            ui.add_space(6.0);
        }
        if file.kind != MediaKind::Video {
            self.original_and_zoom(ui, file);
        } else {
            self.show_original = false;
        }
        if file.kind == MediaKind::Video
            && ui
                .add(egui::Button::new(tr!("Save Frame as Photo")).frame_when_inactive(false))
                .on_hover_text(tr!("Save the frame on screen next to the video"))
                .clicked()
        {
            action = self.player.save_frame(file.meta.rotate).map(from_player);
        }
        action
    }

    /// Compare: a click shows the original beside the edited photo, with a
    /// line between them to drag, and a click on the button, Original by then,
    /// goes back. Held down, it shows the original alone. So does the \ key.
    fn compare_button(&mut self, ui: &mut egui::Ui, file: &MediaFile, icon: bool) {
        let edited = self.texture.is_some() && !file.meta.filters.0.is_empty();
        let held = std::mem::take(&mut self.show_original);
        let label = if held || self.compare.is_some() { tr!("Original") } else { tr!("Compare") };
        // As wide as the longer of its two words, so it keeps its size and
        // the bar does not jump.
        let font = egui::TextStyle::Button.resolve(ui.style());
        let words =
            |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE).size().x;
        let spacing = ui.spacing();
        let icon_width = if icon { icons::SIZE + spacing.icon_spacing } else { 0.0 };
        let width = icon_width + 2.0 * spacing.button_padding.x + words(tr!("Original")).max(words(tr!("Compare")));
        let button =
            if icon { egui::Button::new((icons::atom(icons::COMPARE), label)) } else { egui::Button::new(label) };
        let button = button.frame_when_inactive(false).selected(self.compare.is_some());
        let hint = if self.compare.is_some() {
            tr!("Click to end the comparison, hold to see the original alone; the \\ key does the same")
        } else {
            tr!("Click to compare with the original side by side, hold to see it alone; the \\ key does the same")
        };
        let button = ui
            .add_enabled(edited, button.min_size(egui::vec2(width.ceil(), 36.0)))
            .on_hover_text(hint)
            .on_disabled_hover_text(tr!("No edits to compare with"));
        let now = ui.input(|i| i.time);
        // The \ key does the same as the button.
        let keys_free = !ui.ctx().egui_wants_keyboard_input();
        let (key_held, key_released) =
            ui.input(|i| (i.key_down(egui::Key::Backslash), i.key_released(egui::Key::Backslash)));
        let down = button.is_pointer_button_down_on() || (keys_free && key_held);
        if down {
            self.compare_pressed.get_or_insert(now);
        }
        let long = self.compare_pressed.is_some_and(|since| now - since >= HOLD);
        if edited && !long && (button.clicked() || (keys_free && key_released)) {
            self.compare = if self.compare.is_some() { None } else { Some(0.5) };
        }
        if !down {
            self.compare_pressed = None;
        }
        if self.texture.is_some() && !edited {
            self.compare = None;
        }
        self.show_original = edited && down;
    }

    /// Compare and the zoom; none while a tool is open.
    fn original_and_zoom(&mut self, ui: &mut egui::Ui, file: &MediaFile) {
        if self.tool.is_some() {
            self.show_original = false;
            return;
        }
        let ready = self.texture.is_some();
        self.compare_button(ui, file, false);
        self.zoom_controls(ui, ready);
    }

    /// The caption under the photo, saved on Enter or when it loses focus;
    /// see-through until it is clicked into.
    fn caption_field(&mut self, ui: &mut egui::Ui, file: &MediaFile) -> Option<ViewerAction> {
        let mut action = None;
        let p = crate::theme::palette(ui);
        let id = ui.scope_id().with("caption");
        let focused = ui.memory(|m| m.has_focus(id));
        ui.vertical_centered(|ui| {
            let visuals = ui.visuals_mut();
            visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
            visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, p.float_line);
            visuals.selection.stroke = egui::Stroke::new(1.0, p.float_line);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.caption)
                    .id(id)
                    .hint_text(tr!("Add a caption. Future you will thank you."))
                    .align(egui::Align2::CENTER_CENTER)
                    .background_color(if focused { p.field } else { egui::Color32::TRANSPARENT })
                    .margin(egui::Margin::symmetric(12, 8))
                    .desired_width(ui.available_width().min(560.0)),
            );
            let committed = edit.lost_focus() || (edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            let caption = Some(self.caption.trim().to_owned()).filter(|c| !c.is_empty());
            if committed && caption != file.meta.caption {
                action = Some(ViewerAction::SetCaption(caption));
            }
        });
        action
    }

    /// The bar over the photo: back to the photos it is one of (`back`, a
    /// folder's or album's name), the file's name and facts, then Properties
    /// (`info_open` when shown), full screen and more; `delete` names what
    /// Delete does here.
    pub fn header(
        &self,
        ui: &mut egui::Ui,
        file: &MediaFile,
        back: &str,
        info_open: bool,
        delete: &str,
    ) -> Option<ViewerAction> {
        let mut action = None;
        let square = egui::vec2(36.0, 36.0);
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            let button = egui::Button::new((icons::atom(icons::ARROW_LEFT), back)).frame_when_inactive(false);
            let response = ui.add(button.min_size(egui::vec2(0.0, 36.0)));
            let name = tr!("Back to Library");
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if response.on_hover_text(format!("{name} (Esc)")).clicked() {
                action = Some(ViewerAction::Close);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let more = egui::Button::new(icons::atom(icons::MORE)).frame_when_inactive(false).min_size(square);
                let (response, _) = egui::containers::menu::MenuButton::from_button(more).ui(ui, |ui| {
                    if ui.button(tr!("Export to Folder…")).on_hover_text("Ctrl+Shift+S").clicked() {
                        action = Some(ViewerAction::Export);
                    }
                    if ui.button(tr!("Open in Editor")).on_hover_text("Ctrl+Shift+O").clicked() {
                        action = Some(ViewerAction::OpenInEditor);
                    }
                    if ui.button(tr!("Locate on Disk")).on_hover_text("Ctrl+Enter").clicked() {
                        action = Some(ViewerAction::LocateOnDisk);
                    }
                    ui.separator();
                    if ui.button(delete).on_hover_text("Delete").clicked() {
                        action = Some(ViewerAction::Delete);
                    }
                });
                icons::named(response, tr!("More"));
                let full =
                    egui::Button::new(icons::atom(icons::FULL_SCREEN)).frame_when_inactive(false).min_size(square);
                if icons::named(ui.add(full), tr!("Full screen (F or F11; Esc to leave)")).clicked() {
                    action = Some(ViewerAction::FullScreen(true));
                }
                let info = egui::Button::selectable(info_open, icons::atom(icons::INFO)).min_size(square);
                if icons::named(ui.add(info), tr!("Properties and tags (Alt+Enter)")).clicked() {
                    action = Some(ViewerAction::ToggleInfo);
                }
                // The name and the facts, in the middle of what is left; one
                // line for screen readers, as Picasa's line above the photo.
                let facts = self.facts(file);
                let spoken = std::iter::once(file.name()).chain(facts.iter().cloned()).collect::<Vec<_>>();
                title(ui, &file.name(), &facts.join("  ·  "), &spoken.join("   ·   "), file);
            });
        });
        action
    }

    /// The bar over the photo while editing: back to viewing, the file's name
    /// and how many edits it has, Undo and Redo.
    pub fn edit_header(&mut self, ui: &mut egui::Ui, file: &MediaFile) -> Option<ViewerAction> {
        let mut action = None;
        let square = egui::vec2(36.0, 36.0);
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            let back = egui::Button::new((icons::atom(icons::ARROW_LEFT), tr!("Back to Viewer")));
            if ui.add(back.frame_when_inactive(false).min_size(egui::vec2(0.0, 36.0))).on_hover_text("Esc").clicked() {
                self.editing = false;
                self.draft = None;
                action = self.finish_tool(ToolAction::Cancel, file);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let free = self.tool.is_none();
                let history = [
                    (icons::REDO, tr!("Redo"), tr!("Bring the edit back (Ctrl+Y)"), free && !self.redo.is_empty()),
                    (
                        icons::UNDO,
                        tr!("Undo"),
                        tr!("Remove the last edit (Ctrl+Z)"),
                        free && !file.meta.filters.0.is_empty(),
                    ),
                ];
                for (icon, name, hint, enabled) in history {
                    let button = egui::Button::new(icons::atom(icon)).frame_when_inactive(false).min_size(square);
                    let response = ui.add_enabled(enabled, button);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
                    if response.on_hover_text(hint).clicked() {
                        action = if icon == icons::UNDO { self.undo(file) } else { self.redo(file) };
                    }
                }
                let count = file.meta.filters.0.len();
                let status = if count == 0 {
                    tr!("No edits").to_owned()
                } else {
                    tr!("Edits: {n} · file unchanged", n = count)
                };
                title(ui, &file.name(), &status, &format!("{}   ·   {status}", file.name()), file);
            });
        });
        action
    }

    /// Date taken, pixel size and file size, like the line above the photo
    /// in Picasa.
    fn facts(&self, file: &MediaFile) -> Vec<String> {
        let mut parts = Vec::new();
        parts.push(match &file.taken {
            Some(taken) => crate::i18n::date_label(taken),
            None => tr!("file date {date}", date = crate::i18n::date_label(&file.sort_date())),
        });
        if file.kind == MediaKind::Video {
            if let Some(video) = self.player.info() {
                parts.push(format!("{} × {}", video.width, video.height));
                let secs = video.duration.as_secs();
                parts.push(format!("{}:{:02}", secs / 60, secs % 60));
            }
        } else if let Some(((w, h), original)) = self.pixel_size(file) {
            parts.push(match original {
                Some((ow, oh)) => {
                    tr!("{size} (original {original})", size = format!("{w} × {h}"), original = format!("{ow} × {oh}"))
                }
                None => format!("{w} × {h}"),
            });
        }
        parts.push(info::human_size(file.size));
        parts
    }

    /// The photo's size in pixels as edited, and its original size when a crop
    /// changed it; known once the photo is decoded.
    fn pixel_size(&self, file: &MediaFile) -> Option<(Size, Option<Size>)> {
        let (path, base, scale) = self.base.as_ref().filter(|(path, ..)| path == &file.path)?;
        let (key, texture) = self.texture.as_ref().filter(|(key, _)| &key.0 == path)?;
        // The file header has the exact size; the working copy may be scaled
        // down. EXIF orientation can swap the header's sides.
        let header = self.header_size.as_ref().filter(|(p, _)| p == path).and_then(|(_, size)| *size);
        let original = match header {
            Some((w, h)) if (w > h) != (base.width() > base.height()) && w != h => (h, w),
            Some(size) => size,
            None => ((base.width() as f32 / scale).round() as u32, (base.height() as f32 / scale).round() as u32),
        };
        let per_px = original.0 as f32 / base.width() as f32;
        let [w, h] = self.shown_size(key, texture).into();
        let edited = ((w * per_px).round() as u32, (h * per_px).round() as u32);
        // Turning the photo swaps its sides without changing its size.
        let turned = key.1.starts_with('1') || key.1.starts_with('3');
        let same = if turned { (original.1, original.0) } else { original };
        let slack = per_px.ceil() as u32 + 1;
        let near = |a: u32, b: u32| a.abs_diff(b) <= slack;
        Some(if near(edited.0, same.0) && near(edited.1, same.1) { (same, None) } else { (edited, Some(same)) })
    }

    /// Fit, 1:1 and the zoom in percent as one switch of three, then the
    /// zoom slider; greyed out until the photo is `ready`.
    fn zoom_controls(&mut self, ui: &mut egui::Ui, ready: bool) {
        let fit = self.fit_zoom.max(0.01);
        let current = self.zoom.unwrap_or(fit);
        // The zoom on screen, whichever mode made it: the fit's own in Fit.
        let percent_label = format!("{:.0}%", current * 100.0);
        ui.scope(|ui| {
            // Joined: square inner corners, a hairline between the parts.
            ui.spacing_mut().item_spacing.x = 1.0;
            let round = ui.visuals().widgets.inactive.corner_radius;
            let left = egui::CornerRadius { ne: 0, se: 0, ..round };
            let right = egui::CornerRadius { nw: 0, sw: 0, ..round };
            // Framed even when off, so the three read as one button; the
            // percent keeps its width as the number changes.
            let segment = |selected: bool, text: &'static str, corners: egui::CornerRadius| {
                egui::Button::new(text).selected(selected).corner_radius(corners).min_size(egui::vec2(44.0, 0.0))
            };
            if ui
                .add_enabled(ready, segment(self.zoom_mode == ZoomMode::Fit, "Fit", left))
                .on_hover_text(tr!("Fit the photo in the window"))
                .clicked()
            {
                self.zoom_mode = ZoomMode::Fit;
                self.pan = egui::Vec2::ZERO;
            }
            if ui
                .add_enabled(ready, segment(self.zoom_mode == ZoomMode::Actual, "1:1", egui::CornerRadius::ZERO))
                .on_hover_text(tr!("One photo pixel per screen pixel"))
                .clicked()
            {
                self.scale_pan(1.0);
                self.zoom_mode = ZoomMode::Actual;
            }
            // The third part holds the percent and the slider, framed as
            // one with the two before.
            let custom = self.zoom_mode == ZoomMode::Custom;
            let visuals = ui.visuals();
            let fill = if custom { visuals.selection.bg_fill } else { visuals.widgets.inactive.weak_bg_fill };
            let height = ui.spacing().interact_size.y;
            ui.add_enabled_ui(ready, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .corner_radius(right)
                    .inner_margin(egui::Margin { left: 4, right: 10, top: 0, bottom: 0 })
                    .show(ui, |ui| {
                        ui.set_min_height(height);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        // The slider's rail (and resting handle) in a shade of
                        // the part's own fill, so it reads alike on the light
                        // and the dark theme and on the highlight.
                        let text = ui.visuals().text_color();
                        ui.visuals_mut().widgets.inactive.bg_fill = fill.lerp_to_gamma(text, 0.3);
                        let percent_button = egui::Button::new(&percent_label)
                            .selected(custom)
                            .frame(false)
                            .min_size(egui::vec2(40.0, height));
                        if ui.add(percent_button).on_hover_text(tr!("Keep this zoom from photo to photo")).clicked() {
                            // The zoom it shows, as it is now.
                            self.set_custom_zoom(current);
                        }
                        let mut percent = current * 100.0;
                        let slider = egui::Slider::new(&mut percent, MIN_ZOOM * 100.0..=MAX_ZOOM * 100.0)
                            .logarithmic(true)
                            .show_value(false);
                        // A change smaller than a whole percent is the
                        // slider's rounding, not the user.
                        if ui
                            .add(slider)
                            .on_hover_text(tr!("Zoom (Ctrl+wheel; drag the photo to look around)"))
                            .changed()
                            && (percent - current * 100.0).abs() >= 0.5
                        {
                            self.set_custom_zoom(percent / 100.0);
                        }
                    });
            });
        });
    }

    /// Switches to the user's own zoom, around the middle of the view.
    fn set_custom_zoom(&mut self, zoom: f32) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.scale_pan(zoom);
        self.custom_zoom = Some(zoom);
        self.zoom_mode = ZoomMode::Custom;
    }

    /// Keeps what is in the middle of the view there as the zoom goes to `zoom`.
    fn scale_pan(&mut self, zoom: f32) {
        let old = self.zoom.unwrap_or(self.fit_zoom.max(0.01));
        self.pan *= zoom / old;
    }

    /// Takes the last saved edit off the stack.
    fn undo(&mut self, file: &MediaFile) -> Option<ViewerAction> {
        let mut stack = file.meta.filters.clone();
        let filter = stack.0.pop()?;
        self.redo.push(filter);
        self.draft = None;
        Some(ViewerAction::SetFilters(stack))
    }

    /// Puts the last undone edit back.
    fn redo(&mut self, file: &MediaFile) -> Option<ViewerAction> {
        let filter = self.redo.pop()?;
        let mut stack = file.meta.filters.clone();
        stack.0.push(filter);
        self.draft = None;
        Some(ViewerAction::SetFilters(stack))
    }

    /// Ends the open tool, turning an applied tool into a new edit on the stack.
    fn finish_tool(&mut self, action: ToolAction, file: &MediaFile) -> Option<ViewerAction> {
        self.tool = None;
        match action {
            ToolAction::Apply(filter) => {
                self.redo.clear();
                let mut stack = file.meta.filters.clone();
                stack.0.push(filter);
                Some(ViewerAction::SetFilters(stack))
            }
            ToolAction::Cancel => None,
        }
    }

    fn edit_panel(&mut self, ui: &mut egui::Ui, file: &MediaFile) -> Option<ViewerAction> {
        // The heading, and a cross that closes the panel as Back to Viewer does.
        let mut close = false;
        ui.horizontal(|ui| {
            ui.heading(tr!("Edit"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = ui
                    .add(egui::Button::new(icons::atom(icons::X)).frame_when_inactive(false))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close Editing"));
                close = button.on_hover_text(tr!("Back to Viewer (Esc)")).clicked();
            });
        });
        ui.add_space(6.0);
        if close {
            self.editing = false;
            self.draft = None;
            return self.finish_tool(ToolAction::Cancel, file);
        }
        let image_px = self.texture.as_ref().map_or(egui::vec2(1.0, 1.0), |(key, t)| self.shown_size(key, t));
        let tool_action = match &mut self.tool {
            Some((_, Tool::Crop(crop))) => {
                crop.screen = ui.ctx().input(|i| i.viewport().monitor_size).unwrap_or(ui.ctx().content_rect().size());
                let action = crop.controls(ui, image_px, file.meta.rotate);
                self.crop_shape = crop.shape();
                Some(action)
            }
            Some((_, Tool::Straighten { amount })) => Some(tools::straighten_controls(ui, amount)),
            Some((_, Tool::RedEye(tool))) => Some(tool.controls(ui)),
            Some((_, Tool::Effect { spec, params, .. })) => Some(tools::effect_controls(ui, spec, params)),
            None => None,
        };
        if let Some(tool_action) = tool_action {
            return tool_action.and_then(|a| self.finish_tool(a, file));
        }
        self.edit_tabs(ui);
        ui.add_space(4.0);
        let saved = egui::Panel::bottom("edit_footer")
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 0, top: 12, bottom: 0 }))
            .show(ui, |ui| save_buttons(ui, !file.meta.filters.0.is_empty()))
            .inner;
        let action =
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| self.edit_body(ui, file)).inner;
        action.or(saved)
    }

    /// Basic, Tuning and Effects, one switch of three across the panel.
    fn edit_tabs(&mut self, ui: &mut egui::Ui) {
        let p = crate::theme::palette(ui);
        let frame =
            egui::Frame::new().fill(p.field).stroke(egui::Stroke::new(1.0, p.line)).corner_radius(9).inner_margin(3);
        frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let width = (ui.available_width() - 4.0) / 3.0;
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (EditTab::Basic, tr!("Basic")),
                    (EditTab::Tuning, tr!("Tuning")),
                    (EditTab::Effects, tr!("Effects")),
                ] {
                    let on = self.edit_tab == tab;
                    let words = egui::RichText::new(label)
                        .font(crate::theme::weight(crate::theme::MEDIUM, 13.0))
                        .color(if on { p.text } else { p.text_soft });
                    let button = egui::Button::new(words)
                        .fill(if on { p.picked } else { egui::Color32::TRANSPARENT })
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(6)
                        .truncate();
                    // A third each, however long the word: a wider tab
                    // would push the panel past its edge.
                    let response = ui.add_sized([width, 30.0], button);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
                    if response.clicked() {
                        self.edit_tab = tab;
                    }
                }
            });
        });
    }

    /// What the tab holds, then the edits made.
    fn edit_body(&mut self, ui: &mut egui::Ui, file: &MediaFile) -> Option<ViewerAction> {
        let committed = file.meta.filters.clone();
        let mut stack = self.draft.as_ref().map_or_else(|| committed.clone(), |(_, s)| s.clone());
        let mut commit = false;

        if self.edit_tab == EditTab::Basic {
            let tiles = [
                (icons::CROP, tr!("Crop"), ""),
                (icons::STRAIGHTEN, tr!("Straighten"), ""),
                (icons::LUCKY, tr!("I'm Feeling Lucky"), "enhance"),
                (icons::CONTRAST, tr!("Auto Contrast"), "autolight"),
                (icons::PALETTE, tr!("Auto Color"), "autocolor"),
                (icons::EYE, tr!("Red Eye"), ""),
            ];
            let width = (ui.available_width() - 8.0) / 2.0;
            for pair in tiles.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for &(icon, label, id) in pair {
                        if !tile(ui, icon, label, width).clicked() {
                            continue;
                        }
                        match icon {
                            icons::CROP => {
                                self.draft = None;
                                self.tool = Some((file.path.clone(), Tool::Crop(CropTool::new(self.crop_shape))));
                            }
                            icons::STRAIGHTEN => {
                                self.draft = None;
                                self.tool = Some((file.path.clone(), Tool::Straighten { amount: 0.0 }));
                            }
                            icons::EYE => {
                                self.draft = None;
                                self.tool = Some((file.path.clone(), Tool::RedEye(RedEyeTool::default())));
                            }
                            _ => {
                                stack.0.push(Filter::effect(id, []));
                                commit = true;
                            }
                        }
                    }
                });
                ui.add_space(4.0);
            }
        }

        if self.edit_tab == EditTab::Tuning {
            // The sliders edit the newest Tuning edit while it is on top of the
            // stack; after any other edit they start a new one, as Picasa does.
            let on_top = stack.0.last().is_some_and(|f| f.id == "finetune2");
            let current = stack.0.last().filter(|_| on_top);
            let mut values = [0usize, 1, 2, 4].map(|i| current.and_then(|f| f.float(i)).unwrap_or(0.0));
            let neutral = current.and_then(|f| f.color(3)).unwrap_or(0);
            let mut changed = false;
            let p = crate::theme::palette(ui);
            // The levels of the photo with its saved edits; the room for
            // them while they are measured.
            let frame = egui::Frame::new().fill(p.base).stroke(egui::Stroke::new(1.0, p.line)).corner_radius(10);
            frame.inner_margin(10).show(ui, |ui| match self.levels.of(ui.ctx(), file) {
                Some(levels) => crate::info::paint_histogram(ui, levels, 80.0),
                None => {
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 80.0), egui::Sense::hover());
                }
            });
            ui.add_space(12.0);
            let slider_width = ui.spacing().slider_width;
            ui.spacing_mut().slider_width = ui.available_width();
            for (value, (label, range)) in values.iter_mut().zip([
                (tr!("Fill Light"), 0.0..=1.0),
                (tr!("Highlights"), 0.0..=0.48),
                (tr!("Shadows"), 0.0..=0.48),
                (tr!("Color Temperature"), -1.0..=1.0),
            ]) {
                // The name, and the value out of 100 (-100 to 100 for the temperature).
                let percent = *value / range.end() * 100.0;
                // Painted, so the slider alone carries the name.
                let font = crate::theme::weight(crate::theme::MEDIUM, 13.0);
                let name = ui.painter().layout_no_wrap(label.to_owned(), font, p.text);
                let number =
                    ui.painter().layout_no_wrap(format!("{percent:.0}"), egui::FontId::proportional(13.0), p.text_soft);
                let (row, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), name.size().y), egui::Sense::hover());
                ui.painter().galley(row.left_top(), name, p.text);
                ui.painter().galley(egui::pos2(row.right() - number.size().x, row.top()), number, p.text_soft);
                let response = ui.add(egui::Slider::new(value, range).show_value(false));
                let now = f64::from(*value);
                response.widget_info(|| egui::WidgetInfo::slider(true, now, label));
                changed |= response.changed();
                // Save when a drag ends, or right away for keyboard and accessibility changes.
                commit |= response.drag_stopped() || (response.changed() && !response.dragged());
                ui.add_space(10.0);
            }
            ui.spacing_mut().slider_width = slider_width;
            if changed {
                let [fill, highlights, shadows, temperature] = values;
                let tuning = Filter::effect(
                    "finetune2",
                    [
                        Value::Float(fill),
                        Value::Float(highlights),
                        Value::Float(shadows),
                        Value::Color(neutral),
                        Value::Float(temperature),
                    ],
                );
                match stack.0.last_mut() {
                    Some(last) if on_top => *last = tuning,
                    _ => stack.0.push(tuning),
                }
            }
            let reset = egui::Button::new(egui::RichText::new(tr!("Reset Sliders")).color(p.text_soft));
            if ui.add_enabled(on_top, reset.frame_when_inactive(false)).clicked() {
                stack.0.pop();
                commit = true;
            }
        }

        if self.edit_tab == EditTab::Effects {
            let mut open_effect = None;
            self.effect_previews.update(ui.ctx(), file);
            let previews = &self.effect_previews;
            let width = (ui.available_width() - 16.0) / 3.0;
            let mut grid = |ui: &mut egui::Ui, group: Group| {
                let specs: Vec<_> = effect_previews::specs(group).collect();
                for row in specs.chunks(3) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for &spec in row {
                            let label = crate::i18n::tr(spec.label);
                            if effect_tile(ui, previews.get(spec.id), label, width).clicked() {
                                open_effect = Some(spec);
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            };
            grid(ui, Group::Picasa);
            ui.add_space(10.0);
            ui.label(egui::RichText::new(tr!("Creative Kit")).font(crate::theme::weight(crate::theme::SEMIBOLD, 13.0)));
            ui.add_space(4.0);
            grid(ui, Group::Creative);
            if let Some(spec) = open_effect {
                if spec.params.is_empty() {
                    stack.0.push(effects::to_filter(spec, &[]));
                    commit = true;
                } else {
                    self.draft = None;
                    self.tool =
                        Some((file.path.clone(), Tool::Effect { spec, params: effects::defaults(spec), grab: None }));
                    return None;
                }
            }
        }

        // The edits made, as chips under a line.
        let p = crate::theme::palette(ui);
        ui.add_space(6.0);
        let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, egui::Stroke::new(1.0, p.line));
        ui.add_space(10.0);
        let count = stack.0.len();
        let not_edits = |f: &&Filter| matches!(f.id.as_str(), "moviestart" | "movieend");
        let known = |f: &&Filter| adjust::is_supported(&f.id) || adjust::is_baked(&f.id);
        let hidden = stack.0.iter().filter(|f| !known(f) && !not_edits(f)).count();
        let names: Vec<String> = stack.0.iter().filter(known).map(|f| edit_name(&f.id)).collect();
        let mut history = None;
        ui.horizontal(|ui| {
            let title = egui::RichText::new(tr!("Applied").to_uppercase())
                .font(crate::theme::weight(crate::theme::SEMIBOLD, 11.0))
                .extra_letter_spacing(0.7)
                .color(p.text_faint);
            let spoken = if names.is_empty() {
                tr!("Applied").to_owned()
            } else {
                format!("{}: {}", tr!("Applied"), names.join(", "))
            };
            ui.label(title).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &spoken));
            if count > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let words = egui::RichText::new(tr!("Undo All")).size(12.0).color(p.text_soft);
                    if ui.add(egui::Button::new(words).frame_when_inactive(false)).clicked() {
                        // Redo brings them back one by one, oldest first.
                        self.redo.extend(committed.0.iter().rev().cloned());
                        self.draft = None;
                        history = Some(ViewerAction::SetFilters(FilterStack::default()));
                    }
                });
            }
        });
        ui.add_space(4.0);
        if names.is_empty() && hidden == 0 {
            ui.label(egui::RichText::new(tr!("No edits. The photo is fine as it is.")).size(12.0).color(p.text_faint));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for name in &names {
                let words = ui.painter().layout_no_wrap(name.clone(), egui::FontId::proportional(12.0), p.text);
                let (chip, _) = ui.allocate_exact_size(egui::vec2(words.size().x + 20.0, 26.0), egui::Sense::hover());
                ui.painter().rect_filled(chip, 13.0, p.hover);
                ui.painter().galley(chip.center() - words.size() / 2.0, words, p.text);
            }
        });
        if hidden > 0 {
            ui.label(egui::RichText::new(tr!("{n} not shown yet (kept in the file)", n = hidden)).weak())
                .on_hover_text(tr!("Picco keeps edits it cannot draw yet, so Picasa still sees them."));
        }

        if history.is_some() {
            return history;
        }
        if commit {
            self.draft = None;
            if stack != committed {
                self.redo.clear();
                return Some(ViewerAction::SetFilters(stack));
            }
            return None;
        }
        self.draft = (stack != committed).then(|| (file.path.clone(), stack));
        None
    }

    fn effective_meta(&self, file: &MediaFile) -> PhotoMeta {
        let mut meta = file.meta.clone();
        if let Some((_, stack)) = &self.draft {
            meta.filters = stack.clone();
        }
        match &self.tool {
            Some((_, Tool::Straighten { amount })) if *amount != 0.0 => {
                meta.filters.0.push(tools::straighten_filter(*amount));
            }
            Some((_, Tool::RedEye(tool))) => meta.filters.0.extend(tool.filter()),
            Some((_, Tool::Effect { spec, params, .. })) => meta.filters.0.push(effects::to_filter(spec, params)),
            _ => {}
        }
        meta
    }

    /// Draws the photo and handles the mouse on it: double-click (back to the
    /// library, like in Picasa), the wheel (next or previous photo), Ctrl+wheel
    /// or pinch (zoom) and dragging (look around a zoomed photo). Tools get
    /// the mouse to themselves and always see the whole photo.
    fn picture(&mut self, ui: &mut egui::Ui, meta: &PhotoMeta, position: (usize, usize)) -> Option<ViewerAction> {
        let stage = ui.max_rect();
        self.stage = Some(stage);
        // Above the floating bar; a zoomed photo goes on under it.
        let area = if self.full_screen { stage } else { stage.with_max_y(stage.max.y - BAR_ROOM) };
        // Beside the round Previous and Next buttons, a fitted photo keeps clear of them.
        let sides = !self.full_screen && self.tool.is_none() && !self.editing;
        let room = if sides {
            area.shrink2(egui::vec2(SIDE_ROOM, 0.0))
        } else if self.editing && !self.full_screen {
            area.shrink2(EDIT_MARGIN)
        } else {
            area
        };
        self.photo_area = Some(area);
        let background = ui.interact(area, ui.scope_id().with("backdrop"), egui::Sense::click());
        let mut double_clicked = false;
        let mut action = None;
        let backdrop = if self.full_screen {
            let average = self.average_color(meta);
            crate::backdrop::swatches(ui, stage, &mut self.backdrop, average);
            let color = self.backdrop.color(average);
            // Words on it, such as why a photo does not open.
            ui.visuals_mut().override_text_color = Some(crate::backdrop::text_on(color));
            color
        } else {
            crate::theme::palette(ui).stage
        };
        ui.painter().rect_filled(stage, 0.0, backdrop);
        // The spin ends once it has turned all the way and the turned
        // picture is here (or, should it never come, a while later).
        let now = ui.input(|i| i.time);
        if let Some(spin) = &self.spin {
            let turned = self.texture.as_ref().is_some_and(|(key, _)| key.0 == spin.path && key.1 != spin.key);
            let done = now - spin.started >= crate::player::SPIN;
            if spin.path != *self.texture.as_ref().map_or(&spin.path, |(key, _)| &key.0)
                || (done && turned)
                || now - spin.started > 5.0
            {
                self.spin = None;
            } else if !done {
                ui.ctx().request_repaint();
            }
        }
        // Handles are cheap to clone and keep `self` free for the zoom state.
        if let Some((key, texture)) = self.texture.clone() {
            let size = self.shown_size(&key, &texture);
            // Working-copy pixels per photo pixel.
            let base_scale = match &self.base {
                Some((path, _, scale)) if path == &key.0 => *scale,
                _ => 1.0,
            };
            // Small photos are not blown up, except while cropping, where room to aim helps.
            let max_scale = if matches!(self.tool, Some((_, Tool::Crop(_)))) { f32::INFINITY } else { 1.0 };
            let fit = (room.width() / size.x).min(room.height() / size.y).min(max_scale);
            self.fit_zoom = fit * base_scale;
            let zoomable = self.tool.is_none();
            // The zoom the mode asks for; tools show the photo fitted.
            self.zoom = match self.zoom_mode {
                _ if !zoomable => None,
                ZoomMode::Fit => None,
                ZoomMode::Actual => Some(1.0),
                ZoomMode::Custom => Some(self.custom_zoom.unwrap_or(self.fit_zoom)),
            };
            if !zoomable {
                self.pan = egui::Vec2::ZERO;
            }
            let hovered = ui.rect_contains_pointer(area);
            if zoomable && hovered {
                let (zoom_delta, scroll, pointer, command) = ui
                    .input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y, i.pointer.hover_pos(), i.modifiers.command));
                if zoom_delta != 1.0 {
                    let old = self.zoom.unwrap_or(self.fit_zoom);
                    // Keep the point under the pointer in place.
                    let pivot = pointer.map_or(egui::Vec2::ZERO, |p| p - area.center());
                    let target = (old * zoom_delta).clamp(MIN_ZOOM, MAX_ZOOM);
                    self.pan = pivot - (pivot - self.pan) * (target / old);
                    self.custom_zoom = Some(target);
                    self.zoom_mode = ZoomMode::Custom;
                    self.zoom = Some(target);
                } else if !command && scroll != 0.0 {
                    self.wheel += scroll;
                    if self.wheel.abs() >= WHEEL_STEP {
                        action = Some(if self.wheel > 0.0 { ViewerAction::Previous } else { ViewerAction::Next });
                        self.wheel = 0.0;
                    }
                }
            }
            let scale = self.zoom.map_or(fit, |zoom| zoom / base_scale);
            let shown = size * scale;
            let slack = ((shown - area.size()) / 2.0).max(egui::Vec2::ZERO);
            self.pan = self.pan.clamp(-slack, slack);
            let rect = egui::Rect::from_center_size(area.center() + self.pan, shown);
            // The full-resolution picture, once ready, replaces the magnified working copy.
            let detail = self.detail.as_ref().filter(|(detail_key, _)| detail_key == &key && self.zoom.is_some());
            let comparing = self.compare.filter(|_| self.tool.is_none() && !self.full_screen && !self.show_original);
            // Both sides of a comparison are equally sharp.
            let detail = detail.filter(|_| comparing.is_none());
            let shown_texture = detail.map_or(texture.id(), |(_, t)| t.id());
            match self.original.as_ref().filter(|(original_key, _)| self.show_original && original_key.0 == key.0) {
                // Before/after: the unedited photo, at the same zoom, around
                // the same centre; a crop makes it bigger than the edited one.
                Some((_, original)) => {
                    let size = original.size_vec2();
                    let fit = (area.width() / size.x).min(area.height() / size.y).min(1.0);
                    let scale = if self.zoom.is_some() { scale } else { fit };
                    let rect = egui::Rect::from_center_size(rect.center(), size * scale);
                    ui.painter().with_clip_rect(area).image(original.id(), rect, grid::full_uv(), egui::Color32::WHITE);
                    paint_label(ui.painter(), area, egui::Align2::LEFT_TOP, tr!("Original"));
                }
                None => match self.spin.as_ref() {
                    Some(spin) => {
                        // The picture before the turn, spun, and sized from
                        // its fit before the turn to its fit after.
                        let size = spin.size;
                        let same = (room.width() / size.x).min(room.height() / size.y).min(max_scale);
                        let turned = (room.width() / size.y).min(room.height() / size.x).min(max_scale);
                        let fit_at = |quarters: f32| if (quarters.round() as i32) % 2 == 0 { same } else { turned };
                        let spun = crate::player::spun(spin.started, now);
                        let fit = fit_at(spin.from) + (fit_at(spin.to) - fit_at(spin.from)) * spun;
                        let angle = spin.at(now) * std::f32::consts::FRAC_PI_2;
                        let (painter, id) = (ui.painter().with_clip_rect(area), spin.texture.id());
                        crate::player::paint_spun(
                            &painter,
                            area.center(),
                            size * fit,
                            id,
                            0,
                            angle,
                            egui::Color32::WHITE,
                        );
                    }
                    None => {
                        let painter = ui.painter().with_clip_rect(area);
                        painter.image(shown_texture, rect, grid::full_uv(), egui::Color32::WHITE);
                    }
                },
            }
            let response =
                ui.interact(rect.intersect(area), ui.scope_id().with("photo"), egui::Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Photo"));
            double_clicked = response.double_clicked();
            if zoomable && self.zoom.is_some() {
                if response.dragged() {
                    self.pan += response.drag_delta();
                }
                let icon = if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
                response.clone().on_hover_cursor(icon);
            }
            if let Some(split) = comparing
                && self.spin.is_none()
            {
                self.compare = Some(self.paint_comparison(ui, area, rect, scale, split));
            }
            match &mut self.tool {
                Some((_, Tool::Crop(crop))) => {
                    crop.interact(&response, rect, size);
                    crop.paint(ui.painter(), rect);
                }
                Some((_, Tool::Straighten { .. })) => tools::paint_grid(ui.painter(), rect),
                Some((_, Tool::RedEye(tool))) => tool.interact(ui.painter(), &response, rect, meta.rotate),
                Some((_, Tool::Effect { spec, params, grab })) => {
                    // Screen pixels per pixel of the photo.
                    let per_px = rect.width() / (size.x / base_scale);
                    tools::effect_handles(ui.painter(), &response, rect, meta.rotate, per_px, spec, params, grab);
                }
                None => {}
            }
        } else if let Some(error) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(tr!("Picco squinted at this file and gave up:\n{error}", error = error))
            });
        } else if let Some(thumb) = &self.placeholder {
            // Stretched to about the size the photo will take, no bigger than
            // the photo itself.
            let size = thumb.size_vec2();
            let photo_side = self.header_size.as_ref().and_then(|(_, size)| *size).map(|(w, h)| w.max(h) as f32);
            let limit = photo_side.map_or(f32::INFINITY, |side| side / size.max_elem());
            let fit = (room.width() / size.x).min(room.height() / size.y).min(limit);
            let rect = egui::Rect::from_center_size(area.center(), size * fit);
            ui.painter().image(thumb.id(), rect, grid::full_uv(), egui::Color32::WHITE);
        } else {
            ui.centered_and_justified(|ui| ui.spinner());
        }
        self.paint_star_badge(ui, area, meta.star);
        if sides && let Some(side) = self.side_buttons(ui, area, position) {
            return Some(side);
        }
        if self.tool.is_none() && (double_clicked || background.double_clicked()) {
            return Some(ViewerAction::Close);
        }
        action
    }

    /// The original over the left part of the edited photo at `rect`, and the
    /// line between them; returns where that is after dragging.
    fn paint_comparison(
        &self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        rect: egui::Rect,
        scale: f32,
        mut split: f32,
    ) -> f32 {
        // Zoomed in, the line crosses what is seen of the photo.
        let seen = rect.intersect(area);
        let strip = |split: f32| {
            let x = egui::lerp(seen.x_range(), split);
            egui::Rect::from_x_y_ranges(x - 12.0..=x + 12.0, seen.y_range())
        };
        let line = ui.interact(strip(split), ui.scope_id().with("compare line"), egui::Sense::drag());
        line.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, tr!("Compare")));
        if let Some(pointer) = line.interact_pointer_pos()
            && line.dragged()
        {
            split = ((pointer.x - seen.left()) / seen.width().max(1.0)).clamp(0.0, 1.0);
        }
        let line = line.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
        let x = strip(split).center().x;
        let path = self.texture.as_ref().map(|((path, _), _)| path);
        let of_photo = |picture: &'_ &(RenderKey, egui::TextureHandle)| Some(&picture.0.0) == path;
        // Cropped alone, the two would look the same: then the whole original.
        let whole = self.aligned.as_ref().filter(of_photo).is_some_and(|(key, _)| self.is_shown(key));
        let original = if whole { &self.original } else { &self.aligned };
        if let Some((_, original)) = original.as_ref().filter(of_photo) {
            let placed = egui::Rect::from_center_size(rect.center(), original.size_vec2() * scale);
            let left = area.with_max_x(x);
            let painter = ui.painter().with_clip_rect(left);
            // Nothing of the edited photo shows through where sizes differ.
            painter.rect_filled(left, 0.0, crate::theme::palette(ui).stage);
            painter.image(original.id(), placed, grid::full_uv(), egui::Color32::WHITE);
        }
        let sides = [
            (area.with_max_x(x), egui::Align2::LEFT_TOP, tr!("Original")),
            (area.with_min_x(x), egui::Align2::RIGHT_TOP, tr!("Edited")),
        ];
        for (side, corner, text) in sides {
            paint_label(&ui.painter().with_clip_rect(side), side.intersect(seen), corner, text);
        }
        let painter = ui.painter().with_clip_rect(area);
        let shade = egui::Color32::from_black_alpha(110);
        painter.vline(x, seen.y_range(), egui::Stroke::new(4.0, shade));
        painter.vline(x, seen.y_range(), egui::Stroke::new(2.0, egui::Color32::WHITE));
        let knob = egui::pos2(x, seen.center().y);
        let radius = if line.hovered() || line.dragged() { 17.0 } else { 15.0 };
        painter.circle(knob, radius, egui::Color32::WHITE, egui::Stroke::new(1.0, shade));
        for (icon, dx) in [(icons::CHEVRON_LEFT, -5.5), (icons::CHEVRON_RIGHT, 5.5)] {
            icons::paint(&painter, knob + egui::vec2(dx, 0.0), icon, 14.0, egui::Color32::BLACK);
        }
        split
    }

    /// Whether the picture on screen has just these edits.
    fn is_shown(&self, key: &RenderKey) -> bool {
        self.texture.as_ref().is_some_and(|(shown, _)| shown == key)
    }

    /// The average colour of the photo on screen with its edits; while it
    /// loads, that of the photo before, so the backdrop does not blink.
    fn average_color(&mut self, meta: &PhotoMeta) -> egui::Color32 {
        if let (Some((key, _)), Some((path, base, scale))) = (&self.texture, &self.base)
            && &key.0 == path
            && self.average.as_ref().is_none_or(|(made, _)| made != key)
        {
            let small = base.thumbnail(256, 256);
            let scale = scale * small.width() as f32 / base.width().max(1) as f32;
            let color = crate::backdrop::average(&render::apply_edits_scaled(small, meta, scale));
            self.average = Some((key.clone(), color));
        }
        self.average.as_ref().map_or(egui::Color32::BLACK, |(_, color)| *color)
    }

    /// The round Previous and Next buttons at the sides of `stage`; none
    /// where there is no photo that way.
    fn side_buttons(
        &self,
        ui: &egui::Ui,
        stage: egui::Rect,
        (position, count): (usize, usize),
    ) -> Option<ViewerAction> {
        let mut action = None;
        let sides = [
            (
                position > 0,
                -1.0,
                icons::CHEVRON_LEFT,
                tr!("Previous (Left arrow; Home for the first)"),
                ViewerAction::Previous,
            ),
            (
                position + 1 < count,
                1.0,
                icons::CHEVRON_RIGHT,
                tr!("Next (Right arrow; End for the last)"),
                ViewerAction::Next,
            ),
        ];
        for (there, side, icon, name, act) in sides {
            if !there {
                continue;
            }
            let x = stage.center().x + side * (stage.width() / 2.0 - SIDE_INSET - SIDE_RADIUS);
            let rect =
                egui::Rect::from_center_size(egui::pos2(x, stage.center().y), egui::Vec2::splat(2.0 * SIDE_RADIUS));
            let response = ui.interact(rect, ui.scope_id().with(("side", icon)), egui::Sense::click());
            let p = crate::theme::palette(ui);
            let fill = p.text.gamma_multiply(if response.hovered() { 0.14 } else { 0.06 });
            ui.painter().circle_filled(rect.center(), SIDE_RADIUS, fill);
            icons::paint(ui.painter(), rect.center(), icon, 20.0, p.text);
            if icons::named(response, name).clicked() {
                action = Some(act);
            }
        }
        action
    }

    /// The star in the corner of a starred photo or video. While the star
    /// flies, the badge waits for it to land.
    fn paint_star_badge(&self, ui: &egui::Ui, area: egui::Rect, starred: bool) {
        let now = ui.input(|i| i.time);
        if starred && self.star_flight.as_ref().is_none_or(|flight| flight.landed(now)) {
            grid::paint_star(&ui.painter().with_clip_rect(area), area.left_bottom() + egui::vec2(12.0, -12.0), 28.0);
        }
    }

    /// Renders the photo without its edits in the background, once per photo
    /// that has edits, so "Original" shows it without a wait.
    fn update_original(&mut self, ctx: &egui::Context, file: &MediaFile) {
        if let Some((key, rx)) = &self.original_job
            && let Ok(image) = rx.try_recv()
        {
            let texture = ctx.load_texture("viewer original", image, egui::TextureOptions::LINEAR);
            self.original = Some((key.clone(), texture));
            self.original_job = None;
        }
        let Some((path, base, scale)) = &self.base else { return };
        if path != &file.path
            || file.meta.filters.0.is_empty()
            || self.original.is_some()
            || self.original_job.is_some()
        {
            return;
        }
        let mut meta = file.meta.clone();
        meta.filters = FilterStack::default();
        let key: RenderKey = (file.path.clone(), format!("{}|{}", meta.rotate, meta.filters));
        let (tx, rx) = channel();
        let (base, scale) = (Arc::clone(base), *scale);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let rgba = render::apply_edits_scaled((*base).clone(), &meta, scale).to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let _ = tx.send(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()));
            ctx.request_repaint();
        });
        self.original_job = Some((key, rx));
    }

    /// While comparing, renders the photo with only the edits that move its
    /// parts about, again whenever those change.
    fn update_aligned(&mut self, ctx: &egui::Context, path: &std::path::Path, meta: &PhotoMeta) {
        if let Some((key, rx)) = &self.aligned_job
            && let Ok(image) = rx.try_recv()
        {
            let texture = ctx.load_texture("viewer aligned original", image, egui::TextureOptions::LINEAR);
            self.aligned = Some((key.clone(), texture));
            self.aligned_job = None;
        }
        if self.compare.is_none() || self.aligned_job.is_some() {
            return;
        }
        let Some((_, base, scale)) = self.base.as_ref().filter(|(of, ..)| of == path) else { return };
        let mut meta = meta.clone();
        meta.filters.0.retain(|f| matches!(f.id.as_str(), "crop64" | "tilt"));
        let key: RenderKey = (path.to_path_buf(), format!("{}|{}", meta.rotate, meta.filters));
        if self.aligned.as_ref().is_some_and(|(made, _)| *made == key) {
            return;
        }
        let (tx, rx) = channel();
        let (base, scale, ctx) = (Arc::clone(base), *scale, ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(color_image(render::apply_edits_scaled((*base).clone(), &meta, scale)));
            ctx.request_repaint();
        });
        self.aligned_job = Some((key, rx));
    }

    /// Renders the photo at full resolution in the background when the zoom
    /// magnifies the working copy, so 1:1 shows the real pixels.
    fn update_detail(&mut self, ctx: &egui::Context, file: &MediaFile, meta: &PhotoMeta) {
        if let Some((key, rx)) = &self.detail_job
            && let Ok(image) = rx.try_recv()
        {
            let texture = ctx.load_texture("viewer detail", image, egui::TextureOptions::LINEAR);
            self.detail = Some((key.clone(), texture));
            self.detail_job = None;
        }
        let Some((path, _, base_scale)) = &self.base else { return };
        let magnified = self.zoom.is_some_and(|zoom| zoom > *base_scale);
        if path != &file.path || *base_scale >= 1.0 || !magnified || self.detail_job.is_some() {
            return;
        }
        let wanted: RenderKey = (file.path.clone(), format!("{}|{}", meta.rotate, meta.filters));
        if self.detail.as_ref().is_some_and(|(key, _)| key == &wanted) {
            return;
        }
        let (tx, rx) = channel();
        let (path, kind, meta) = (file.path.clone(), file.kind, meta.clone());
        let max_side = ctx.input(|i| i.max_texture_side) as u32;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let Ok(img) = render::decode(&path, kind, &meta) else { return };
            let mut img = render::apply_edits_scaled(img, &meta, 1.0);
            if img.width().max(img.height()) > max_side {
                img = img.resize(max_side, max_side, FilterType::Triangle);
            }
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let _ = tx.send(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()));
            ctx.request_repaint();
        });
        self.detail_job = Some((wanted, rx));
    }

    /// Decodes the working copy when the file changes and re-renders whenever
    /// the wanted edits differ from the picture on screen. At most one render
    /// runs at a time; the newest wanted state is picked up when it finishes.
    fn update_rendering(&mut self, ctx: &egui::Context, file: &MediaFile, meta: &PhotoMeta) {
        self.poll_ahead(ctx);
        let have_base = self.base.as_ref().is_some_and(|(path, ..)| path == &file.path);
        let loading_base = self.base_loading.as_ref().is_some_and(|((path, _), _)| path == &file.path);
        if !have_base && !loading_base {
            self.keep_for_return();
            self.texture = None;
            self.error = None;
            if let Some(prepared) = self.ahead.remove(&file.path) {
                self.adopt(&file.path, prepared);
            } else if let Some(job) = self.ahead_jobs.remove(&file.path) {
                self.base_loading = Some(job);
            } else {
                self.base_loading = Some(prepare(ctx, file));
            }
        }
        if let Some((key, rx)) = &self.base_loading
            && let Ok(result) = rx.try_recv()
        {
            let prepared = into_prepared(ctx, key.clone(), result);
            let path = key.0.clone();
            self.base_loading = None;
            self.adopt(&path, prepared);
        }

        if let Some((key, rx, ..)) = &self.rendering
            && let Ok(image) = rx.try_recv()
        {
            let texture = ctx.load_texture("viewer", image, egui::TextureOptions::LINEAR);
            self.texture = Some((key.clone(), texture));
            self.rendering = None;
        }

        let Some((base_path, base, scale)) = &self.base else { return };
        if base_path != &file.path {
            return;
        }
        // Edits not saved yet (a slider moving, a tool open) are previewed on
        // the smaller copy; saved ones get the whole working copy.
        let previewing = meta.filters != file.meta.filters || meta.rotate != file.meta.rotate;
        let small = previewing && base.width().max(base.height()) > PREVIEW_SIDE;
        let mut wanted = render_key(file, meta);
        if small {
            wanted.1.push_str(PREVIEW_MARK);
        }
        if let Some((key, _, was_previewing, _)) = &self.rendering {
            // One preview after another is let finish: it is a single edit
            // (the rest is kept), and showing it keeps the picture moving
            // with the slider. Anything else out of date gives up before its
            // next edit, and the wanted picture starts now.
            if key == &wanted || (*was_previewing && previewing) {
                return;
            }
            self.rendering = None;
        }
        if self.texture.as_ref().is_some_and(|(key, _)| key == &wanted) {
            return;
        }
        if small && self.preview.as_ref().is_none_or(|(path, ..)| path != base_path) {
            let (size, per_px) = preview_size(base);
            self.preview = Some((base_path.clone(), Arc::new(OnceLock::new()), size, per_px));
        }
        let preview =
            self.preview.as_ref().filter(|_| small).map(|(_, cell, size, per_px)| (Arc::clone(cell), *size, *per_px));
        let (tx, rx) = channel();
        let (base, meta, scale, path) = (Arc::clone(base), meta.clone(), *scale, base_path.clone());
        let (kept, slot) = (Arc::clone(&self.kept), usize::from(!small));
        let ctx = ctx.clone();
        let (stop, stopped) = Stop::new();
        std::thread::spawn(move || {
            let scale = preview.as_ref().map_or(scale, |(_, _, per_px)| scale / per_px);
            let copy = || match &preview {
                Some((cell, [w, h], _)) => cell.get_or_init(|| base.resize_exact(*w, *h, FilterType::Triangle)).clone(),
                None => (*base).clone(),
            };
            let made = render_kept(copy, &meta.filters.0, scale, (&kept, slot, &path), &stopped);
            let Some(img) = made.filter(|_| !stopped.load(Ordering::Relaxed)) else { return };
            let _ = tx.send(color_image(render::turn(img, meta.rotate)));
            ctx.request_repaint();
        });
        self.rendering = Some((wanted, rx, previewing, stop));
    }

    /// The size of the picture on screen in working-copy pixels: a preview
    /// is made smaller and shown as big as the full picture.
    fn shown_size(&self, key: &RenderKey, texture: &egui::TextureHandle) -> egui::Vec2 {
        let per_px = match &self.preview {
            Some((path, _, _, per_px)) if key.1.ends_with(PREVIEW_MARK) && path == &key.0 => *per_px,
            _ => 1.0,
        };
        texture.size_vec2() * per_px
    }

    /// Puts a prepared photo on screen.
    fn adopt(&mut self, path: &std::path::Path, prepared: Result<Prepared, String>) {
        match prepared {
            Ok(Prepared { base, scale, texture, key, preview, sharp }) => {
                self.base = Some((path.to_path_buf(), base, scale));
                self.texture = Some(texture);
                if let Some((cell, size, per_px)) = preview {
                    self.preview = Some((path.to_path_buf(), cell, size, per_px));
                }
                // The sharp picture, once made, takes the preview's place.
                if let Some((rx, stop)) = sharp {
                    self.rendering = Some((key, rx, false, stop));
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Forgets every picture made: they are to be opened another way.
    pub fn forget_pictures(&mut self) {
        (self.base, self.base_loading, self.rendering) = (None, None, None);
        (self.texture, self.preview, self.error) = (None, None, None);
        (self.detail, self.detail_job) = (None, None);
        self.ahead.clear();
        self.ahead_jobs.clear();
    }

    /// Forgets the pictures of files that changed on disk.
    pub fn forget_files(&mut self, paths: &std::collections::HashSet<PathBuf>) {
        self.ahead.retain(|path, _| !paths.contains(path));
        self.ahead_jobs.retain(|path, _| !paths.contains(path));
        let shown = self.base.as_ref().map(|(path, ..)| path);
        let loading = self.base_loading.as_ref().map(|((path, _), _)| path);
        if shown.into_iter().chain(loading).any(|path| paths.contains(path)) {
            self.forget_pictures();
        }
    }

    /// Keeps the photo being left (or still being made) among those ahead,
    /// so going back to it is instant.
    fn keep_for_return(&mut self) {
        if let Some((key, rx)) = self.base_loading.take() {
            self.ahead_jobs.insert(key.0.clone(), (key, rx));
        }
        // Its edits being rendered would land on the next photo: the sharp
        // picture of its saved edits goes along, anything else is let go.
        let rendering = self.rendering.take();
        if let (Some((path, base, scale)), Some(texture)) = (self.base.take(), self.texture.take())
            && texture.0.0 == path
        {
            let key = (path.clone(), texture.0.1.trim_end_matches(PREVIEW_MARK).to_owned());
            let preview =
                self.preview.take().filter(|(p, ..)| p == &path).map(|(_, cell, size, per_px)| (cell, size, per_px));
            let sharp =
                rendering.filter(|(k, _, previewing, _)| k == &key && !previewing).map(|(_, rx, _, stop)| (rx, stop));
            self.ahead.insert(path, Ok(Prepared { base, scale, texture, key, preview, sharp }));
        }
    }

    fn poll_ahead(&mut self, ctx: &egui::Context) {
        let done: Vec<PathBuf> = self
            .ahead_jobs
            .iter()
            .filter_map(|(path, (key, rx))| Some((path, into_prepared(ctx, key.clone(), rx.try_recv().ok()?))))
            .map(|(path, prepared)| {
                self.ahead.insert(path.clone(), prepared);
                path.clone()
            })
            .collect();
        for path in done {
            self.ahead_jobs.remove(&path);
        }
    }

    /// Prepares the photos around the one on screen, `neighbours` nearest
    /// first, once that one is ready; lets go of the rest.
    pub fn prepare_ahead(&mut self, ctx: &egui::Context, current: &MediaFile, neighbours: &[&MediaFile]) {
        self.poll_ahead(ctx);
        let wanted = |path: &PathBuf| path == &current.path || neighbours.iter().any(|f| &f.path == path);
        self.ahead_jobs.retain(|path, _| wanted(path));
        self.ahead.retain(|path, prepared| match neighbours.iter().find(|f| &f.path == path) {
            // Edited since it was prepared: made again.
            Some(file) => prepared.as_ref().map_or(true, |p| p.key == render_key(file, &file.meta)),
            None => path == &current.path,
        });
        if self.base_loading.is_some() || self.rendering.is_some() || current.kind != MediaKind::Photo {
            return;
        }
        // Two at a time, so the photo opened next is not kept waiting.
        for file in neighbours.iter().filter(|f| f.kind == MediaKind::Photo) {
            if self.ahead_jobs.len() >= 2 {
                break;
            }
            if !self.ahead.contains_key(&file.path) && !self.ahead_jobs.contains_key(&file.path) {
                self.ahead_jobs.insert(file.path.clone(), prepare(ctx, file));
            }
        }
    }

    /// The picture on screen: whether it is a preview, its texture's size
    /// and its size as shown, in working-copy pixels.
    #[cfg(test)]
    pub fn picture_sizes(&self) -> Option<(bool, egui::Vec2, egui::Vec2)> {
        let (key, texture) = self.texture.as_ref()?;
        Some((key.1.ends_with(PREVIEW_MARK), texture.size_vec2(), self.shown_size(key, texture)))
    }

    /// The starts of edit stacks kept rendered, for the smaller copy and for
    /// the working copy.
    #[cfg(test)]
    pub fn kept(&self) -> [Vec<String>; 2] {
        self.kept.lock().unwrap().clone().map(|kept| {
            kept.into_iter().map(|(path, filters, _)| format!("{}|{}", path.display(), FilterStack(filters))).collect()
        })
    }

    /// The edits of the picture on screen and of the one being rendered.
    #[cfg(test)]
    pub fn picture_edits(&self) -> [Option<String>; 2] {
        [self.texture.as_ref().map(|(key, _)| key.1.clone()), self.rendering.as_ref().map(|(key, ..)| key.1.clone())]
    }

    /// Photos prepared ahead, ready to show.
    #[cfg(test)]
    pub fn prepared_ahead(&self) -> usize {
        self.ahead.values().filter(|p| p.is_ok()).count()
    }

    #[cfg(test)]
    pub fn is_spinning(&self) -> bool {
        self.spin.is_some()
    }

    #[cfg(test)]
    pub fn effect_preview_count(&self) -> usize {
        self.effect_previews.count()
    }

    /// True once the picture for this file and its saved edits is on screen.
    #[cfg(test)]
    pub fn is_loaded(&self, file: &MediaFile) -> bool {
        let wanted = (file.path.clone(), format!("{}|{}", file.meta.rotate, file.meta.filters));
        self.error.is_some()
            || (self.rendering.is_none() && self.texture.as_ref().is_some_and(|(key, _)| key == &wanted))
    }

    #[cfg(test)]
    pub fn tool_state(&self) -> String {
        match &self.tool {
            Some((_, Tool::Crop(crop))) => format!("crop {:?}", crop.rect),
            Some((_, Tool::Straighten { amount })) => format!("straighten {amount}"),
            Some((_, Tool::RedEye(tool))) => format!("red eye {}", tool.eyes.len()),
            Some((_, Tool::Effect { spec, params, .. })) => format!("effect {} {params:?}", spec.id),
            None => "none".into(),
        }
    }

    #[cfg(test)]
    pub fn player_state(&self) -> (bool, std::time::Duration, bool) {
        self.player.state()
    }

    /// How far across the line of the comparison is, once the original is
    /// ready beside it.
    #[cfg(test)]
    pub fn comparing(&self) -> Option<f32> {
        self.compare.filter(|_| self.aligned.is_some())
    }

    /// Whether the unedited photo is ready and being shown.
    #[cfg(test)]
    pub fn showing_original(&self) -> (bool, bool) {
        (self.original.is_some(), self.show_original)
    }

    /// Zoom in percent (`None` while fitting) and whether the
    /// full-resolution picture is on screen.
    #[cfg(test)]
    pub fn zoom_state(&self) -> (Option<f32>, egui::Vec2, bool) {
        let detail = self.zoom.is_some()
            && self.detail.is_some()
            && self.detail.as_ref().map(|(k, _)| k) == self.texture.as_ref().map(|(k, _)| k);
        (self.zoom.map(|z| (z * 100.0).round()), self.pan, detail)
    }

    /// The zoom mode and the user's own zoom, as kept in the settings:
    /// `fit`, `1:1` or `custom`, and a scale (1.0 is 100%).
    pub fn zoom_setting(&self) -> (&'static str, Option<f32>) {
        let mode = match self.zoom_mode {
            ZoomMode::Fit => "fit",
            ZoomMode::Actual => "1:1",
            ZoomMode::Custom => "custom",
        };
        (mode, self.custom_zoom)
    }

    /// Restores what [`Self::zoom_setting`] gave.
    pub fn set_zoom_setting(&mut self, mode: &str, zoom: Option<f32>) {
        self.custom_zoom = zoom.filter(|z| z.is_finite()).map(|z| z.clamp(MIN_ZOOM, MAX_ZOOM));
        self.zoom_mode = match mode {
            "1:1" => ZoomMode::Actual,
            "custom" if self.custom_zoom.is_some() => ZoomMode::Custom,
            _ => ZoomMode::Fit,
        };
    }

    /// The crop aspect to save: its name and whether it is turned to portrait.
    pub fn crop_setting(&self) -> (&'static str, bool) {
        self.crop_shape.setting()
    }

    pub fn set_crop_setting(&mut self, name: &str, portrait: bool) {
        self.crop_shape = tools::CropShape::from_setting(name, portrait);
    }

    pub fn is_full_screen(&self) -> bool {
        self.full_screen
    }

    /// Starts the photo or video on screen spinning by `turns` quarter turns,
    /// unless animations are off or the photo is zoomed or being edited
    /// with a tool.
    fn start_spin(&mut self, now: f64, file: &MediaFile, turns: i8) {
        if self.still || self.tool.is_some() || self.zoom_mode != ZoomMode::Fit {
            self.spin = None;
            return;
        }
        if file.kind == MediaKind::Video {
            self.player.spin(turns, now);
            return;
        }
        match &mut self.spin {
            Some(spin) if spin.path == file.path => {
                spin.from = spin.at(now);
                spin.to += f32::from(turns);
                spin.started = now;
            }
            _ => {
                self.spin = self.texture.as_ref().filter(|(key, _)| key.0 == file.path).map(|(key, texture)| Spin {
                    path: file.path.clone(),
                    texture: texture.clone(),
                    key: key.1.clone(),
                    size: self.shown_size(key, texture),
                    from: 0.0,
                    to: f32::from(turns),
                    started: now,
                });
            }
        }
    }

    /// Back from editing to viewing, a tool given up.
    pub fn stop_editing(&mut self) {
        self.editing = false;
        self.tool = None;
        self.draft = None;
    }

    /// Whether the photo is being edited: the edit panel instead of the
    /// filmstrip and the caption. Never a video.
    pub fn is_editing(&self, file: &MediaFile) -> bool {
        file.kind != MediaKind::Video && (self.editing || self.tool.is_some())
    }

    pub fn set_full_screen(&mut self, on: bool) {
        self.full_screen = on;
    }

    #[cfg(test)]
    pub fn open_edit_panel(&mut self) {
        self.editing = true;
    }
}

/// What a texture of `file` with edits `meta` shows.
/// Ends the render key of a picture made from the smaller preview copy.
const PREVIEW_MARK: &str = "|preview";

fn render_key(file: &MediaFile, meta: &PhotoMeta) -> RenderKey {
    (file.path.clone(), format!("{}|{}", meta.rotate, meta.filters))
}

/// Decodes the working copy of `file` and renders its saved edits, in the
/// background.
fn prepare(ctx: &egui::Context, file: &MediaFile) -> (RenderKey, Receiver<PreparedResult>) {
    let (tx, rx) = channel();
    let (path, kind, meta) = (file.path.clone(), file.kind, file.meta.clone());
    // Some GPUs take no textures over 2048 pixels.
    let working_side = WORKING_SIDE.min(ctx.input(|i| i.max_texture_side) as u32);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let img = match render::decode(&path, kind, &meta) {
            Ok(img) => img,
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
                ctx.request_repaint();
                return;
            }
        };
        let side = img.width().max(img.height());
        let (img, scale) = if side > working_side {
            (img.resize(working_side, working_side, FilterType::Triangle), working_side as f32 / side as f32)
        } else {
            (img, 1.0)
        };
        let image = color_image(render::apply_edits_scaled(img.clone(), &meta, scale));
        let _ = tx.send(Ok(Made { base: Arc::new(img), scale, image }));
        ctx.request_repaint();
    });
    (render_key(file, &file.meta), rx)
}

fn into_prepared(ctx: &egui::Context, key: RenderKey, result: PreparedResult) -> Result<Prepared, String> {
    let Made { base, scale, image } = result?;
    let texture = ctx.load_texture("viewer", image, egui::TextureOptions::LINEAR);
    Ok(Prepared { base, scale, texture: (key.clone(), texture), key, preview: None, sharp: None })
}

/// Words on a dark plate in a corner of the photo, if there is room.
fn paint_label(painter: &egui::Painter, area: egui::Rect, corner: egui::Align2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(16.0), egui::Color32::WHITE);
    if galley.size().x + 24.0 > area.width() || galley.size().y + 20.0 > area.height() {
        return;
    }
    let rect = corner.align_size_within_rect(galley.size(), area.shrink2(egui::vec2(12.0, 10.0)));
    painter.rect_filled(rect.expand(6.0), 4.0, egui::Color32::from_black_alpha(160));
    painter.galley(rect.min, galley, egui::Color32::WHITE);
}

/// The size of the smaller copy of `base`, and how many of `base`'s pixels
/// one of its pixels stands for.
fn preview_size(base: &DynamicImage) -> ([u32; 2], f32) {
    let fit = PREVIEW_SIDE as f32 / base.width().max(base.height()) as f32;
    let size = [base.width(), base.height()].map(|side| ((side as f32 * fit).round() as u32).max(1));
    (size, base.width() as f32 / size[0] as f32)
}

fn color_image(img: DynamicImage) -> egui::ColorImage {
    let rgba = img.to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
}

/// Applies `filters` to the copy `copy` makes, starting from the longest
/// start of them already kept for this photo and copy (`slot`), and keeps
/// what it makes: the stack without its last edit (the one usually tried
/// out next) and the whole stack. None when `stop` was set.
fn render_kept(
    copy: impl FnOnce() -> DynamicImage,
    filters: &[Filter],
    scale: f32,
    (kept, slot, path): (&KeptRenders, usize, &std::path::Path),
    stop: &AtomicBool,
) -> Option<DynamicImage> {
    let stopped = || stop.load(Ordering::Relaxed);
    let start = kept.lock().unwrap_or_else(|e| e.into_inner())[slot]
        .iter()
        .filter(|(p, done, _)| p == path && filters.starts_with(done))
        .max_by_key(|(_, done, _)| done.len())
        .map(|(_, done, img)| (done.len(), Arc::clone(img)));
    let (mut done, mut img) = match start {
        Some((done, img)) => (done, (*img).clone()),
        None => (0, copy()),
    };
    let keep = |filters: &[Filter], img: &DynamicImage| {
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        let list = &mut kept[slot];
        list.retain(|(p, f, _)| !(p == path && f == filters));
        if list.len() >= KEPT {
            list.remove(0);
        }
        list.push((path.to_path_buf(), filters.to_vec(), Arc::new(img.clone())));
    };
    let last = filters.len().saturating_sub(1);
    if done < last {
        img = render::apply_filters_until(img, &filters[done..last], scale, stopped)?;
        keep(&filters[..last], &img);
        done = last;
    }
    if done < filters.len() {
        img = render::apply_filters_until(img, &filters[done..], scale, stopped)?;
        keep(filters, &img);
    }
    Some(img)
}

fn from_player(action: PlayerAction) -> ViewerAction {
    match action {
        PlayerAction::SavedFrame(path) => ViewerAction::FileAdded(path),
        PlayerAction::Error(message) => ViewerAction::Status(message),
        PlayerAction::Close => ViewerAction::Close,
    }
}

/// Which photo of how many, as "3 of 14".
pub fn counter((position, count): (usize, usize)) -> String {
    tr!("{n} of {count}", n = position + 1, count = count)
}

/// The name of the file and a line under it, both in the middle of what is
/// left of the row; `spoken` for screen readers, the path on hover.
fn title(ui: &mut egui::Ui, name: &str, below: &str, spoken: &str, file: &MediaFile) {
    let p = crate::theme::palette(ui);
    let width = ui.available_width();
    let line = |text: &str, font: egui::FontId, color: egui::Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let name = line(name, crate::theme::weight(crate::theme::SEMIBOLD, 14.0), p.text);
    let below = line(below, egui::FontId::proportional(12.0), p.text_soft);
    let height = name.size().y + 1.0 + below.size().y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let top = rect.center().y - height / 2.0;
    ui.painter().galley(egui::pos2(rect.center().x - name.size().x / 2.0, top), name.clone(), p.text);
    let at = egui::pos2(rect.center().x - below.size().x / 2.0, top + name.size().y + 1.0);
    ui.painter().galley(at, below, p.text_soft);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, spoken));
    response.on_hover_text(file.path.display().to_string());
}

/// A tile of the Basic tab: its icon in a square, the words under it.
fn tile(ui: &mut egui::Ui, icon: char, label: &str, width: f32) -> egui::Response {
    let p = crate::theme::palette(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 78.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hovered = response.hovered();
    let painter = ui.painter();
    let fill = if hovered { p.hover } else { p.field };
    painter.rect(rect, 10.0, fill, egui::Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
    let mark = egui::Rect::from_min_size(rect.min + egui::vec2(12.0, 12.0), egui::vec2(30.0, 30.0));
    painter.rect_filled(mark, 8.0, if hovered { p.picked } else { p.hover });
    icons::paint(painter, mark.center(), icon, 17.0, p.accent);
    let font = crate::theme::weight(crate::theme::MEDIUM, 13.0);
    let words = painter.layout(label.to_owned(), font, p.text, rect.width() - 24.0);
    painter.galley(egui::pos2(rect.left() + 12.0, mark.bottom() + 10.0), words, p.text);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An effect in the Effects tab: the photo with it, `width` square, and its
/// name under it.
fn effect_tile(ui: &mut egui::Ui, preview: Option<&egui::TextureHandle>, label: &str, width: f32) -> egui::Response {
    let p = crate::theme::palette(ui);
    let font = egui::FontId::proportional(12.0);
    let words = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), p.text_soft);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, width + 6.0 + words.size().y), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hovered = response.hovered();
    let square = egui::Rect::from_min_size(rect.min, egui::vec2(width, width));
    match preview {
        Some(texture) => {
            egui::Image::from_texture(texture).corner_radius(8).paint_at(ui, square);
        }
        None => {
            ui.painter().rect_filled(square, 8.0, p.field);
        }
    }
    if hovered {
        ui.painter().rect_stroke(
            square.expand(3.0),
            10.0,
            egui::Stroke::new(2.0, p.float_line),
            egui::StrokeKind::Middle,
        );
    }
    // Long names end in "…", whole on hover.
    let mut job =
        egui::text::LayoutJob::simple_singleline(label.to_owned(), font, if hovered { p.text } else { p.text_soft });
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let words = ui.fonts_mut(|f| f.layout_job(job));
    let cut = words.elided;
    ui.painter().galley(egui::pos2(rect.left(), square.bottom() + 6.0), words, p.text_soft);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if cut { response.on_hover_text(label) } else { response }
}

/// What an edit is called on its chip.
fn edit_name(id: &str) -> String {
    let name = match id {
        "crop64" => tr!("Crop"),
        "tilt" => tr!("Straighten"),
        "redeye" | adjust::RED_EYE => tr!("Red Eye"),
        "enhance" => tr!("I'm Feeling Lucky"),
        "autolight" | "autocontrast" => tr!("Auto Contrast"),
        "autocolor" => tr!("Auto Color"),
        "finetune" | "finetune2" | "fill" => tr!("Tuning"),
        "unsharp" => tr!("Sharpen"),
        "sat" => tr!("Saturation"),
        _ => effects::spec(id).map_or(id, |spec| crate::i18n::tr(spec.label)),
    };
    name.to_owned()
}

/// Save and Save a Copy, side by side, and what they do; greyed out with
/// nothing to save.
fn save_buttons(ui: &mut egui::Ui, edited: bool) -> Option<ViewerAction> {
    let p = crate::theme::palette(ui);
    let mut action = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let size = egui::vec2((ui.available_width() - 8.0) / 2.0, 38.0);
        let font = crate::theme::weight(crate::theme::SEMIBOLD, 13.0);
        let save = egui::Button::new(egui::RichText::new(tr!("Save")).font(font).color(p.on_accent))
            .fill(p.accent)
            .corner_radius(9)
            .min_size(size);
        if ui
            .add_enabled(edited, save)
            .on_hover_text(tr!("Write the edits into the file; the original is kept"))
            .clicked()
        {
            action = Some(ViewerAction::Save);
        }
        let copy = egui::Button::new(tr!("Save a Copy"))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::new(1.0, p.float_line))
            .corner_radius(9)
            .min_size(size);
        if ui
            .add_enabled(edited, copy)
            .on_hover_text(tr!("A new file next to this one; this one stays as it is"))
            .clicked()
        {
            action = Some(ViewerAction::SaveCopy);
        }
    });
    ui.add_space(6.0);
    let note = tr!("Until you press Save, the file does not change: the edits live in .picasa.ini.");
    ui.label(egui::RichText::new(note).size(12.0).color(p.text_faint));
    action
}
