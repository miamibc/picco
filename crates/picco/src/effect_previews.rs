//! Small square copies of the photo being edited, one per effect, for the
//! Effects tab. They are made in the background from a small copy with the
//! photo's own edits, and come in one by one.

use eframe::egui;
use picco_core::effects::{self, Group, Spec};
use picco_core::library::MediaFile;
use picco_core::render;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

/// The side of a preview, in pixels; the copy the effects start from is a
/// little bigger, so a crop in the edits still leaves enough.
const SIDE: u32 = 160;
const SOURCE_SIDE: u32 = 480;

/// A photo with its edits, as `path` and `rotate|filters`.
type Key = (PathBuf, String);

#[derive(Default)]
pub struct EffectPreviews {
    /// What the previews show, or are being made of.
    key: Option<Key>,
    textures: HashMap<&'static str, egui::TextureHandle>,
    job: Option<Receiver<(&'static str, egui::ColorImage)>>,
    /// Tells the job making previews of an older key to give up.
    stop: Arc<AtomicBool>,
}

/// The effects with a preview: Picasa's, then the Creative Kit's.
pub fn specs(group: Group) -> impl Iterator<Item = &'static Spec> {
    effects::SPECS.iter().filter(move |s| s.group == group && s.id != "ReanimatedEyeColor")
}

impl EffectPreviews {
    /// Starts making the previews of `file` with its edits, unless they are
    /// made or on their way, and takes in those done.
    pub fn update(&mut self, ctx: &egui::Context, file: &MediaFile) {
        let key: Key = (file.path.clone(), format!("{}|{}", file.meta.rotate, file.meta.filters));
        if self.key.as_ref() != Some(&key) {
            // Another photo's previews would only mislead; the same photo's
            // stay until the new ones replace them.
            if self.key.as_ref().is_none_or(|k| k.0 != key.0) {
                self.textures.clear();
            }
            self.stop.store(true, Ordering::Relaxed);
            self.stop = Arc::new(AtomicBool::new(false));
            self.job = Some(start(ctx, file, Arc::clone(&self.stop)));
            self.key = Some(key);
        }
        if let Some(rx) = &self.job {
            for (id, image) in rx.try_iter() {
                let texture = ctx.load_texture(format!("effect preview {id}"), image, egui::TextureOptions::LINEAR);
                self.textures.insert(id, texture);
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&egui::TextureHandle> {
        self.textures.get(id)
    }

    /// How many previews are on hand.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.textures.len()
    }
}

fn start(ctx: &egui::Context, file: &MediaFile, stop: Arc<AtomicBool>) -> Receiver<(&'static str, egui::ColorImage)> {
    let (tx, rx) = channel();
    let (path, kind, meta, ctx) = (file.path.clone(), file.kind, file.meta.clone(), ctx.clone());
    std::thread::spawn(move || {
        let Ok(img) = render::decode_quickly(&path, kind, &meta) else { return };
        let side = img.width().max(img.height()).max(1);
        let scale = (SOURCE_SIDE as f32 / side as f32).min(1.0);
        let edited = render::apply_edits_scaled(img.thumbnail(SOURCE_SIDE, SOURCE_SIDE), &meta, scale);
        // The middle square, SIDE wide.
        let short = edited.width().min(edited.height()).max(1);
        let square = edited.crop_imm((edited.width() - short) / 2, (edited.height() - short) / 2, short, short);
        let square = square.thumbnail(SIDE, SIDE);
        let scale = scale * square.width() as f32 / short as f32;
        for spec in specs(Group::Picasa).chain(specs(Group::Creative)) {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let filter = effects::to_filter(spec, &effects::defaults(spec));
            let picture = render::apply_filters(square.clone(), std::slice::from_ref(&filter), scale).to_rgba8();
            let size = [picture.width() as usize, picture.height() as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
            if tx.send((spec.id, image)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    rx
}
