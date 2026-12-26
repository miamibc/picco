//! Writing edited photos: export to a folder, save a copy, save in place with
//! a backup in `.picasaoriginals`, and revert to that backup — Picasa's model.

use crate::exif;
use crate::ini::{self, PicasaIni};
use crate::library::{Folder, MediaFile};
use crate::media::MediaKind;
use crate::meta::PhotoMeta;
use crate::render;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat};
use std::io;
use std::path::{Path, PathBuf};

/// Where Picasa keeps originals of photos saved with edits.
pub const ORIGINALS_DIR: &str = ".picasaoriginals";

/// Where Picasa 2 kept them.
const OLD_ORIGINALS_DIR: &str = "Originals";

/// JPEG quality, by the names Picasa has for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// What the original JPEG was saved with.
    #[default]
    Automatic,
    /// Good balance of quality and size.
    Normal,
    /// Very large files, fine detail stays.
    Maximum,
    /// The smallest files.
    Minimum,
    /// 1..=100.
    Custom(u8),
}

impl Quality {
    /// The key it goes by in the settings and on the command line.
    pub fn key(self) -> String {
        match self {
            Self::Automatic => "auto".into(),
            Self::Normal => "normal".into(),
            Self::Maximum => "maximum".into(),
            Self::Minimum => "minimum".into(),
            Self::Custom(q) => q.to_string(),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "auto" => Self::Automatic,
            "normal" => Self::Normal,
            "maximum" => Self::Maximum,
            "minimum" => Self::Minimum,
            number => Self::Custom(number.parse().ok().filter(|q| (1..=100).contains(q))?),
        })
    }

    /// The JPEG quality for a photo from the file `source`.
    fn jpeg(self, source: &[u8]) -> u8 {
        match self {
            // Never so low that saving a second time shows.
            Self::Automatic => jpeg_quality(source).map_or(92, |q| q.clamp(75, 97)),
            Self::Normal => 85,
            Self::Maximum => 98,
            Self::Minimum => 65,
            Self::Custom(q) => q.clamp(1, 100),
        }
    }

    /// x264's scale: the lower, the better.
    fn crf(self) -> u8 {
        match self {
            Self::Automatic => 20,
            Self::Normal => 23,
            Self::Maximum => 17,
            Self::Minimum => 28,
            Self::Custom(q) => (40 - q.clamp(1, 100) as i32 / 4) as u8,
        }
    }
}

/// What becomes of videos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Videos {
    /// The file as it is.
    #[default]
    Copy,
    /// A picture of the first frame.
    FirstFrame,
    /// Encoded anew as MP4 (H.264), cut at the trim points.
    Mp4,
}

impl Videos {
    pub fn key(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::FirstFrame => "frame",
            Self::Mp4 => "mp4",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Copy, Self::FirstFrame, Self::Mp4].into_iter().find(|v| v.key() == key)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExportOptions {
    /// Longest side in pixels; `None` keeps the original size.
    pub max_side: Option<u32>,
    pub quality: Quality,
    /// Text stamped on the photos.
    pub watermark: Option<String>,
    /// Numbers before the file names, to keep the order.
    pub numbers: bool,
    pub videos: Videos,
}

/// Whether a file has edits that saving would bake into its pixels.
pub fn has_edits(meta: &PhotoMeta) -> bool {
    !meta.rotate.is_multiple_of(4)
        || meta.filters.0.iter().any(|f| {
            f.enabled() && !crate::adjust::is_baked(&f.id) && !matches!(f.id.as_str(), "moviestart" | "movieend")
        })
}

/// Renders the photo with its edits at full size.
pub fn render_full(file: &MediaFile) -> io::Result<DynamicImage> {
    let img = render::decode(&file.path, file.kind, &file.meta)?;
    Ok(render::apply_edits(img, &file.meta))
}

/// Exports a photo with its edits as a JPEG into `dir`, never overwriting an
/// existing file. `place` is the photo's number, from 1, and how many there
/// are in all. Returns the written path.
pub fn export(file: &MediaFile, dir: &Path, options: &ExportOptions, place: (usize, usize)) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let number = if options.numbers {
        format!("{:0width$}-", place.0, width = place.1.to_string().len())
    } else {
        String::new()
    };
    let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "photo".into());
    match (file.kind, options.videos) {
        (MediaKind::Video, Videos::Copy) => {
            let target = free_name(dir, &format!("{number}{}", file.name()));
            std::fs::copy(&file.path, &target)?;
            return Ok(target);
        }
        (MediaKind::Video, Videos::Mp4) => {
            let target = free_name(dir, &format!("{number}{stem}.mp4"));
            return encode_video(file, &target, options).map(|()| target);
        }
        _ => {}
    }
    let target = free_name(dir, &format!("{number}{stem}.jpg"));
    let mut img = render_full(file)?;
    if let Some(side) = options.max_side
        && img.width().max(img.height()) > side
    {
        img = img.resize(side, side, image::imageops::FilterType::Lanczos3);
    }
    if let Some(text) = options.watermark.as_deref().filter(|t| !t.trim().is_empty()) {
        let mut stamped = img.into_rgba8();
        crate::collage::watermark(&mut stamped, text);
        img = stamped.into();
    }
    // Only a photo from the file itself is as good as the file.
    let source = if file.kind == MediaKind::Photo { head(&file.path) } else { Vec::new() };
    write_jpeg(&img, &file.path, &target, options.quality.jpeg(&source))?;
    Ok(target)
}

/// The start of a file, with the headers of a JPEG in it.
fn head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut data = Vec::new();
    let _ = std::fs::File::open(path).and_then(|f| f.take(1 << 20).read_to_end(&mut data));
    data
}

/// The quality a JPEG was saved with, on the usual scale, judged by its
/// brightness table against the one in the standard.
fn jpeg_quality(jpeg: &[u8]) -> Option<u8> {
    /// The sum of the standard's table, which is quality 50.
    const STANDARD: f32 = 3688.0;
    let mut at = 2;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    loop {
        let &[0xff, marker, hi, lo] = jpeg.get(at..at + 4)? else { return None };
        let length = u16::from_be_bytes([hi, lo]) as usize;
        let segment = jpeg.get(at + 4..at + 2 + length.max(2))?;
        match marker {
            0xdb => {
                let (&kind, table) = segment.split_first()?;
                let sum: f32 = match kind {
                    0x00 => table.get(..64)?.iter().map(|&q| q as f32).sum(),
                    0x10 => table.get(..128)?.chunks(2).map(|q| u16::from_be_bytes([q[0], q[1]]) as f32).sum(),
                    _ => return None,
                };
                let scale = sum / STANDARD * 100.0;
                let quality = if scale <= 100.0 { (200.0 - scale) / 2.0 } else { 5000.0 / scale };
                return Some(quality.round().clamp(1.0, 100.0) as u8);
            }
            0xda => return None,
            _ => at += 2 + length,
        }
    }
}

/// Encodes a video as MP4 (H.264) at `target`: cut at its trim points, turned
/// as the photo is, no bigger than asked.
fn encode_video(file: &MediaFile, target: &Path, options: &ExportOptions) -> io::Result<()> {
    let ffmpeg = crate::video::ffmpeg().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "ffmpeg not found"))?;
    let start = file.meta.video_start().unwrap_or_default();
    let mut command = crate::video::hidden(ffmpeg);
    command.args(["-v", "error", "-nostdin", "-n", "-ss"]).arg(format!("{:.3}", start.as_secs_f64()));
    command.arg("-i").arg(std::path::absolute(&file.path)?);
    if let Some(end) = file.meta.video_end().filter(|end| *end > start) {
        command.arg("-t").arg(format!("{:.3}", (end - start).as_secs_f64()));
    }
    let mut filters = match file.meta.rotate % 4 {
        1 => "transpose=clock,",
        2 => "hflip,vflip,",
        3 => "transpose=cclock,",
        _ => "",
    }
    .to_owned();
    // H.264 wants even sides.
    filters += &match options.max_side {
        Some(side) => format!(
            "scale=w='min({side},iw)':h='min({side},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
        ),
        None => "scale=w='trunc(iw/2)*2':h='trunc(ih/2)*2'".to_owned(),
    };
    filters += ",format=yuv420p";
    command.args(["-map", "0:v:0", "-map", "0:a:0?", "-vf", &filters]);
    command.args(["-c:v", "libx264", "-crf", &options.quality.crf().to_string(), "-c:a", "aac"]);
    command.args(["-movflags", "+faststart", "-f", "mp4"]).arg(std::path::absolute(target)?);
    let output = command.stdin(std::process::Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    // Half a video is worse than none.
    let _ = std::fs::remove_file(target);
    Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
}

/// Writes the edited photo next to the original as `name-1.jpg` (or the next
/// free number), like Picasa's "Save a Copy".
pub fn save_copy(file: &MediaFile) -> io::Result<PathBuf> {
    let dir = file.path.parent().unwrap_or(Path::new("."));
    let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let target = (1..).map(|n| dir.join(format!("{stem}-{n}.jpg"))).find(|p| !p.exists()).expect("a free name");
    write_jpeg(&render_full(file)?, &file.path, &target, 92)?;
    Ok(target)
}

/// Bakes the edits into the file itself. The untouched original moves to
/// `.picasaoriginals/` first (unless a backup already exists), and its edit
/// stack is remembered in that folder's `.picasa.ini` so [`revert`] can bring
/// both back. The photo's own edits are then cleared.
pub fn save_in_place(folder: &mut Folder, index: usize) -> io::Result<()> {
    let file = folder.files[index].clone();
    if file.kind == MediaKind::Video || !has_edits(&file.meta) {
        return Ok(());
    }
    let rendered = render_full(&file)?;
    let originals = originals_of(&folder.path, &file.name()).unwrap_or_else(|| folder.path.join(ORIGINALS_DIR));
    std::fs::create_dir_all(&originals)?;
    let backup = originals.join(file.name());
    let (backup_ini_path, mut backup_ini) = originals_ini(&originals);
    if !backup.exists() {
        std::fs::copy(&file.path, &backup)?;
    }
    // Remember the edits that are now baked in, on top of any saved earlier.
    let section = backup_ini.section_mut(&file.name());
    let mut previous = PhotoMeta::from_section(section);
    previous.filters.0.extend(file.meta.filters.0.iter().cloned());
    previous.rotate = (previous.rotate + file.meta.rotate) % 4;
    let edits = PhotoMeta { filters: previous.filters, rotate: previous.rotate, ..Default::default() };
    edits.write_to(section);
    backup_ini.save(&backup_ini_path)?;

    let format = ImageFormat::from_path(&file.path).unwrap_or(ImageFormat::Jpeg);
    let temp = file.path.with_extension("picco-saving");
    let written = if format == ImageFormat::Jpeg {
        write_jpeg(&rendered, &backup, &temp, 92)
    } else {
        rendered.save_with_format(&temp, format).map_err(io::Error::other)
    };
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    std::fs::rename(&temp, &file.path)?;
    let meta = &mut folder.files[index].meta;
    meta.filters.0.clear();
    meta.rotate = 0;
    folder.save_meta(index)
}

/// The folder in `folder` where the original of the photo `name` is kept:
/// `.picasaoriginals`, or `Originals`, as Picasa 2 had it. People name folders
/// of their own like that, so there the photo must be in Picasa's list, too.
fn originals_of(folder: &Path, name: &str) -> Option<PathBuf> {
    let hidden = folder.join(ORIGINALS_DIR);
    if hidden.join(name).is_file() {
        return Some(hidden);
    }
    let old = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .find(|entry| entry.file_name().eq_ignore_ascii_case(OLD_ORIGINALS_DIR) && entry.path().join(name).is_file())?;
    let (_, ini) = PicasaIni::load_for_folder(&old.path()).ok()??;
    ini.section(name).is_some().then(|| old.path())
}

/// The INI file of a folder of originals and what is in it.
fn originals_ini(originals: &Path) -> (PathBuf, PicasaIni) {
    let found = PicasaIni::load_for_folder(originals).ok().flatten();
    found.unwrap_or_else(|| (originals.join(ini::FILE_NAME), PicasaIni::default()))
}

/// Takes a photo off the list of originals, once its original is gone from
/// there; the folder goes with the last one.
fn forget_original(originals: &Path, name: &str) -> io::Result<()> {
    let (path, mut ini) = originals_ini(originals);
    ini.sections.retain(|s| s.name != name);
    if !ini.sections.is_empty() {
        return ini.save(&path);
    }
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir(originals);
    Ok(())
}

/// Takes the saved original along, with its edits, when a photo gets a new
/// name or folder. A photo without one is fine.
pub(crate) fn move_original(from: (&Path, &str), to: (&Path, &str)) -> io::Result<()> {
    let Some(originals) = originals_of(from.0, from.1) else { return Ok(()) };
    let target = to.0.join(originals.file_name().unwrap_or(ORIGINALS_DIR.as_ref()));
    std::fs::create_dir_all(&target)?;
    crate::fileops::move_path(&originals.join(from.1), &target.join(to.1))?;
    let (_, ini) = originals_ini(&originals);
    if let Some(mut section) = ini.section(from.1).cloned() {
        section.name = to.1.to_owned();
        let (path, mut ini) = originals_ini(&target);
        ini.sections.retain(|s| s.name != to.1);
        ini.sections.push(section);
        ini.save(&path)?;
    }
    forget_original(&originals, from.1)
}

/// Whether a saved original exists for this file.
pub fn has_backup(folder: &Folder, index: usize) -> bool {
    originals_of(&folder.path, &folder.files[index].name()).is_some()
}

/// Brings back the saved original, together with the edits that were baked
/// in, so they show again as editable.
pub fn revert(folder: &mut Folder, index: usize) -> io::Result<()> {
    let name = folder.files[index].name();
    let Some(originals) = originals_of(&folder.path, &name) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no saved original"));
    };
    let saved = originals_ini(&originals).1.section(&name).map(PhotoMeta::from_section).unwrap_or_default();
    std::fs::rename(originals.join(&name), &folder.files[index].path)?;
    forget_original(&originals, &name)?;
    let meta = &mut folder.files[index].meta;
    let mut restored = saved.filters;
    restored.0.append(&mut meta.filters.0);
    // Picasa's red-eye fix was in the pixels that are gone, and it did not
    // write down where the eyes are.
    restored.0.retain(|f| !crate::adjust::is_baked(&f.id));
    meta.filters = restored;
    meta.rotate = (saved.rotate + meta.rotate) % 4;
    folder.save_meta(index)
}

fn write_jpeg(img: &DynamicImage, exif_from: &Path, target: &Path, quality: u8) -> io::Result<()> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(1, 100))
        .encode_image(&DynamicImage::ImageRgb8(img.to_rgb8()))
        .map_err(io::Error::other)?;
    let source = std::fs::read(exif_from).unwrap_or_default();
    if let Some(mut segment) = exif::exif_segment(&source) {
        exif::normalize(&mut segment);
        jpeg = exif::insert(&jpeg, &segment);
    }
    std::fs::write(target, jpeg)
}

fn free_name(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_owned(), format!(".{e}")),
        None => (name.to_owned(), String::new()),
    };
    (1..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).expect("a free name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::FilterStack;
    use crate::library;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("picco-test-export-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A 40x20 JPEG whose EXIF says "rotate 90° clockwise to view".
    fn camera_jpeg(path: &Path) {
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(40, 20, image::Rgb([200, 30, 30]))
            .write_to(&mut std::io::Cursor::new(&mut jpeg), ImageFormat::Jpeg)
            .unwrap();
        std::fs::write(path, exif::insert(&jpeg, &exif::tests::sample_segment(6))).unwrap();
    }

    #[test]
    fn export_bakes_edits_keeps_exif_and_resizes() {
        let dir = temp_dir("export");
        camera_jpeg(&dir.join("cam.jpg"));
        let mut folders = library::scan(&dir);
        let file = &mut folders[0].files[0];
        file.meta.filters = FilterStack::parse("bw=1;");
        let options = ExportOptions { max_side: Some(10), quality: Quality::Custom(90), ..Default::default() };
        let out = export(file, &dir.join("out"), &options, (1, 1)).unwrap();
        let img = image::open(&out).unwrap();
        // EXIF 6 made it 20x40 upright; then it was scaled to fit 10.
        assert_eq!((img.width(), img.height()), (5, 10));
        let p = img.to_rgb8().get_pixel(2, 5).0;
        assert!(p[0].abs_diff(p[1]) < 12, "B&W baked in: {p:?}");
        let bytes = std::fs::read(&out).unwrap();
        let segment = exif::exif_segment(&bytes).expect("EXIF kept");
        assert!(segment.windows(5).any(|w| w == b"Snap\0"));
        // Viewers must not rotate the already upright pixels again.
        let reopened = render::decode(&out, MediaKind::Photo, &PhotoMeta::default()).unwrap();
        assert_eq!((reopened.width(), reopened.height()), (5, 10));
        // A second export does not overwrite the first.
        let again = export(file, &dir.join("out"), &ExportOptions::default(), (1, 1)).unwrap();
        assert_eq!(again.file_name().unwrap(), "cam (1).jpg");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tells_the_quality_a_jpeg_was_saved_with() {
        let img = image::RgbImage::from_fn(16, 16, |x, y| image::Rgb([(x * 16) as u8, (y * 16) as u8, 90]));
        for quality in [40, 75, 85, 92, 98] {
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&img).unwrap();
            let told = jpeg_quality(&jpeg).unwrap();
            assert!(told.abs_diff(quality) <= 1, "{quality}: {told}");
        }
        assert_eq!(jpeg_quality(b"\x89PNG"), None);
        for quality in ["auto", "normal", "maximum", "minimum", "70"] {
            assert_eq!(Quality::from_key(quality).unwrap().key(), quality);
        }
        assert_eq!(Quality::from_key("0"), None);
    }

    #[test]
    fn numbers_and_stamps_photos() {
        let dir = temp_dir("stamp");
        image::RgbImage::from_pixel(300, 200, image::Rgb([90, 90, 90])).save(dir.join("a.png")).unwrap();
        let folders = library::scan(&dir);
        let options = ExportOptions { numbers: true, watermark: Some("© Пикко".into()), ..Default::default() };
        let out = export(&folders[0].files[0], &dir.join("out"), &options, (3, 12)).unwrap();
        assert_eq!(out.file_name().unwrap(), "03-a.jpg");
        let img = image::open(&out).unwrap().to_rgb8();
        let bright = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
            y.flat_map(|y| x.clone().map(move |x| (x, y))).filter(|&(x, y)| img.get_pixel(x, y).0[0] > 140).count()
        };
        assert!(bright(200..300, 180..200) > 20, "the text is in the corner");
        assert_eq!(bright(0..200, 0..170), 0, "and nowhere else");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reverts_to_an_original_kept_by_picasa_2() {
        let dir = temp_dir("originals");
        let old = dir.join("Originals");
        std::fs::create_dir_all(&old).unwrap();
        for name in ["a.jpg", "b.jpg", "mine.jpg"] {
            camera_jpeg(&dir.join(name));
            std::fs::write(old.join(name), name).unwrap();
        }
        let ini = "[a.jpg]\r\nfilters=redeye=1;fill=1,0.4;\r\n[b.jpg]\r\nfilters=redeye=1;bw=1;\r\n";
        std::fs::write(dir.join("Picasa.ini"), ini).unwrap();
        let ini = "[a.jpg]\r\nfilters=unsharp=1;redeye=1;\r\nwidth=40\r\n[b.jpg]\r\nfilters=redeye=1;\r\n";
        std::fs::write(old.join("Picasa.ini"), ini).unwrap();
        let mut folder = library::scan(&dir).remove(0);
        // A copy Picasa knows nothing of is somebody's own.
        assert!(has_backup(&folder, 0) && has_backup(&folder, 1) && !has_backup(&folder, 2));

        revert(&mut folder, 0).unwrap();
        assert_eq!(std::fs::read(dir.join("a.jpg")).unwrap(), b"a.jpg");
        assert_eq!(folder.files[0].meta.filters.to_string(), "unsharp=1;fill=1,0.4;", "the eyes are red again");

        // A new name takes the original along; saving once more keeps it.
        crate::fileops::rename(&mut folder, 1, "c.jpg").unwrap();
        save_in_place(&mut folder, 1).unwrap();
        assert!(!dir.join(ORIGINALS_DIR).exists());
        revert(&mut folder, 1).unwrap();
        assert_eq!(std::fs::read(dir.join("c.jpg")).unwrap(), b"b.jpg");
        assert_eq!(folder.files[1].meta.filters.to_string(), "bw=1;");
        assert!(old.join("mine.jpg").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Needs ffmpeg, as the tests of videos do.
    #[test]
    fn encodes_a_trimmed_and_turned_video() {
        let Some(ffmpeg) = crate::video::ffmpeg() else { return };
        let dir = temp_dir("mp4");
        let made = crate::video::hidden(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=s=160x90:r=10:d=4", "-c:v", "mjpeg"])
            .arg(dir.join("clip.avi"))
            .status()
            .unwrap();
        assert!(made.success());
        let mut file = library::scan(&dir)[0].files[0].clone();
        // From the first second to the third, in units of 100 ns.
        file.meta.filters = FilterStack::parse("moviestart=989680;movieend=1c9c380;");
        file.meta.rotate = 1;
        let options = ExportOptions { max_side: Some(80), videos: Videos::Mp4, ..Default::default() };
        let out = export(&file, &dir.join("out"), &options, (1, 1)).unwrap();
        assert_eq!(out.file_name().unwrap(), "clip.mp4");
        let info = crate::video::probe(&out).unwrap();
        assert!((info.duration.as_secs_f32() - 2.0).abs() < 0.15, "{info:?}");
        assert!(info.height == 80 && info.width < 50, "{info:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_backs_up_and_revert_restores() {
        let dir = temp_dir("save");
        camera_jpeg(&dir.join("cam.jpg"));
        let original = std::fs::read(dir.join("cam.jpg")).unwrap();
        let mut folders = library::scan(&dir);
        let folder = &mut folders[0];
        folder.files[0].meta.filters = FilterStack::parse("bw=1;");
        folder.files[0].meta.rotate = 1;
        folder.save_meta(0).unwrap();

        save_in_place(folder, 0).unwrap();
        assert_eq!(std::fs::read(dir.join(".picasaoriginals/cam.jpg")).unwrap(), original);
        let backup_ini = std::fs::read_to_string(dir.join(".picasaoriginals/.picasa.ini")).unwrap();
        assert!(backup_ini.contains("filters=bw=1;") && backup_ini.contains("rotate=rotate(1)"), "{backup_ini}");
        let saved = image::open(dir.join("cam.jpg")).unwrap();
        assert_eq!((saved.width(), saved.height()), (40, 20), "EXIF 6 plus a quarter turn = upside-down landscape");
        assert!(folder.files[0].meta.filters.is_empty() && folder.files[0].meta.rotate == 0);
        assert!(has_backup(folder, 0));

        revert(folder, 0).unwrap();
        assert_eq!(std::fs::read(dir.join("cam.jpg")).unwrap(), original);
        assert_eq!(folder.files[0].meta.filters.to_string(), "bw=1;");
        assert_eq!(folder.files[0].meta.rotate, 1);
        assert!(!dir.join(".picasaoriginals").exists(), "an empty backup folder is removed");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
