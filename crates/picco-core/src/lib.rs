//! Core of Picco: everything that does not need a window.
//!
//! Formats follow Picasa 3 so existing libraries keep their captions, stars and
//! edits. See `docs/research/picasa3/picasa3-analysis.md` for where each detail comes from.

pub mod adjust;
pub mod agree;
pub mod album_file;
pub mod collage;
pub mod colors;
pub mod config;
pub mod dates;
pub mod effects;
pub mod exif;
mod exif_tags;
pub mod export;
pub mod fileops;
pub mod filters;
pub mod folders;
pub mod geo;
pub mod ini;
pub mod library;
mod maker_deep;
mod maker_notes;
mod maker_tags;
mod maker_tags_more;
pub mod media;
pub mod meta;
pub mod metadata;
pub mod movie;
pub mod ops;
pub mod photos;
pub mod plugins;
pub mod raw;
pub mod rect64;
pub mod render;
pub mod thumbnail;
pub mod update;
pub mod video;
pub mod watch;
pub mod xmp;

/// Re-exported so the app uses the same `image` version as the core.
pub use image;
