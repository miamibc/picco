//! What Picco knows of a photo, as JSON, for scripts and AI agents.

use picco_core::library::{Folder, MediaFile};
use picco_core::media::MediaKind;
use picco_core::photos::AlbumNames;
use picco_core::{exif, metadata, xmp};
use serde_json::{Map, Value, json};
use std::path::Path;

/// JSON holds only text: what is no text in a path is replaced.
pub fn path(path: &Path) -> Value {
    path.to_string_lossy().into()
}

/// `2011:11:05 10:11:12` as `2011-11-05 10:11:12`.
fn date(text: &str) -> String {
    text.replacen(':', "-", 2)
}

/// What the scan of the library knows; fields without a value are left out.
pub fn brief(folder: &Folder, file: &MediaFile, albums: &AlbumNames) -> Value {
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| {
        let empty = match &value {
            Value::Null | Value::Bool(false) => true,
            Value::String(text) => text.is_empty(),
            Value::Array(list) => list.is_empty(),
            _ => false,
        };
        if !empty {
            out.insert(key.to_owned(), value);
        }
    };
    let meta = &file.meta;
    put("path", path(&file.path));
    put("folder", folder.name.as_str().into());
    put("video", (file.kind == MediaKind::Video).into());
    put("date", date(&file.sort_date()).into());
    put("bytes", file.size.into());
    put("caption", meta.caption.clone().into());
    put("tags", meta.keywords.clone().into());
    put("star", meta.star.into());
    put("hidden", meta.hidden.into());
    put("albums", albums.of_photo(file).collect::<Vec<_>>().into());
    put("place", file.gps.and_then(|(lat, lon)| picco_core::geo::place_name(lat, lon)).into());
    put("gps", file.gps.map(|(lat, lon)| vec![lat, lon]).into());
    let turned = u16::from(meta.rotate % 4) * 90;
    put("rotate", (turned > 0).then_some(turned).into());
    let edits: Vec<&str> = meta.filters.0.iter().filter(|f| f.enabled()).map(|f| f.id.as_str()).collect();
    put("edits", edits.into());
    Value::Object(out)
}

/// The same with what only the file itself tells: its size in pixels and the
/// camera; `all` adds every field of its metadata.
pub fn full(folder: &Folder, file: &MediaFile, albums: &AlbumNames, all: bool) -> Value {
    let mut out = brief(folder, file, albums);
    if file.kind == MediaKind::Photo
        && let Ok((width, height)) = picco_core::image::image_dimensions(&file.path)
    {
        out["width"] = width.into();
        out["height"] = height.into();
    }
    let exif = exif::read(&file.path).unwrap_or_default();
    let camera: Map<String, Value> = exif.fields.iter().map(|(k, v)| (k.to_string(), v.as_str().into())).collect();
    if !camera.is_empty() {
        out["camera"] = camera.into();
    }
    if all {
        let mut sections = Map::new();
        let others = metadata::read(&file.path, file.kind);
        let known = [("EXIF", exif.all), ("XMP", xmp::read(&file.path))];
        for (title, rows) in known.into_iter().chain(others).filter(|(_, rows)| !rows.is_empty()) {
            // A list: names may repeat.
            sections.insert(title.into(), rows.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>().into());
        }
        out["metadata"] = sections.into();
    }
    out
}

/// A record for people: a line for each field.
pub fn as_text(record: &Value) -> String {
    let word = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    let mut out = String::new();
    let mut line = |indent: &str, key: &str, value: &str| out += &format!("{indent}{key}: {value}\n");
    for (key, value) in record.as_object().into_iter().flatten() {
        match value {
            Value::Bool(true) => line("", key, "yes"),
            Value::Array(list) => line("", key, &list.iter().map(word).collect::<Vec<_>>().join(", ")),
            Value::Object(fields) => {
                line("", key, "");
                for (name, value) in fields {
                    match value.as_array() {
                        None => line("  ", name, &word(value)),
                        Some(rows) => {
                            line("  ", name, "");
                            for row in rows {
                                line("    ", &word(&row[0]), &word(&row[1]));
                            }
                        }
                    }
                }
            }
            value => line("", key, &word(value)),
        }
    }
    out.replace(": \n", ":\n")
}
