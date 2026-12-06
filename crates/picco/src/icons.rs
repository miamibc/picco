//! Line icons from Lucide (lucide.dev, ISC license), drawn as letters of a
//! small font built into Picco (assets/fonts/lucide.ttf), so they take the
//! text colour and stay sharp at any size.
//!
//! Each icon is a line `pub const NAME: char = '\u{…}'; // lucide-name`;
//! `make fonts` keeps the code points right and puts only these icons into
//! the font. To add one, add its line (any code point) and run `make fonts`.

use eframe::egui;

/// The font family the icons are in.
pub const FAMILY: &str = "icons";

// The icons of the whole design; screens still to come take up the rest.
#[allow(dead_code)]
#[rustfmt::skip]
mod list {
pub const ALBUM: char = '\u{E05E}'; // book
pub const ADD_TO_ALBUM: char = '\u{E3F3}'; // book-plus
pub const ARROW_LEFT: char = '\u{E048}'; // arrow-left
pub const CALENDAR: char = '\u{E063}'; // calendar
pub const CHECK: char = '\u{E06C}'; // check
pub const CHEVRON_DOWN: char = '\u{E06D}'; // chevron-down
pub const CHEVRON_LEFT: char = '\u{E06E}'; // chevron-left
pub const CHEVRON_RIGHT: char = '\u{E06F}'; // chevron-right
pub const CLOCK: char = '\u{E087}'; // clock
pub const COLLAGE: char = '\u{E1C1}'; // layout-dashboard
pub const COMPARE: char = '\u{E098}'; // columns-2
pub const CONTRAST: char = '\u{E09D}'; // contrast
pub const COPY: char = '\u{E09E}'; // copy
pub const CROP: char = '\u{E0AB}'; // crop
pub const EDIT: char = '\u{E29A}'; // sliders-horizontal
pub const EXPORT: char = '\u{E155}'; // share
pub const EXTERNAL: char = '\u{E0B9}'; // external-link
pub const EYE: char = '\u{E0BA}'; // eye
pub const FOLDER: char = '\u{E0D7}'; // folder
pub const FOLDER_OPEN: char = '\u{E247}'; // folder-open
pub const FULL_SCREEN: char = '\u{E112}'; // maximize
pub const GRID: char = '\u{E0FF}'; // layout-grid
pub const HELP: char = '\u{E082}'; // circle-help
pub const HIDDEN: char = '\u{E0BB}'; // eye-off
pub const IMAGE: char = '\u{E0F6}'; // image
pub const IMAGES: char = '\u{E5C4}'; // images
pub const INFO: char = '\u{E0F9}'; // info
pub const LIST_FILTER: char = '\u{E460}'; // list-filter
pub const LUCKY: char = '\u{E357}'; // wand-sparkles
pub const MAP_PIN: char = '\u{E111}'; // map-pin
pub const MENU: char = '\u{E115}'; // menu
pub const MORE: char = '\u{E0B6}'; // ellipsis
pub const MOVIE: char = '\u{E0D0}'; // film
pub const PALETTE: char = '\u{E1DD}'; // palette
pub const PAUSE: char = '\u{E12E}'; // pause
pub const PENCIL: char = '\u{E1F9}'; // pencil
pub const PLAY: char = '\u{E13C}'; // play
pub const PLUS: char = '\u{E13D}'; // plus
pub const REDO: char = '\u{E2A0}'; // redo-2
pub const REFRESH: char = '\u{E145}'; // refresh-cw
pub const ROTATE_LEFT: char = '\u{E148}'; // rotate-ccw
pub const ROTATE_RIGHT: char = '\u{E149}'; // rotate-cw
pub const SEARCH: char = '\u{E151}'; // search
pub const SETTINGS: char = '\u{E154}'; // settings
pub const SQUARE: char = '\u{E167}'; // square
pub const STAR: char = '\u{E176}'; // star
pub const STRAIGHTEN: char = '\u{E14B}'; // ruler
pub const TAG: char = '\u{E17F}'; // tag
pub const TRASH: char = '\u{E18E}'; // trash-2
pub const TRAY: char = '\u{E0F7}'; // inbox
pub const UNDO: char = '\u{E2A1}'; // undo-2
pub const VIDEO: char = '\u{E1A5}'; // video
pub const X: char = '\u{E1B2}'; // x
}

pub use list::*;

/// How big icons are next to body text, as in the design.
pub const SIZE: f32 = 16.0;

/// The icon font at `size` points.
pub fn font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(FAMILY.into()))
}

/// Paints an icon centred on `at`.
pub fn paint(painter: &egui::Painter, at: egui::Pos2, ch: char, size: f32, color: egui::Color32) {
    painter.text(at, egui::Align2::CENTER_CENTER, ch, font(size), color);
}

/// An icon as one part of a button or label, in the colour of its text. It
/// is drawn, not written, so a screen reader reads only the words beside it.
pub fn atom<'a>(ch: char) -> egui::Atom<'a> {
    egui::Atom::paint(egui::Vec2::splat(SIZE), move |ui, args| {
        paint(ui.painter(), args.rect.center(), ch, SIZE, args.fallback_text_color);
    })
}

/// Like [`atom`], in a colour of its own.
pub fn atom_in<'a>(ch: char, color: egui::Color32) -> egui::Atom<'a> {
    egui::Atom::paint(egui::Vec2::splat(SIZE), move |ui, args| paint(ui.painter(), args.rect.center(), ch, SIZE, color))
}

/// Gives a button with no words a name: its tooltip, and what a screen
/// reader says.
pub fn named(response: egui::Response, name: &str) -> egui::Response {
    let enabled = response.enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    response.on_hover_text(name)
}

/// A button showing only an icon, named `name` (see [`named`]).
pub fn button(ui: &mut egui::Ui, ch: char, name: &str) -> egui::Response {
    named(ui.add(egui::Button::new(atom(ch))), name)
}

/// A toggle showing only an icon, named `name` (see [`named`]).
pub fn toggle(ui: &mut egui::Ui, on: &mut bool, ch: char, name: &str) -> egui::Response {
    let response = ui.toggle_value(on, atom(ch));
    let (enabled, selected) = (response.enabled(), *on);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, name));
    response.on_hover_text(name)
}
