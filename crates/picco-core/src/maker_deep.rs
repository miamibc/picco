//! What the camera makers' notes keep deeper than named entries: blocks laid
//! out differently in every model, and enciphered ones. Canon's Camera Info,
//! AF Info 2 and custom functions, Nikon's Lens Data and Shot Info, Sony's
//! shutter count; and Pentax's own entries. The places and names follow
//! ExifTool's tag tables.

use crate::exif::{Tiff, Value, exposure, trim_number};
use crate::maker_notes::Fields;
use std::collections::BTreeMap;

/// An entry's number, its name and what its values mean.
type Named<T> = (u32, &'static str, &'static [(T, &'static str)]);

/// Whether the model's name is one of `names`: ends with it (`$`), or has it
/// as whole words.
fn is_model(model: &str, names: &[&str]) -> bool {
    let model = model.trim().to_ascii_lowercase();
    names.iter().any(|name| {
        let name = name.to_ascii_lowercase();
        match name.strip_suffix('$') {
            Some(end) => model.ends_with(end),
            None => model
                .match_indices(&name)
                .any(|(at, _)| !model[at + name.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())),
        }
    })
}

/// The bytes of an entry, whatever type the camera gave it.
fn bytes(value: &Value) -> Option<&[u8]> {
    match value {
        Value::Bytes(b) => Some(b),
        _ => None,
    }
}

/// Text made of digits, dots and letters up to a zero, as versions are.
fn version(b: &[u8]) -> Option<String> {
    let text = b.split(|&c| c == 0).next()?;
    let fine = text.len() > 2
        && text[0].is_ascii_digit()
        && text.contains(&b'.')
        && text.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b' '));
    fine.then(|| String::from_utf8_lossy(text).trim().to_owned())
}

/// Degrees, metres and the like: only what a camera could have written.
fn within(v: f64, least: f64, most: f64) -> Option<f64> {
    (least..=most).contains(&v).then_some(v)
}

/// What Camera Info keeps, and how: `Big` numbers go high byte first,
/// whatever the file does.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Balance,
    BalanceByte,
    Far,
    File,
    File16,
    Firmware,
    Focal,
    FocalLittle,
    Folder,
    FolderPlain,
    Kelvin,
    KelvinBig,
    LensModel,
    Longest,
    LongestLittle,
    Near,
    Orientation,
    Shortest,
    ShortestLittle,
    Shutter,
    ShutterFrom0,
    Style,
    Temperature,
}

/// Canon's Camera Info of `model`.
pub(crate) fn canon_camera_info(value: &Value, model: &str, little: bool) -> Fields {
    let Some(data) = bytes(value) else { return Vec::new() };
    let Some((_, places)) = CAMERA_INFO.iter().find(|(names, _)| is_model(model, names)) else { return Vec::new() };
    // These wrote it only under some firmware: known by its first bytes.
    let head: &[u8] = match () {
        () if is_model(model, &["EOS R7$", "EOS R10$", "EOS R3$"]) => &[0xbb, 0xcc],
        () if is_model(model, &["EOS R100$"]) => &[0xbb, 0xbb],
        () => &[],
    };
    if !data.starts_with(head) {
        return Vec::new();
    }
    let (file, big) = (Tiff { data, little }, Tiff { data, little: false });
    let metres = |cm: u16| match cm {
        0 => None,
        0xffff => Some("Infinity".to_owned()),
        cm => Some(format!("{} m", trim_number(cm as f64 / 100.0))),
    };
    let mm = |v: Option<u16>| v.filter(|v| (1..=5000).contains(v)).map(|v| format!("{v} mm"));
    let balance = |v: u32| {
        let names = crate::maker_tags::table("CANON", 4)?.iter().find(|t| t.tag == 7)?.values;
        names.iter().find(|(n, _)| *n == i64::from(v)).map(|(_, name)| (*name).to_owned())
    };
    let kelvin = |v: Option<u16>| v.filter(|v| (1000..=20_000).contains(v)).map(|v| format!("{v} K"));
    let number = |at: usize| file.u32(at).filter(|n| (1..10_000_000).contains(n));
    places
        .iter()
        .filter_map(|&(place, at)| {
            let byte = data.get(at).copied();
            Some(match place {
                Place::Temperature => {
                    ("Camera Temperature", byte.filter(|&b| b != 0).map(|b| format!("{} °C", b as i32 - 128))?)
                }
                Place::Focal => ("Focal Length", mm(big.u16(at))?),
                Place::FocalLittle => ("Focal Length", mm(file.u16(at))?),
                Place::Shortest => ("Shortest Focal Length", mm(big.u16(at))?),
                Place::ShortestLittle => ("Shortest Focal Length", mm(file.u16(at))?),
                Place::Longest => ("Longest Focal Length", mm(big.u16(at))?),
                Place::LongestLittle => ("Longest Focal Length", mm(file.u16(at))?),
                Place::Far => ("Focus Distance Upper", metres(big.u16(at)?)?),
                Place::Near => ("Focus Distance Lower", metres(big.u16(at)?)?),
                Place::Orientation => (
                    "Camera Orientation",
                    (*["Horizontal", "Rotate 90 CW", "Rotate 270 CW"].get(byte? as usize)?).to_owned(),
                ),
                Place::Balance => ("White Balance", balance(file.u16(at)?.into())?),
                Place::BalanceByte => ("White Balance", balance(byte?.into())?),
                Place::Kelvin => ("Color Temperature", kelvin(file.u16(at))?),
                Place::KelvinBig => ("Color Temperature", kelvin(big.u16(at))?),
                Place::Style => ("Picture Style", canon_style(byte?)?.to_owned()),
                Place::Firmware => ("Firmware Version", version(data.get(at..at + 6)?)?),
                Place::LensModel => {
                    let text = data.get(at..at + 64)?.split(|&c| c == 0).next()?;
                    let fine = text.len() > 3 && text.iter().all(|c| c.is_ascii_graphic() || *c == b' ');
                    ("Lens Model", fine.then(|| String::from_utf8_lossy(text).trim().to_owned())?)
                }
                Place::File => ("File Index", (number(at)? + 1).to_string()),
                Place::File16 => ("File Index", (u32::from(file.u16(at)?) + 1).to_string()),
                Place::Folder => ("Directory Index", number(at)?.checked_sub(1).filter(|&n| n > 0)?.to_string()),
                Place::FolderPlain => ("Directory Index", number(at)?.to_string()),
                Place::Shutter => ("Shutter Count", number(at)?.to_string()),
                Place::ShutterFrom0 => ("Shutter Count", (number(at)? + 1).to_string()),
            })
        })
        .collect()
}

/// Canon's picture styles by code.
fn canon_style(code: u8) -> Option<&'static str> {
    Some(match code {
        0x01 | 0x81 => "Standard",
        0x02 | 0x82 => "Portrait",
        0x03 => "High Saturation",
        0x04 => "Adobe RGB",
        0x05 => "Low Saturation",
        0x21 => "User Defined 1",
        0x22 => "User Defined 2",
        0x23 => "User Defined 3",
        0x41 => "PC 1",
        0x42 => "PC 2",
        0x43 => "PC 3",
        0x83 => "Landscape",
        0x84 => "Neutral",
        0x85 => "Faithful",
        0x86 => "Monochrome",
        0x87 => "Auto",
        0x88 => "Fine Detail",
        _ => return None,
    })
}

/// Canon's AF Info 2: the focus area mode and which points were in focus.
/// The list begins with its size in bytes; the points' sizes and places
/// follow the counts, then the points in focus, a bit each.
pub(crate) fn canon_af_info(list: &[u32], model: &str) -> Fields {
    if list.first().is_none_or(|&size| size as usize != list.len() * 2) || list.len() < 8 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mode = match list[1] {
        0 => "Off (manual focus)",
        1 => "AF point expansion (surround)",
        2 => "Single-point AF",
        4 => "Auto",
        5 => "Face detect AF",
        6 => "Face + tracking",
        7 => "Zone AF",
        8 => "AF point expansion (4 points)",
        9 => "Spot AF",
        10 => "AF point expansion (8 points)",
        11 => "Flexizone multi (49 points)",
        12 => "Flexizone multi (9 points)",
        13 => "Flexizone single",
        14 => "Large zone AF",
        16 => "Large zone AF (vertical)",
        17 => "Large zone AF (horizontal)",
        19 => "Flexible zone AF 1",
        20 => "Flexible zone AF 2",
        21 => "Flexible zone AF 3",
        22 => "Whole area AF",
        _ => "",
    };
    out.push(("AF Area Mode", if mode.is_empty() { list[1].to_string() } else { mode.to_owned() }));
    let count = list[2] as usize;
    out.push(("AF Points", format!("{count}, {} usable", list[3])));
    out.push(("AF Image Size", format!("{} × {}", list[6], list[7])));
    let words = count.div_ceil(16);
    let bits = |from: usize| {
        let words = list.get(from..from + words)?;
        let on: Vec<String> =
            (0..count).filter(|i| words[i / 16] >> (i % 16) & 1 == 1).map(|i| i.to_string()).collect();
        Some(if on.is_empty() { "none".to_owned() } else { on.join(", ") })
    };
    let from = 8 + count * 4;
    if let Some(points) = bits(from) {
        out.push(("AF Points In Focus", points));
    }
    // EOS cameras go on with the points that were selected.
    if model.contains("EOS")
        && let Some(points) = bits(from + words)
    {
        out.push(("AF Points Selected", points));
    }
    out
}

/// Canon's custom functions of the older EOS cameras: after the size, a
/// number for each, its function in the high byte.
pub(crate) fn canon_custom(list: &[u32], model: &str) -> Fields {
    let Some((_, first, names)) = CUSTOM_1.iter().find(|(names, ..)| is_model(model, names)) else {
        return Vec::new();
    };
    list.iter()
        .skip(1)
        .filter_map(|&v| Some((*names.get((v >> 8).checked_sub(*first)? as usize)?, (v & 0xff).to_string())))
        .collect()
}

/// Canon's custom functions since the EOS-1D Mark III: groups of entries,
/// each a number, a count and that many values.
pub(crate) fn canon_custom_2(value: &Value, model: &str) -> Fields {
    let Value::Numbers(words) = value else { return Vec::new() };
    let mut out = Vec::new();
    let mut group = 2;
    for _ in 0..words.get(1).copied().unwrap_or(0).min(16) {
        let (Some(&length), Some(&count)) = (words.get(group + 1), words.get(group + 2)) else { break };
        let end = (group + 1).saturating_add(length as usize / 4).min(words.len());
        let mut at = group + 3;
        for _ in 0..count {
            let (Some(&tag), Some(&n)) = (words.get(at), words.get(at + 1)) else { break };
            let from = at + 2;
            let Some(values) = words.get(from..from.saturating_add(n as usize)).filter(|_| from + n as usize <= end)
            else {
                break;
            };
            at = from + n as usize;
            let Some((_, name, meanings)) = CUSTOM_2.iter().find(|(t, ..)| *t == tag) else { continue };
            let meant = match values {
                // The professional models count these steps their own way.
                [_] if tag == 0x0101 && model.contains("EOS-1D") => None,
                [one] => meanings.iter().find(|(v, _)| *v == *one as i32).map(|(_, m)| (*m).to_owned()),
                _ => None,
            };
            let plain = || values.iter().map(|&v| (v as i32).to_string()).collect::<Vec<_>>().join(", ");
            out.push((*name, meant.unwrap_or_else(plain)));
        }
        if end <= group + 1 {
            break;
        }
        group = end;
    }
    out
}

/// Nikon's cipher over `data` from byte 4 on: a running key off the serial
/// number and the shutter count.
fn nikon_decipher(data: &[u8], serial: u32, shots: u32) -> Vec<u8> {
    let ci = XLAT[0][(serial & 0xff) as usize];
    let key = shots.to_le_bytes().iter().fold(0, |a, b| a ^ b);
    let (mut cj, mut ck) = (XLAT[1][key as usize], 0x60u8);
    let mut out = data.to_vec();
    for byte in out.iter_mut().skip(4) {
        cj = cj.wrapping_add(ci.wrapping_mul(ck));
        ck = ck.wrapping_add(1);
        *byte ^= cj;
    }
    out
}

/// The key to Nikon's enciphered blocks: the serial number's digits (some
/// models wrote it otherwise, and use a fixed one) and the shutter count.
fn nikon_keys(tags: &BTreeMap<u32, Value>, model: &str) -> Option<(u32, u32)> {
    let shots = tags.get(&0x00a7)?.number(0)? as u32;
    let serial = match tags.get(&0x001d)? {
        Value::Text(text) => text.trim().to_owned(),
        Value::Bytes(b) => String::from_utf8_lossy(b).trim_matches(['\0', ' ']).to_owned(),
        _ => return None,
    };
    let digits = !serial.is_empty() && serial.bytes().all(|c| c.is_ascii_digit());
    let serial = match serial.parse::<u64>() {
        Ok(n) if digits => n as u32,
        _ if model.trim_end().ends_with(" D50") => 0x22,
        _ => 0x60,
    };
    Some((serial, shots))
}

/// Nikon's Lens Data.
pub(crate) fn nikon_lens_data(tags: &BTreeMap<u32, Value>, model: &str) -> Fields {
    let Some(raw) = tags.get(&0x0098).and_then(bytes).filter(|b| b.len() > 4) else { return Vec::new() };
    let mut out = vec![("Lens Data Version", String::from_utf8_lossy(&raw[..4]).into_owned())];
    let plain = matches!(&raw[..4], b"0100" | b"0101");
    let data = match nikon_keys(tags, model) {
        _ if plain => raw.to_vec(),
        Some((serial, shots)) => nikon_decipher(raw, serial, shots),
        None => return out,
    };
    // Where the lens's description starts, and what comes before it.
    let (lens, camera) = match &raw[..4] {
        b"0100" => (0x06, None),
        b"0101" | b"0201" | b"0202" | b"0203" => (0x0b, Some((0x04, 0x05, 0x08, 0x09, 0x0a))),
        b"0204" => (0x0c, Some((0x04, 0x05, 0x08, 0x0a, 0x0b))),
        // The same, one further, for lenses on the FTZ adapter.
        b"0800" | b"0801" | b"0802" if data.get(4..0x14).is_some_and(|b| b.iter().any(|&b| b != 0)) => {
            (0x0d, Some((0x04, 0x05, 0x09, 0x0b, 0x0c)))
        }
        b"0800" | b"0801" | b"0802" => {
            out.extend(nikon_z_lens(&data));
            return out;
        }
        // Nikon 1: the lens's name.
        b"0400" | b"0401" | b"0402" | b"0403" => {
            let at = match raw[3] {
                b'2' => 0x18b,
                b'3' => 0x2ac,
                _ => 0x18a,
            };
            if let Some(text) = data.get(at..at + 64).and_then(|b| b.split(|&c| c == 0).next())
                && text.len() > 3
                && text.iter().all(|c| c.is_ascii_graphic() || *c == b' ')
            {
                out.push(("Lens Model", String::from_utf8_lossy(text).trim().to_owned()));
            }
            return out;
        }
        _ => return out,
    };
    let at = |i: usize| data.get(i).copied().filter(|&b| b != 0).map(f64::from);
    let aperture = |i: usize| at(i).map(|v| format!("f/{:.1}", 2f64.powf(v / 24.0)));
    let focal = |i: usize| at(i).map(|v| format!("{:.1} mm", 5.0 * 2f64.powf(v / 24.0)));
    let mut add = |name, value: Option<String>| out.extend(value.map(|v| (name, v)));
    if let Some((pupil, af, position, distance, length)) = camera {
        add("Exit Pupil Position", at(pupil).map(|v| format!("{:.1} mm", 2048.0 / v)));
        add("AF Aperture", aperture(af));
        add("Focus Position", at(position).map(|v| format!("0x{:02X}", v as u8)));
        add("Focus Distance", at(distance).map(|v| format!("{:.2} m", 0.01 * 10f64.powf(v / 40.0))));
        add("Focal Length", focal(length));
    }
    add("Lens ID Number", at(lens).map(trim_number));
    add("Lens F-Stops", at(lens + 1).map(|v| format!("{:.2}", v / 12.0)));
    add("Shortest Focal Length", focal(lens + 2));
    add("Longest Focal Length", focal(lens + 3));
    add("Max Aperture At Shortest Focal", aperture(lens + 4));
    add("Max Aperture At Longest Focal", aperture(lens + 5));
    add("MCU Version", at(lens + 6).map(trim_number));
    if camera.is_some() {
        add("Effective Max Aperture", aperture(lens + 7));
    }
    out
}

/// A Z-mount lens in Lens Data, little-endian.
fn nikon_z_lens(data: &[u8]) -> Fields {
    let data = Tiff { data, little: true };
    let at = |i: usize| data.u16(i).filter(|&v| v != 0).map(f64::from);
    let aperture =
        |i: usize| at(i).and_then(|v| within(2f64.powf(v / 384.0 - 1.0), 0.5, 128.0)).map(|f| format!("f/{f:.1}"));
    let distance = |v: f64| within(2f64.powf((v - 80.0) / 12.0), 0.01, 10_000.0);
    [
        ("Lens ID", at(0x30).map(trim_number)),
        ("Max Aperture", aperture(0x36)),
        ("F-Number", aperture(0x38)),
        ("Focal Length", at(0x3c).map(|v| format!("{} mm", trim_number(v)))),
        // The distance is only the native lenses'.
        ("Focus Distance", at(0x30).and(at(0x4e)).and_then(distance).map(|m| format!("{m:.2} m"))),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect()
}

/// Nikon's Shot Info: the firmware, and how the camera was held.
pub(crate) fn nikon_shot_info(tags: &BTreeMap<u32, Value>, model: &str) -> Fields {
    let Some(raw) = tags.get(&0x0091).and_then(bytes).filter(|b| b.len() > 16) else { return Vec::new() };
    let kind = String::from_utf8_lossy(&raw[..4]).into_owned();
    if !kind.bytes().all(|c| c.is_ascii_digit()) {
        return Vec::new();
    }
    let mut out = vec![("Shot Info Version", kind.clone())];
    let number: u32 = kind.parse().unwrap_or(0);
    let Some((serial, shots)) = nikon_keys(tags, model).filter(|_| number >= 200) else { return out };
    let data = nikon_decipher(raw, serial, shots);
    let long = number >= 800 || number == 246;
    if let Some(firmware) = data.get(4..if long { 12 } else { 9 }).and_then(version) {
        out.push(("Firmware Version", firmware));
    }
    // Where the place of the camera's angles is written.
    let pointer = match number {
        233 | 805 | 806 => 0x84,
        238 | 239 | 242 | 243 => 0xa0,
        245 | 246 => 0x9c,
        800..=804 | 807..=811 => 0x88,
        _ => return out,
    };
    let data = Tiff { data: &data, little: true };
    let Some(at) = data.u32(pointer).map(|at| at as usize).filter(|&at| at > pointer) else { return out };
    for (i, name) in ["Roll Angle", "Pitch Angle", "Yaw Angle"].into_iter().enumerate() {
        let angle = data.u32(at.saturating_add(i * 4)).map(|v| v as f64 / 65536.0).and_then(|v| within(v, 0.0, 360.0));
        let Some(angle) = angle else { break };
        out.push((name, format!("{:.1}°", if angle > 180.0 { angle - 360.0 } else { angle })));
    }
    out
}

/// Sony's enciphered block 0x9050: how many times the shutter fired. The
/// cipher swaps bytes: b became b³ mod 249.
pub(crate) fn sony_shutter(value: &Value, model: &str) -> Fields {
    let Some(data) = bytes(value) else { return Vec::new() };
    let model = model.trim();
    let one_of = |names: &[&str]| {
        names.iter().any(|n| model.strip_prefix(n).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric())))
    };
    let at = if one_of(&["ILCE-6700", "ILCE-7CM2", "ILCE-7CR"]) {
        0x0a
    } else if one_of(&[
        "ILCE-6100",
        "ILCE-6100A",
        "ILCE-6300",
        "ILCE-6400",
        "ILCE-6400A",
        "ILCE-6500",
        "ILCE-6600",
        "ILCE-7C",
        "ILCE-7M3",
        "ILCE-7RM2",
        "ILCE-7RM3",
        "ILCE-7RM3A",
        "ILCE-7RM4",
        "ILCE-7RM4A",
        "ILCE-7SM2",
        "ILCE-9",
        "ILCE-9M2",
        "ILCA-99M2",
        "ZV-E10",
        "ILCE-1",
        "ILCE-7M4",
        "ILCE-7RM5",
        "ILCE-7SM3",
        "ILME-FX3",
    ]) {
        0x3a
    } else if one_of(&[
        "ILCA-68",
        "ILCA-77M2",
        "ILCE-3000",
        "ILCE-3500",
        "ILCE-5000",
        "ILCE-5100",
        "ILCE-6000",
        "ILCE-7",
        "ILCE-7M2",
        "ILCE-7R",
        "ILCE-7S",
        "ILCE-QX1",
        "NEX-3N",
        "NEX-5R",
        "NEX-5T",
        "NEX-6",
        "NEX-7",
        "NEX-F3",
        "NEX-VG20E",
        "NEX-VG30E",
        "NEX-VG900",
        "SLT-A37",
        "SLT-A57",
        "SLT-A58",
        "SLT-A65",
        "SLT-A65V",
        "SLT-A77",
        "SLT-A77V",
        "SLT-A99",
        "SLT-A99V",
    ]) {
        0x32
    } else {
        return Vec::new();
    };
    let Some(raw) = data.get(at..at + 3) else { return Vec::new() };
    let plain: Vec<u32> = raw
        .iter()
        .map(|&c| (0..249u32).find(|b| b * b * b % 249 == u32::from(c) && c < 249).unwrap_or(c.into()))
        .collect();
    let count = plain[0] | plain[1] << 8 | plain[2] << 16;
    if count == 0 { Vec::new() } else { vec![("Shutter Count", count.to_string())] }
}

/// A Sony lens as eight bytes tell it: focal lengths and apertures in
/// decimal digits, features around them.
pub(crate) fn sony_lens(b: &[u8]) -> Option<String> {
    let &[_, a, b1, c, d, e, f, _] = b else { return None };
    let digits = |b: u8| (b >> 4 < 10 && b & 15 < 10).then_some(u32::from(b >> 4) * 10 + u32::from(b & 15));
    let (short, long) = (digits(a)? * 100 + digits(b1)?, digits(c)? * 100 + digits(d)?);
    let (wide, tele) = (digits(e)? as f64 / 10.0, digits(f)? as f64 / 10.0);
    if short == 0 || wide == 0.0 {
        return None;
    }
    let range = if long == 0 || long == short { short.to_string() } else { format!("{short}–{long}") };
    let light = if tele == 0.0 || tele == wide {
        trim_number(wide)
    } else {
        format!("{}–{}", trim_number(wide), trim_number(tele))
    };
    Some(format!("{range} mm f/{light}"))
}

/// The name of an entry in Pentax's own notes.
pub(crate) fn pentax_name(tag: u32) -> Option<&'static str> {
    PENTAX.iter().find(|(t, ..)| *t == tag).map(|(_, name, _)| *name)
}

/// An entry of Pentax's own notes, read out.
pub(crate) fn pentax_value(tag: u32, value: &Value, model: &str) -> Option<String> {
    let first = value.number(0)?;
    let raw = bytes(value);
    let signed = |v: f64| if v == 0.0 { "0 EV".to_owned() } else { format!("{v:+.1} EV") };
    Some(match tag {
        0x0000 => join(value, "."),
        0x0002 | 0x0039 if value.count() == 2 => join(value, " × "),
        0x0006 => match raw? {
            &[a, b, month, day] => format!("{:04}:{month:02}:{day:02}", u16::from_be_bytes([a, b])),
            _ => return None,
        },
        0x0007 => match raw? {
            [h, m, s, ..] => format!("{h:02}:{m:02}:{s:02}"),
            _ => return None,
        },
        0x0012 if first > 0.0 => exposure(first * 1e-5),
        0x0013 => format!("f/{:.1}", first / 10.0),
        0x0016 | 0x0040 if value.count() == 1 => signed((first - 50.0) / 10.0),
        0x001b | 0x001c => format!("{:.3}", first / 256.0),
        // Some Optio cameras count in tenths, the others in hundredths.
        0x001d
            if is_model(
                model,
                &[
                    "Optio 30",
                    "Optio 33WR",
                    "Optio 43WR",
                    "Optio 450",
                    "Optio 550",
                    "Optio 555",
                    "Optio 750Z",
                    "Optio X",
                ],
            ) =>
        {
            format!("{:.1} mm", first / 10.0)
        }
        0x001d => format!("{:.1} mm", first / 100.0),
        0x0027 | 0x0028 => match raw? {
            // Written inverted.
            &[a, b, c, d] => format!("{}.{:02}.{:02}.{:02}", !a, !b, !c, !d),
            _ => return None,
        },
        0x002d => format!("{:.1}", first / 1024.0),
        0x0035 if value.count() == 2 => {
            format!("{:.3} × {:.3} mm", first / 500.0, value.number(1)? / 500.0)
        }
        0x0047 => format!("{first} °C"),
        0x004d => signed(first / 256.0),
        0x0050 if first > 0.0 => format!("{} K", 53190.0 - first),
        0x000e if first >= 65531.0 => match first as u32 {
            0xffff => "Auto",
            0xfffe => "Fixed center",
            0xfffd => "Automatic tracking",
            0xfffc => "Face detect",
            _ => "AF select",
        }
        .to_owned(),
        // In a list, the first says what it is.
        _ if value.count() <= 4 => {
            let (.., meanings) = PENTAX.iter().find(|(t, ..)| *t == tag)?;
            meanings.iter().find(|(v, _)| f64::from(*v) == first)?.1.to_owned()
        }
        _ => return None,
    })
}

fn join(value: &Value, by: &str) -> String {
    (0..value.count()).filter_map(|i| value.number(i)).map(trim_number).collect::<Vec<_>>().join(by)
}

/// Models, and the places of their Camera Info.
type Layout = (&'static [&'static str], &'static [(Place, usize)]);

/// Where each EOS keeps what in its Camera Info: the ends (`$`) or words of
/// the models' names, and the places.
const CAMERA_INFO: &[Layout] = &[
    (
        &["1D$", "1DS$"],
        &[
            (Place::FocalLittle, 0xa),
            (Place::ShortestLittle, 0xe),
            (Place::LongestLittle, 0x10),
            (Place::BalanceByte, 0x44),
            (Place::Kelvin, 0x48),
            (Place::Style, 0x4b),
        ],
    ),
    (
        &["1D Mark II$", "1Ds Mark II$"],
        &[
            (Place::Focal, 0x9),
            (Place::Shortest, 0x11),
            (Place::Longest, 0x13),
            (Place::BalanceByte, 0x36),
            (Place::KelvinBig, 0x37),
            (Place::Style, 0x6c),
        ],
    ),
    (
        &["1D Mark II N$", "1Ds Mark II N$"],
        &[
            (Place::Focal, 0x9),
            (Place::Shortest, 0x11),
            (Place::Longest, 0x13),
            (Place::BalanceByte, 0x36),
            (Place::KelvinBig, 0x37),
            (Place::Style, 0x73),
        ],
    ),
    (
        &["1D Mark III$", "1Ds Mark III$"],
        &[
            (Place::Temperature, 0x18),
            (Place::Focal, 0x1d),
            (Place::Orientation, 0x30),
            (Place::Far, 0x43),
            (Place::Near, 0x45),
            (Place::Balance, 0x5e),
            (Place::Kelvin, 0x62),
            (Place::Style, 0x86),
            (Place::Shortest, 0x113),
            (Place::Longest, 0x115),
            (Place::Firmware, 0x136),
            (Place::File, 0x172),
            (Place::ShutterFrom0, 0x176),
            (Place::Folder, 0x17e),
        ],
    ),
    (
        &["1D Mark IV$"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x35),
            (Place::Far, 0x54),
            (Place::Near, 0x56),
            (Place::Balance, 0x78),
            (Place::Kelvin, 0x7c),
            (Place::Shortest, 0x151),
            (Place::Longest, 0x153),
            (Place::Firmware, 0x1ed),
            (Place::File, 0x22c),
            (Place::Folder, 0x238),
        ],
    ),
    (
        &["EOS-1D X$"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x7d),
            (Place::Far, 0x8c),
            (Place::Near, 0x8e),
            (Place::Balance, 0xbc),
            (Place::Kelvin, 0xc0),
            (Place::Style, 0xf4),
            (Place::Shortest, 0x1a9),
            (Place::Longest, 0x1ab),
            (Place::Firmware, 0x280),
            (Place::File, 0x2d0),
            (Place::Folder, 0x2dc),
        ],
    ),
    (
        &["EOS 5D$"],
        &[
            (Place::Temperature, 0x17),
            (Place::Orientation, 0x27),
            (Place::Focal, 0x28),
            (Place::Balance, 0x54),
            (Place::Kelvin, 0x58),
            (Place::Style, 0x6c),
            (Place::Shortest, 0x93),
            (Place::Longest, 0x95),
            (Place::FolderPlain, 0xcc),
            (Place::File16, 0xd0),
        ],
    ),
    (
        &["EOS 5D Mark II$"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x31),
            (Place::Far, 0x50),
            (Place::Near, 0x52),
            (Place::Balance, 0x6f),
            (Place::Kelvin, 0x73),
            (Place::Style, 0xa7),
            (Place::Shortest, 0xe8),
            (Place::Longest, 0xea),
            (Place::Firmware, 0x17e),
            (Place::File, 0x1bb),
            (Place::Folder, 0x1c7),
        ],
    ),
    (
        &["EOS 5D Mark III$"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x7d),
            (Place::Far, 0x8c),
            (Place::Near, 0x8e),
            (Place::Balance, 0xbc),
            (Place::Kelvin, 0xc0),
            (Place::Style, 0xf4),
            (Place::Shortest, 0x155),
            (Place::Longest, 0x157),
            (Place::Firmware, 0x23c),
            (Place::File, 0x28c),
            (Place::Folder, 0x298),
        ],
    ),
    (
        &["EOS 6D$"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x83),
            (Place::Far, 0x92),
            (Place::Near, 0x94),
            (Place::Balance, 0xc2),
            (Place::Kelvin, 0xc6),
            (Place::Style, 0xfa),
            (Place::Shortest, 0x163),
            (Place::Longest, 0x165),
            (Place::Firmware, 0x256),
            (Place::File, 0x2aa),
            (Place::Folder, 0x2b6),
        ],
    ),
    (
        &["EOS 7D$"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x35),
            (Place::Far, 0x54),
            (Place::Near, 0x56),
            (Place::Balance, 0x77),
            (Place::Kelvin, 0x7b),
            (Place::Shortest, 0x114),
            (Place::Longest, 0x116),
            (Place::Firmware, 0x1ac),
            (Place::File, 0x1eb),
            (Place::Folder, 0x1f7),
        ],
    ),
    (
        &["EOS 40D$"],
        &[
            (Place::Temperature, 0x18),
            (Place::Focal, 0x1d),
            (Place::Orientation, 0x30),
            (Place::Far, 0x43),
            (Place::Near, 0x45),
            (Place::Balance, 0x6f),
            (Place::Kelvin, 0x73),
            (Place::Shortest, 0xd8),
            (Place::Longest, 0xda),
            (Place::Firmware, 0xff),
            (Place::File, 0x133),
            (Place::Folder, 0x13f),
            (Place::LensModel, 0x92b),
        ],
    ),
    (
        &["EOS 50D$"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x31),
            (Place::Far, 0x50),
            (Place::Near, 0x52),
            (Place::Balance, 0x6f),
            (Place::Kelvin, 0x73),
            (Place::Style, 0xa7),
            (Place::Shortest, 0xec),
            (Place::Longest, 0xee),
            (Place::Firmware, 0x15e),
            (Place::File, 0x19b),
            (Place::Folder, 0x1a7),
        ],
    ),
    (
        &["EOS 60D$"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x36),
            (Place::Far, 0x55),
            (Place::Near, 0x57),
            (Place::Kelvin, 0x7d),
            (Place::Shortest, 0xea),
            (Place::Longest, 0xec),
            (Place::Firmware, 0x199),
            (Place::File, 0x1d9),
            (Place::Folder, 0x1e5),
        ],
    ),
    (
        &["EOS 70D$"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x84),
            (Place::Far, 0x93),
            (Place::Near, 0x95),
            (Place::Kelvin, 0xc7),
            (Place::Shortest, 0x168),
            (Place::Longest, 0x16a),
            (Place::Firmware, 0x25e),
            (Place::File, 0x2b3),
            (Place::Folder, 0x2bf),
        ],
    ),
    (
        &["EOS 80D$"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x96),
            (Place::Far, 0xa5),
            (Place::Near, 0xa7),
            (Place::Kelvin, 0x13a),
            (Place::Shortest, 0x18b),
            (Place::Longest, 0x18d),
            (Place::Firmware, 0x45a),
            (Place::File, 0x4ae),
            (Place::Folder, 0x4ba),
        ],
    ),
    (
        &["450D", "REBEL XSi", "Kiss X2"],
        &[
            (Place::Temperature, 0x18),
            (Place::Focal, 0x1d),
            (Place::Orientation, 0x30),
            (Place::Far, 0x43),
            (Place::Near, 0x45),
            (Place::Balance, 0x6f),
            (Place::Kelvin, 0x73),
            (Place::Firmware, 0x107),
            (Place::FolderPlain, 0x133),
            (Place::File, 0x13f),
            (Place::LensModel, 0x933),
        ],
    ),
    (
        &["500D", "REBEL T1i", "Kiss X3"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x31),
            (Place::Far, 0x50),
            (Place::Near, 0x52),
            (Place::Balance, 0x73),
            (Place::Kelvin, 0x77),
            (Place::Style, 0xab),
            (Place::Shortest, 0xf8),
            (Place::Longest, 0xfa),
            (Place::Firmware, 0x190),
            (Place::File, 0x1d3),
            (Place::Folder, 0x1df),
        ],
    ),
    (
        &["550D", "REBEL T2i", "Kiss X4"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x35),
            (Place::Far, 0x54),
            (Place::Near, 0x56),
            (Place::Balance, 0x78),
            (Place::Kelvin, 0x7c),
            (Place::Style, 0xb0),
            (Place::Shortest, 0x101),
            (Place::Longest, 0x103),
            (Place::Firmware, 0x1a4),
            (Place::File, 0x1e4),
            (Place::Folder, 0x1f0),
        ],
    ),
    (
        &["600D", "REBEL T3i", "Kiss X5"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x38),
            (Place::Far, 0x57),
            (Place::Near, 0x59),
            (Place::Balance, 0x7b),
            (Place::Kelvin, 0x7f),
            (Place::Style, 0xb3),
            (Place::Shortest, 0xec),
            (Place::Longest, 0xee),
            (Place::Firmware, 0x19b),
            (Place::File, 0x1db),
            (Place::Folder, 0x1e7),
        ],
    ),
    (
        &["650D", "REBEL T4i", "Kiss X6i", "700D", "REBEL T5i", "Kiss X7i"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x7d),
            (Place::Far, 0x8c),
            (Place::Near, 0x8e),
            (Place::Balance, 0xbc),
            (Place::Kelvin, 0xc0),
            (Place::Style, 0xf4),
            (Place::Shortest, 0x129),
            (Place::Longest, 0x12b),
            (Place::Firmware, 0x21b),
            (Place::Firmware, 0x220),
            (Place::File, 0x270),
            (Place::File, 0x274),
            (Place::Folder, 0x27c),
            (Place::Folder, 0x280),
        ],
    ),
    (
        &["750D", "Rebel T6i", "Kiss X8i", "760D", "Rebel T6s", "8000D"],
        &[
            (Place::Temperature, 0x1b),
            (Place::Focal, 0x23),
            (Place::Orientation, 0x96),
            (Place::Far, 0xa5),
            (Place::Near, 0xa7),
            (Place::Balance, 0x131),
            (Place::Kelvin, 0x135),
            (Place::Style, 0x169),
            (Place::Shortest, 0x186),
            (Place::Longest, 0x188),
            (Place::Firmware, 0x43d),
            (Place::Firmware, 0x449),
        ],
    ),
    (
        &["1000D", "REBEL XS", "Kiss F"],
        &[
            (Place::Temperature, 0x18),
            (Place::Focal, 0x1d),
            (Place::Orientation, 0x30),
            (Place::Far, 0x43),
            (Place::Near, 0x45),
            (Place::Balance, 0x6f),
            (Place::Kelvin, 0x73),
            (Place::Shortest, 0xe4),
            (Place::Longest, 0xe6),
            (Place::Firmware, 0x10b),
            (Place::FolderPlain, 0x137),
            (Place::File, 0x143),
            (Place::LensModel, 0x937),
        ],
    ),
    (
        &["1200D", "REBEL T5", "Kiss X70"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Shortest, 0xea),
            (Place::Longest, 0xec),
            (Place::Firmware, 0x199),
            (Place::Orientation, 0x3a),
        ],
    ),
    (
        &["1100D", "REBEL T3", "Kiss X50"],
        &[
            (Place::Temperature, 0x19),
            (Place::Focal, 0x1e),
            (Place::Orientation, 0x38),
            (Place::Far, 0x57),
            (Place::Near, 0x59),
            (Place::Balance, 0x7b),
            (Place::Kelvin, 0x7f),
            (Place::Style, 0xb3),
            (Place::Shortest, 0xec),
            (Place::Longest, 0xee),
            (Place::Firmware, 0x19b),
            (Place::File, 0x1db),
            (Place::Folder, 0x1e7),
        ],
    ),
    (&["EOS R5$", "EOS R6$"], &[(Place::Temperature, 0x9da), (Place::Shutter, 0xaf1)]),
    (&["EOS R6m2$", "EOS R8$", "EOS R50$"], &[(Place::Shutter, 0xd29)]),
    (&["EOS R7$", "EOS R10$"], &[(Place::Shutter, 0xc93)]),
    (&["EOS R3$"], &[(Place::Shutter, 0xfa9)]),
    (&["EOS R100$"], &[(Place::Shutter, 0xacf)]),
];

/// Custom functions since the EOS-1D Mark III: number, name, and the meanings
/// every model agrees on (the EOS-1D aside, see `canon_custom_2`).
const CUSTOM_2: &[Named<i32>] = &[
    (0x0101, "Exposure Level Increments", &[(0, "1/3 Stop"), (1, "1/2 Stop")]),
    (0x0102, "ISO Speed Increments", &[(0, "1/3 Stop"), (1, "1 Stop")]),
    (0x0103, "ISO Expansion", &[(0, "Off"), (1, "On")]),
    (0x0104, "AEB Auto Cancel", &[(0, "On"), (1, "Off")]),
    (0x0105, "AEB Sequence", &[(0, "0,-,+"), (1, "-,0,+"), (2, "+,0,-")]),
    (0x0106, "AEB Shot Count", &[(0, "3 shots"), (1, "2 shots"), (5, "5 shots"), (7, "7 shots")]),
    (
        0x0107,
        "Spot Meter Link To AF Point",
        &[(0, "Disable (use center AF point)"), (1, "Enable (use active AF point)")],
    ),
    (0x0108, "Safety Shift", &[(0, "Disable"), (1, "Enable (Tv/Av)"), (2, "Enable (ISO speed)")]),
    (0x0109, "Usable Shooting Modes", &[(0, "Disable"), (1, "Enable")]),
    (0x010a, "Usable Metering Modes", &[(0, "Disable"), (1, "Enable")]),
    (
        0x010b,
        "Exposure Mode In Manual",
        &[
            (0, "Specified metering mode"),
            (1, "Evaluative metering"),
            (2, "Partial metering"),
            (3, "Spot metering"),
            (4, "Center-weighted average"),
        ],
    ),
    (0x010c, "Shutter Speed Range", &[(0, "Disable"), (1, "Enable")]),
    (0x010d, "Aperture Range", &[(0, "Disable"), (1, "Enable")]),
    (0x010e, "Apply Shooting Metering Mode", &[(0, "Disable"), (1, "Enable")]),
    (0x010f, "Flash Sync Speed Av", &[(0, "Auto")]),
    (0x0110, "AE Microadjustment", &[(0, "Disable"), (1, "Enable")]),
    (0x0111, "FE Microadjustment", &[(0, "Disable"), (1, "Enable")]),
    (0x0112, "Same Exposure For New Aperture", &[(0, "Disable"), (1, "ISO Speed"), (3, "Shutter Speed")]),
    (0x0113, "Exposure Comp Auto Cancel", &[(0, "Enable"), (1, "Disable")]),
    (0x0114, "AE Lock Meter Mode After Focus", &[]),
    (0x0115, "Speed From Metering Auto ISO", &[(0, "Restore Auto after metering"), (1, "Retain speed after metering")]),
    (0x0201, "Long Exposure Noise Reduction", &[(0, "Off"), (1, "Auto"), (2, "On")]),
    (0x0202, "High ISO Noise Reduction", &[(2, "Strong"), (3, "Off")]),
    (0x0203, "Highlight Tone Priority", &[(0, "Disable"), (1, "Enable")]),
    (0x0204, "Auto Lighting Optimizer", &[(2, "Strong"), (3, "Disable")]),
    (0x0304, "ETTLII", &[(0, "Evaluative"), (1, "Average")]),
    (0x0305, "Shutter Curtain Sync", &[(0, "1st-curtain sync"), (1, "2nd-curtain sync")]),
    (0x0306, "Flash Firing", &[(0, "Fires"), (1, "Does not fire")]),
    (0x0407, "View Info During Exposure", &[(0, "Disable"), (1, "Enable")]),
    (0x0408, "LCD Illumination During Bulb", &[(0, "Off"), (1, "On")]),
    (0x0409, "Info Button When Shooting", &[]),
    (0x040a, "Viewfinder Warnings", &[]),
    (0x040b, "LV Shooting Area Display", &[(0, "Masked"), (1, "Outlined")]),
    (0x040c, "LV Shooting Area Display", &[(0, "Masked"), (1, "Outlined")]),
    (
        0x0501,
        "USM Lens Electronic MF",
        &[(0, "Enable after one-shot AF"), (1, "Disable after one-shot AF"), (2, "Disable in AF mode")],
    ),
    (
        0x0502,
        "AI Servo Tracking Sensitivity",
        &[(-2, "Slow"), (-1, "Medium Slow"), (0, "Standard"), (1, "Medium Fast"), (2, "Fast")],
    ),
    (
        0x0503,
        "AI Servo Image Priority",
        &[
            (0, "1: AF, 2: Tracking"),
            (1, "1: AF, 2: Drive speed"),
            (2, "1: Release, 2: Drive speed"),
            (3, "1: Release, 2: Tracking"),
        ],
    ),
    (0x0504, "AI Servo Tracking Method", &[(0, "Main focus point priority"), (1, "Continuous AF track priority")]),
    (0x0505, "Lens Drive No AF", &[(0, "Focus search on"), (1, "Focus search off")]),
    (
        0x0506,
        "Lens AF Stop Button",
        &[
            (0, "AF stop"),
            (1, "AF start"),
            (2, "AE lock"),
            (3, "AF point: M->Auto/Auto->ctr"),
            (4, "One Shot <-> AI servo"),
            (5, "IS start"),
            (6, "Switch to registered AF point"),
            (7, "Spot AF"),
        ],
    ),
    (0x0507, "AF Microadjustment", &[(0, "Disable"), (1, "Adjust all by same amount"), (2, "Adjust by lens")]),
    (0x0508, "AF Point Area Expansion", &[(0, "Disable"), (3, "All 45 points area")]),
    (0x0509, "Selectable AF Point", &[(5, "Outer 9 Points, Multi-controller selectable")]),
    (0x050a, "Switch To Registered AF Point", &[(0, "Disable"), (2, "Only while AEL is pressed")]),
    (
        0x050b,
        "AF Point Auto Selection",
        &[
            (0, "Control-direct:disable/Main:enable"),
            (1, "Control-direct:disable/Main:disable"),
            (2, "Control-direct:enable/Main:enable"),
        ],
    ),
    (0x050c, "AF Point Display During Focus", &[(3, "Selected (focused)"), (4, "Disable display")]),
    (0x050d, "AF Point Brightness", &[(0, "Normal"), (1, "Brighter")]),
    (0x050e, "AF Assist Beam", &[(0, "Emits"), (1, "Does not emit"), (3, "IR AF assist beam only")]),
    (0x050f, "AF Point Selection Method", &[(2, "Quick Control Dial direct")]),
    (0x0510, "Superimposed Display", &[(2, "Disable")]),
    (0x0511, "AF During Live View", &[(0, "Disable"), (2, "Live mode")]),
    (0x0512, "Select AF Area Select Mode", &[(0, "Disable"), (1, "Enable"), (2, "Register"), (3, "Select AF-modes")]),
    (0x0513, "Manual AF Point Select Pattern", &[(0, "Stops at AF area edges"), (1, "Continuous")]),
    (0x0514, "Display All AF Points", &[(0, "Enable"), (1, "Disable")]),
    (0x0515, "Focus Display AI Servo And MF", &[(0, "Enable"), (1, "Disable")]),
    (
        0x0516,
        "Orientation Linked AF Point",
        &[(0, "Same for vertical and horizontal"), (1, "Select different AF points")],
    ),
    (0x0517, "Multi Controller While Metering", &[(0, "Off"), (1, "AF point selection")]),
    (0x0518, "Acceleration Tracking", &[]),
    (
        0x0519,
        "AI Servo First Image Priority",
        &[(-1, "Release priority"), (0, "Equal priority"), (1, "Focus priority")],
    ),
    (
        0x051a,
        "AI Servo Second Image Priority",
        &[(-1, "Shooting speed priority"), (0, "Equal priority"), (1, "Focus priority")],
    ),
    (0x051b, "AF Area Select Method", &[(0, "AF area selection button"), (1, "Main dial")]),
    (0x051c, "Auto AF Point Color Tracking", &[(0, "On-Shot AF only"), (1, "Disable")]),
    (0x051d, "VF Display Illumination", &[(0, "Auto"), (1, "Enable"), (2, "Disable")]),
    (0x051e, "Initial AF Point AI Servo AF", &[(0, "Auto"), (1, "Initial AF point selected"), (2, "Manual AF point")]),
    (0x060f, "Mirror Lockup", &[(0, "Disable"), (1, "Enable"), (2, "Enable: Down with Set")]),
    (0x0610, "Continuous Shooting Speed", &[(0, "Disable"), (1, "Enable")]),
    (0x0611, "Continuous Shot Limit", &[(0, "Disable"), (1, "Enable")]),
    (0x0612, "Restrict Drive Modes", &[(0, "Disable"), (1, "Enable")]),
    (0x0701, "Shutter Button AF On Button", &[]),
    (0x0702, "AF On AE Lock Button Switch", &[(0, "Disable"), (1, "Enable")]),
    (
        0x0703,
        "Quick Control Dial In Meter",
        &[
            (0, "Exposure comp/Aperture"),
            (1, "AF point selection"),
            (2, "ISO speed"),
            (3, "AF point selection swapped with Exposure comp"),
            (4, "ISO speed swapped with Exposure comp"),
        ],
    ),
    (0x0704, "Set Button When Shooting", &[(7, "Image playback")]),
    (0x0705, "Manual Tv", &[(0, "Tv=Main/Av=Control"), (1, "Tv=Control/Av=Main")]),
    (0x0706, "Dial Direction Tv Av", &[(0, "Normal"), (1, "Reversed")]),
    (0x0707, "Av Setting Without Lens", &[(0, "Disable"), (1, "Enable")]),
    (0x0708, "WB Media Image Size Setting", &[(0, "Rear LCD panel"), (1, "LCD monitor"), (2, "Off (disable button)")]),
    (
        0x0709,
        "Lock Microphone Button",
        &[
            (0, "Protect (hold:record memo)"),
            (1, "Record memo (protect:disable)"),
            (2, "Play memo (hold:record memo)"),
            (3, "Rating (protect/memo:disable)"),
        ],
    ),
    (0x070a, "Button Function Control Off", &[(0, "Normal (enable)"), (1, "Disable main, Control, Multi-control")]),
    (
        0x070b,
        "Assign Func Button",
        &[
            (0, "LCD brightness"),
            (1, "Image quality"),
            (2, "Exposure comp./AEB setting"),
            (3, "Image jump with main dial"),
            (4, "Live view function settings"),
        ],
    ),
    (0x070c, "Custom Controls", &[]),
    (0x070d, "Start Movie Shooting", &[(0, "Default (from LV)"), (1, "Quick start (FEL button)")]),
    (0x070e, "Flash Button Function", &[(0, "Raise built-in flash"), (1, "ISO speed")]),
    (
        0x070f,
        "Multi Function Lock",
        &[(0, "Off"), (1, "On"), (2, "On (quick control dial)"), (3, "On (main dial and quick control dial)")],
    ),
    (0x0710, "Trash Button Function", &[(0, "Normal (set center AF point)"), (1, "Depth-of-field preview")]),
    (0x0711, "Shutter Release Without Lens", &[(0, "Disable"), (1, "Enable")]),
    (0x0712, "Control Ring Rotation", &[(0, "Normal"), (1, "Reversed")]),
    (0x0713, "Focus Ring Rotation", &[(0, "Normal"), (1, "Reversed")]),
    (
        0x0714,
        "RF Lens MF Focus Ring Sensitivity",
        &[(0, "Varies With Rotation Speed"), (1, "Linked To Rotation Angle")],
    ),
    (0x0715, "Customize Dials", &[]),
    (0x0718, "Switch Main And Control Dial", &[(0, "Disable"), (1, "Enable")]),
    (0x080b, "Focusing Screen", &[(3, "Ec-N,R")]),
    (0x080c, "Timer Length", &[(0, "Disable"), (1, "Enable")]),
    (0x080d, "Short Release Time Lag", &[(0, "Disable"), (1, "Enable")]),
    (
        0x080e,
        "Add Aspect Ratio Info",
        &[(0, "Off"), (1, "6:6"), (2, "3:4"), (3, "4:5"), (4, "6:7"), (5, "10:12"), (6, "5:7")],
    ),
    (0x080f, "Add Original Decision Data", &[(0, "Off"), (1, "On")]),
    (0x0810, "Live View Exposure Simulation", &[(0, "Disable (LCD auto adjust)"), (1, "Enable (simulates exposure)")]),
    (0x0811, "LCD Display At Power On", &[(0, "Display"), (1, "Retain power off status")]),
    (0x0812, "Memo Audio Quality", &[(0, "High (48 kHz)"), (1, "Low (8 kHz)")]),
    (
        0x0813,
        "Default Erase Option",
        &[(0, "Cancel selected"), (1, "Erase selected"), (2, "Erase RAW selected"), (3, "Erase non-RAW selected")],
    ),
    (0x0814, "Retract Lens On Power Off", &[(0, "Enable"), (1, "Disable")]),
    (0x0815, "Add IPTC Information", &[(0, "Disable"), (1, "Enable")]),
    (0x0816, "Audio Compression", &[(0, "Enable"), (1, "Disable")]),
    (
        0x0817,
        "Switching Still Movie",
        &[(0, "Still photo/movie recording"), (1, "Silent shutter function switching"), (2, "Disable")],
    ),
    (0x0818, "Smart Controller", &[(0, "Enable"), (1, "Disable vertical only"), (2, "Disable")]),
    (0x0819, "Vertical Switching Controls", &[(0, "Off"), (1, "On"), (2, "Disable using lock")]),
];

/// Custom functions of the older EOS cameras: words of the models' names, the
/// number of the first function, and the functions' names.
const CUSTOM_1: &[(&[&str], u32, &[&str])] = &[
    (
        &["EOS-1D", "EOS-1Ds", "EOS-1DS"],
        0,
        &[
            "Focusing Screen",
            "Finder Display During Exposure",
            "Shutter Release No CF Card",
            "ISO Speed Expansion",
            "Shutter AEL Button",
            "Manual Tv",
            "Exposure Level Increments",
            "USM Lens Electronic MF",
            "LCD Panels",
            "AEB Sequence Auto Cancel",
            "AF Point Illumination",
            "AF Point Selection",
            "Mirror Lockup",
            "AF Point Spot Metering",
            "Fill Flash Auto Reduction",
            "Shutter Curtain Sync",
            "Safety Shift In Av Or Tv",
            "AF Point Activation Area",
            "Switch To Registered AF Point",
            "Lens AF Stop Button",
            "AI Servo Tracking Sensitivity",
            "AI Servo Continuous Shooting",
        ],
    ),
    (
        &["EOS 5D"],
        0,
        &[
            "Focusing Screen",
            "Set Function When Shooting",
            "Long Exposure Noise Reduction",
            "Flash Sync Speed Av",
            "Shutter AE Lock",
            "AF Assist Beam",
            "Exposure Level Increments",
            "Flash Firing",
            "ISO Expansion",
            "AEB Sequence Auto Cancel",
            "Superimposed Display",
            "Menu Button Display Position",
            "Mirror Lockup",
            "AF Point Selection Method",
            "ETTLII",
            "Shutter Curtain Sync",
            "Safety Shift In Av Or Tv",
            "AF Point Activation Area",
            "LCD Display Return To Shoot",
            "Lens AF Stop Button",
            "Add Original Decision Data",
        ],
    ),
    (
        &["EOS 10D"],
        1,
        &[
            "Set Button When Shooting",
            "Shutter Release No CF Card",
            "Flash Sync Speed Av",
            "Shutter AE Lock",
            "AF Assist",
            "Exposure Level Increments",
            "AF Point Registration",
            "Raw And Jpg Recording",
            "AEB Sequence Auto Cancel",
            "Superimposed Display",
            "Menu Button Display Position",
            "Mirror Lockup",
            "Assist Button Function",
            "Fill Flash Auto Reduction",
            "Shutter Curtain Sync",
            "Safety Shift In Av Or Tv",
            "Lens AF Stop Button",
        ],
    ),
    (
        &["EOS 20D"],
        0,
        &[
            "Set Function When Shooting",
            "Long Exposure Noise Reduction",
            "Flash Sync Speed Av",
            "Shutter AE Lock",
            "AF Assist Beam",
            "Exposure Level Increments",
            "Flash Firing",
            "ISO Expansion",
            "AEB Sequence Auto Cancel",
            "Superimposed Display",
            "Menu Button Display Position",
            "Mirror Lockup",
            "AF Point Selection Method",
            "ETTLII",
            "Shutter Curtain Sync",
            "Safety Shift In Av Or Tv",
            "Lens AF Stop Button",
            "Add Original Decision Data",
        ],
    ),
    (
        &["EOS 30D"],
        1,
        &[
            "Set Function When Shooting",
            "Long Exposure Noise Reduction",
            "Flash Sync Speed Av",
            "Shutter AE Lock",
            "AF Assist Beam",
            "Exposure Level Increments",
            "Flash Firing",
            "ISO Expansion",
            "AEB Sequence Auto Cancel",
            "Superimposed Display",
            "Menu Button Display Position",
            "Mirror Lockup",
            "AF Point Selection Method",
            "ETTLII",
            "Shutter Curtain Sync",
            "Safety Shift In Av Or Tv",
            "Magnified View",
            "Lens AF Stop Button",
            "Add Original Decision Data",
        ],
    ),
    (
        &["350D", "REBEL XT", "Kiss Digital N"],
        0,
        &[
            "Set Button Cross Keys Func",
            "Long Exposure Noise Reduction",
            "Flash Sync Speed Av",
            "Shutter AE Lock",
            "AF Assist Beam",
            "Exposure Level Increments",
            "Mirror Lockup",
            "ETTLII",
            "Shutter Curtain Sync",
        ],
    ),
    (
        &["400D", "REBEL XTi", "Kiss Digital X"],
        0,
        &[
            "Set Button Cross Keys Func",
            "Long Exposure Noise Reduction",
            "Flash Sync Speed Av",
            "Shutter AE Lock",
            "AF Assist Beam",
            "Exposure Level Increments",
            "Mirror Lockup",
            "ETTLII",
            "Shutter Curtain Sync",
            "Magnified View",
            "LCD Display At Power On",
        ],
    ),
    (
        &["EOS D30", "EOS D60"],
        1,
        &[
            "Long Exposure Noise Reduction",
            "Shutter AE Lock",
            "Mirror Lockup",
            "Exposure Level Increments",
            "AF Assist",
            "Flash Sync Speed Av",
            "AEB Sequence Auto Cancel",
            "Shutter Curtain Sync",
            "Lens AF Stop Button",
            "Fill Flash Auto Reduction",
            "Menu Button Return",
            "Set Button When Shooting",
            "Sensor Cleaning",
            "Superimposed Display",
            "Shutter Release No CF Card",
        ],
    ),
];

/// Pentax's own notes ("AOC"): entry, name and meanings.
const PENTAX: &[Named<u32>] = &[
    (0x0000, "Pentax Version", &[]),
    (0x0001, "Pentax Model Type", &[]),
    (0x0002, "Preview Image Size", &[]),
    (0x0003, "Preview Image Length", &[]),
    (0x0004, "Preview Image Start", &[]),
    (
        0x0005,
        "Pentax Model ID",
        &[
            (13, "Optio 330/430"),
            (76070, "Optio 230"),
            (76120, "Optio 330GS"),
            (76130, "Optio 450/550"),
            (76140, "Optio S"),
            (76145, "Optio S V1.01"),
            (76180, "*ist D"),
            (76210, "Optio 33L"),
            (76220, "Optio 33LF"),
            (76230, "Optio 33WR/43WR/555"),
            (76245, "Optio S4"),
            (76290, "Optio MX"),
            (76300, "Optio S40"),
            (76310, "Optio S4i"),
            (76340, "Optio 30"),
            (76370, "Optio S30"),
            (76390, "Optio 750Z"),
            (76400, "Optio SV"),
            (76405, "Optio SVi"),
            (76410, "Optio X"),
            (76430, "Optio S5i"),
            (76440, "Optio S50"),
            (76450, "*ist DS"),
            (76470, "Optio MX4"),
            (76480, "Optio S5n"),
            (76490, "Optio WP"),
            (76540, "Optio S55"),
            (76560, "Optio S5z"),
            (76570, "*ist DL"),
            (76580, "Optio S60"),
            (76590, "Optio S45"),
            (76600, "Optio S6"),
            (76620, "Optio WPi"),
            (76630, "BenQ DC X600"),
            (76640, "*ist DS2"),
            (76642, "Samsung GX-1S"),
            (76650, "Optio A10"),
            (76670, "*ist DL2"),
            (76672, "Samsung GX-1L"),
            (76700, "K100D"),
            (76701, "K110D"),
            (76706, "K100D Super"),
            (76720, "Optio T10/T20"),
            (76770, "Optio W10"),
            (76790, "Optio M10"),
            (76830, "K10D"),
            (76832, "Samsung GX10"),
            (76840, "Optio S7"),
            (76845, "Optio L20"),
            (76850, "Optio M20"),
            (76860, "Optio W20"),
            (76870, "Optio A20"),
            (76920, "Optio E30"),
            (76925, "Optio E35"),
            (76930, "Optio T30"),
            (76940, "Optio M30"),
            (76945, "Optio L30"),
            (76950, "Optio W30"),
            (76960, "Optio A30"),
            (76980, "Optio E40"),
            (76990, "Optio M40"),
            (76995, "Optio L40"),
            (76997, "Optio L36"),
            (77000, "Optio Z10"),
            (77010, "K20D"),
            (77012, "Samsung GX20"),
            (77020, "Optio S10"),
            (77030, "Optio A40"),
            (77040, "Optio V10"),
            (77050, "K200D"),
            (77060, "Optio S12"),
            (77070, "Optio E50"),
            (77080, "Optio M50"),
            (77090, "Optio L50"),
            (77100, "Optio V20"),
            (77120, "Optio W60"),
            (77130, "Optio M60"),
            (77160, "Optio E60/M90"),
            (77170, "K2000"),
            (77171, "K-m"),
            (77190, "Optio P70"),
            (77200, "Optio L70"),
            (77210, "Optio E70"),
            (77230, "X70"),
            (77240, "K-7"),
            (77260, "Optio W80"),
            (77290, "Optio P80"),
            (77300, "Optio WS80"),
            (77310, "K-x"),
            (77320, "645D"),
            (77330, "Optio E80"),
            (77360, "Optio W90"),
            (77370, "Optio I-10"),
            (77380, "Optio H90"),
            (77390, "Optio E90"),
            (77400, "X90"),
            (77420, "K-r"),
            (77430, "K-5"),
            (77450, "Optio RS1000/RS1500"),
            (77460, "Optio RZ10"),
            (77470, "Optio LS1000"),
            (77500, "Optio WG-1 GPS"),
            (77520, "Optio S1"),
            (77540, "Q"),
            (77560, "K-01"),
            (77580, "Optio RZ18"),
            (77590, "Optio VS20"),
            (77610, "Optio WG-2 GPS"),
            (77640, "Optio LS465"),
            (77650, "K-30"),
            (77660, "X-5"),
            (77670, "Q10"),
            (77680, "K-5 II"),
            (77681, "K-5 II s"),
            (77690, "Q7"),
            (77700, "MX-1"),
            (77710, "WG-3 GPS"),
            (77720, "WG-3"),
            (77730, "WG-10"),
            (77750, "K-50"),
            (77760, "K-3"),
            (77770, "K-500"),
            (77790, "WG-4 GPS"),
            (77800, "WG-4"),
            (77830, "WG-20"),
            (77840, "645Z"),
            (77850, "K-S1"),
            (77860, "K-S2"),
            (77870, "Q-S1"),
            (77910, "WG-30"),
            (77950, "WG-30W"),
            (77960, "WG-5 GPS"),
            (77970, "K-1"),
            (77980, "K-3 II"),
            (78320, "WG-M2"),
            (78350, "GR III"),
            (78370, "K-70"),
            (78380, "KP"),
            (78400, "K-1 Mark II"),
            (78420, "K-3 Mark III"),
            (78480, "WG-70"),
            (78490, "GR IIIx"),
            (78520, "KF"),
            (78550, "K-3 Mark III Monochrome"),
            (78560, "GR IV"),
            (78640, "GR IV Monochrome"),
        ],
    ),
    (0x0006, "Date", &[]),
    (0x0007, "Time", &[]),
    (
        0x0008,
        "Quality",
        &[
            (0, "Good"),
            (1, "Better"),
            (2, "Best"),
            (3, "TIFF"),
            (4, "RAW"),
            (5, "Premium"),
            (7, "RAW (pixel shift enabled)"),
            (8, "Dynamic Pixel Shift"),
            (9, "Monochrome"),
            (65535, "n/a"),
        ],
    ),
    (0x0009, "Pentax Image Size", &[]),
    (0x000b, "Picture Mode", &[]),
    (
        0x000c,
        "Flash Mode",
        &[
            (0, "Auto, Did not fire"),
            (1, "Off, Did not fire"),
            (2, "On, Did not fire"),
            (3, "Auto, Did not fire, Red-eye reduction"),
            (5, "On, Did not fire, Wireless (Master)"),
            (256, "Auto, Fired"),
            (258, "On, Fired"),
            (259, "Auto, Fired, Red-eye reduction"),
            (260, "On, Red-eye reduction"),
            (261, "On, Wireless (Master)"),
            (262, "On, Wireless (Control)"),
            (264, "On, Soft"),
            (265, "On, Slow-sync"),
            (266, "On, Slow-sync, Red-eye reduction"),
            (267, "On, Trailing-curtain Sync"),
        ],
    ),
    (
        0x000d,
        "Focus Mode",
        &[
            (0, "Normal"),
            (1, "Macro"),
            (2, "Infinity"),
            (3, "Manual"),
            (4, "Super Macro"),
            (5, "Pan Focus"),
            (6, "Auto-area"),
            (7, "Zone Select"),
            (8, "Select"),
            (9, "Pinpoint"),
            (10, "Tracking"),
            (11, "Continuous"),
            (12, "Snap"),
            (16, "AF-S (Focus-priority)"),
            (17, "AF-C (Focus-priority)"),
            (18, "AF-A (Focus-priority)"),
            (32, "Contrast-detect (Focus-priority)"),
            (33, "Tracking Contrast-detect (Focus-priority)"),
            (272, "AF-S (Release-priority)"),
            (273, "AF-C (Release-priority)"),
            (274, "AF-A (Release-priority)"),
            (288, "Contrast-detect (Release-priority)"),
            (32771, "Manual (Macro)"),
            (32774, "Auto-area (Macro)"),
            (32775, "Zone Select (Macro)"),
            (32776, "Select (Macro)"),
            (32777, "Pinpoint (Macro)"),
            (32778, "Tracking (Macro)"),
            (32779, "Continuous (Macro)"),
        ],
    ),
    (
        0x000e,
        "AF Point Selected",
        &[
            (0, "None"),
            (1, "Top-left"),
            (2, "Top Near-left"),
            (3, "Top"),
            (4, "Top Near-right"),
            (5, "Top-right"),
            (6, "Upper Far-left"),
            (7, "Upper-left"),
            (8, "Upper Near-left"),
            (9, "Upper-middle"),
            (10, "Upper Near-right"),
            (11, "Upper-right"),
            (12, "Upper Far-right"),
            (13, "Far Far Left"),
            (14, "Far Left"),
            (15, "Left"),
            (16, "Near-left"),
            (17, "Center"),
            (18, "Near-right"),
            (19, "Right"),
            (20, "Far Right"),
            (21, "Far Far Right"),
            (22, "Lower Far-left"),
            (23, "Lower-left"),
            (24, "Lower Near-left"),
            (25, "Lower-middle"),
            (26, "Lower Near-right"),
            (27, "Lower-right"),
            (28, "Lower Far-right"),
            (29, "Bottom-left"),
            (30, "Bottom Near-left"),
            (31, "Bottom"),
            (32, "Bottom Near-right"),
            (33, "Bottom-right"),
            (263, "Zone Select Upper-left"),
            (264, "Zone Select Upper Near-left"),
            (265, "Zone Select Upper Middle"),
            (266, "Zone Select Upper Near-right"),
            (267, "Zone Select Upper-right"),
            (270, "Zone Select Far Left"),
            (271, "Zone Select Left"),
            (272, "Zone Select Near-left"),
            (273, "Zone Select Center"),
            (274, "Zone Select Near-right"),
            (275, "Zone Select Right"),
            (276, "Zone Select Far Right"),
            (279, "Zone Select Lower-left"),
            (280, "Zone Select Lower Near-left"),
            (281, "Zone Select Lower-middle"),
            (282, "Zone Select Lower Near-right"),
            (283, "Zone Select Lower-right"),
            (65531, "AF Select"),
            (65532, "Face Detect AF"),
            (65533, "Automatic Tracking AF"),
            (65534, "Fixed Center"),
            (65535, "Auto"),
        ],
    ),
    (0x000f, "AF Points In Focus", &[(0, "(none)")]),
    (0x0010, "Focus Position", &[]),
    (0x0012, "Exposure Time", &[]),
    (0x0013, "F Number", &[]),
    (
        0x0014,
        "ISO",
        &[
            (3, "50"),
            (4, "64"),
            (5, "80"),
            (6, "100"),
            (7, "125"),
            (8, "160"),
            (9, "200"),
            (10, "250"),
            (11, "320"),
            (12, "400"),
            (13, "500"),
            (14, "640"),
            (15, "800"),
            (16, "1000"),
            (17, "1250"),
            (18, "1600"),
            (19, "2000"),
            (20, "2500"),
            (21, "3200"),
            (22, "4000"),
            (23, "5000"),
            (24, "6400"),
            (25, "8000"),
            (26, "10000"),
            (27, "12800"),
            (28, "16000"),
            (29, "20000"),
            (30, "25600"),
            (31, "32000"),
            (32, "40000"),
            (33, "51200"),
            (34, "64000"),
            (35, "80000"),
            (36, "102400"),
            (37, "128000"),
            (38, "160000"),
            (39, "204800"),
            (40, "256000"),
            (41, "320000"),
            (42, "409600"),
            (43, "512000"),
            (44, "640000"),
            (45, "819200"),
            (50, "50"),
            (100, "100"),
            (200, "200"),
            (258, "50"),
            (259, "70"),
            (260, "100"),
            (261, "140"),
            (262, "200"),
            (263, "280"),
            (264, "400"),
            (265, "560"),
            (266, "800"),
            (267, "1100"),
            (268, "1600"),
            (269, "2200"),
            (270, "3200"),
            (271, "4500"),
            (272, "6400"),
            (273, "9000"),
            (274, "12800"),
            (275, "18000"),
            (276, "25600"),
            (277, "36000"),
            (278, "51200"),
            (279, "72000"),
            (280, "102400"),
            (281, "144000"),
            (282, "204800"),
            (283, "288000"),
            (284, "409600"),
            (285, "576000"),
            (286, "819200"),
            (400, "400"),
            (800, "800"),
            (1600, "1600"),
            (3200, "3200"),
            (65534, "Auto 2"),
            (65535, "Auto"),
        ],
    ),
    (0x0015, "Light Reading", &[]),
    (0x0016, "Exposure Compensation", &[]),
    (0x0017, "Metering Mode", &[(0, "Multi-segment"), (1, "Center-weighted average"), (2, "Spot"), (6, "Highlight")]),
    (0x0018, "Auto Bracketing", &[]),
    (
        0x0019,
        "White Balance",
        &[
            (0, "Auto"),
            (1, "Daylight"),
            (2, "Shade"),
            (3, "Fluorescent"),
            (4, "Tungsten"),
            (5, "Manual"),
            (6, "Daylight Fluorescent"),
            (7, "Day White Fluorescent"),
            (8, "White Fluorescent"),
            (9, "Flash"),
            (10, "Cloudy"),
            (11, "Warm White Fluorescent"),
            (14, "Multi Auto"),
            (15, "Color Temperature Enhancement"),
            (17, "Kelvin"),
            (65534, "Unknown"),
            (65535, "User-Selected"),
        ],
    ),
    (
        0x001a,
        "White Balance Mode",
        &[
            (1, "Auto (Daylight)"),
            (2, "Auto (Shade)"),
            (3, "Auto (Flash)"),
            (4, "Auto (Tungsten)"),
            (6, "Auto (Daylight Fluorescent)"),
            (7, "Auto (Day White Fluorescent)"),
            (8, "Auto (White Fluorescent)"),
            (10, "Auto (Cloudy)"),
            (65534, "Unknown"),
            (65535, "User-Selected"),
        ],
    ),
    (0x001b, "Blue Balance", &[]),
    (0x001c, "Red Balance", &[]),
    (0x001d, "Focal Length", &[]),
    (0x001e, "Digital Zoom", &[]),
    (
        0x001f,
        "Saturation",
        &[
            (0, "-2 (low)"),
            (1, "0 (normal)"),
            (2, "+2 (high)"),
            (3, "-1 (medium low)"),
            (4, "+1 (medium high)"),
            (5, "-3 (very low)"),
            (6, "+3 (very high)"),
            (7, "-4 (minimum)"),
            (8, "+4 (maximum)"),
            (65535, "None"),
        ],
    ),
    (
        0x0020,
        "Contrast",
        &[
            (0, "-2 (low)"),
            (1, "0 (normal)"),
            (2, "+2 (high)"),
            (3, "-1 (medium low)"),
            (4, "+1 (medium high)"),
            (5, "-3 (very low)"),
            (6, "+3 (very high)"),
            (7, "-4 (minimum)"),
            (8, "+4 (maximum)"),
            (65535, "n/a"),
        ],
    ),
    (
        0x0021,
        "Sharpness",
        &[
            (0, "-2 (soft)"),
            (1, "0 (normal)"),
            (2, "+2 (hard)"),
            (3, "-1 (medium soft)"),
            (4, "+1 (medium hard)"),
            (5, "-3 (very soft)"),
            (6, "+3 (very hard)"),
            (7, "-4 (minimum)"),
            (8, "+4 (maximum)"),
        ],
    ),
    (0x0022, "World Time Location", &[(0, "Hometown"), (1, "Destination")]),
    (0x0023, "Hometown City", &[]),
    (0x0024, "Destination City", &[]),
    (0x0025, "Hometown DST", &[(0, "No"), (1, "Yes")]),
    (0x0026, "Destination DST", &[(0, "No"), (1, "Yes")]),
    (0x0027, "DSP Firmware Version", &[]),
    (0x0028, "CPU Firmware Version", &[]),
    (0x0029, "Frame Number", &[]),
    (0x002d, "Effective LV", &[]),
    (0x0032, "Image Editing", &[]),
    (0x0033, "Picture Mode", &[]),
    (
        0x0034,
        "Drive Mode",
        &[
            (0, "Single-frame"),
            (1, "Continuous"),
            (2, "Continuous (Lo)"),
            (3, "Burst"),
            (4, "Continuous (Medium)"),
            (5, "Continuous (Low)"),
            (255, "Video"),
        ],
    ),
    (0x0035, "Sensor Size", &[]),
    (0x0037, "Color Space", &[(0, "sRGB"), (1, "Adobe RGB")]),
    (0x0038, "Image Area Offset", &[]),
    (0x0039, "Raw Image Size", &[]),
    (0x003c, "AF Points In Focus", &[]),
    (0x003d, "Data Scaling", &[]),
    (0x003e, "Preview Image Borders", &[]),
    (0x003f, "Lens Rec", &[]),
    (0x0040, "Sensitivity Adjust", &[]),
    (0x0041, "Image Edit Count", &[]),
    (0x0047, "Camera Temperature", &[]),
    (0x0048, "AE Lock", &[(0, "Off"), (1, "On")]),
    (0x0049, "Noise Reduction", &[(0, "Off"), (1, "On")]),
    (0x004d, "Flash Exposure Comp", &[]),
    (
        0x004f,
        "Image Tone",
        &[
            (0, "Natural"),
            (1, "Bright"),
            (2, "Portrait"),
            (3, "Landscape"),
            (4, "Vibrant"),
            (5, "Monochrome"),
            (6, "Muted"),
            (7, "Reversal Film"),
            (8, "Bleach Bypass"),
            (9, "Radiant"),
            (10, "Cross Processing"),
            (11, "Flat"),
            (256, "Standard"),
            (257, "Vivid"),
            (258, "Monotone"),
            (259, "Soft Monotone"),
            (260, "Hard Monotone"),
            (261, "Hi-contrast B&W"),
            (262, "Positive Film"),
            (263, "Bleach Bypass 2"),
            (264, "Retro"),
            (265, "HDR Tone"),
            (266, "Cross Processing 2"),
            (267, "Negative Film"),
            (32768, "Standard"),
            (32769, "Hard"),
            (32770, "Soft"),
            (33024, "Standard"),
            (33025, "Solid"),
            (33026, "Soft"),
            (33027, "High Contrast"),
            (33028, "Grainy"),
            (33029, "HDR tone"),
        ],
    ),
    (0x0050, "Color Temperature", &[]),
    (0x0053, "Color Temp Daylight", &[]),
    (0x0054, "Color Temp Shade", &[]),
    (0x0055, "Color Temp Cloudy", &[]),
    (0x0056, "Color Temp Tungsten", &[]),
    (0x0057, "Color Temp Fluorescent D", &[]),
    (0x0058, "Color Temp Fluorescent N", &[]),
    (0x0059, "Color Temp Fluorescent W", &[]),
    (0x005a, "Color Temp Flash", &[]),
    (0x005c, "Shake Reduction Info", &[]),
    (0x0060, "Face Info", &[]),
    (
        0x0062,
        "Raw Development Process",
        &[
            (1, "1 (K10D,K200D,K2000,K-m)"),
            (3, "3 (K20D)"),
            (4, "4 (K-7)"),
            (5, "5 (K-x)"),
            (6, "6 (645D)"),
            (7, "7 (K-r)"),
            (8, "8 (K-5,K-5II,K-5IIs)"),
            (9, "9 (Q)"),
            (10, "10 (K-01,K-30,K-50,K-500)"),
            (11, "11 (Q10)"),
            (12, "12 (MX-1,Q-S1,Q7)"),
            (13, "13 (K-3,K-3II)"),
            (14, "14 (645Z)"),
            (15, "15 (K-S1,K-S2)"),
            (16, "16 (K-1)"),
            (17, "17 (K-70)"),
            (18, "18 (KP)"),
            (19, "19 (GR III)"),
            (20, "20 (K-3III)"),
            (21, "21 (K-3IIIMonochrome)"),
        ],
    ),
    (
        0x0067,
        "Hue",
        &[
            (0, "-2"),
            (1, "Normal"),
            (2, "2"),
            (3, "-1"),
            (4, "1"),
            (5, "-3"),
            (6, "3"),
            (7, "-4"),
            (8, "4"),
            (65535, "None"),
        ],
    ),
    (0x0068, "AWB Info", &[]),
    (0x0069, "Dynamic Range Expansion", &[(0, "Off"), (1, "On")]),
    (0x006b, "Time Info", &[]),
    (0x006c, "High Low Key Adj", &[]),
    (0x006d, "Contrast Highlight", &[]),
    (0x006e, "Contrast Shadow", &[]),
    (0x006f, "Contrast Highlight Shadow Adj", &[(0, "Off"), (1, "On")]),
    (0x0070, "Fine Sharpness", &[(0, "Off"), (1, "On")]),
    (
        0x0071,
        "High ISO Noise Reduction",
        &[(0, "Off"), (1, "Weakest"), (2, "Weak"), (3, "Strong"), (4, "Medium"), (255, "Auto")],
    ),
    (0x0072, "AF Adjustment", &[]),
    (
        0x0073,
        "Monochrome Filter Effect",
        &[
            (1, "Green"),
            (2, "Yellow"),
            (3, "Orange"),
            (4, "Red"),
            (5, "Magenta"),
            (6, "Blue"),
            (7, "Cyan"),
            (8, "Infrared"),
            (65535, "None"),
        ],
    ),
    (
        0x0074,
        "Monochrome Toning",
        &[
            (0, "-4"),
            (1, "-3"),
            (2, "-2"),
            (3, "-1"),
            (4, "0"),
            (5, "1"),
            (6, "2"),
            (7, "3"),
            (8, "4"),
            (65535, "None"),
        ],
    ),
    (0x0076, "Face Detect", &[]),
    (0x0077, "Face Detect Frame Size", &[]),
    (0x0079, "Shadow Correction", &[(0, "Off"), (1, "On"), (2, "Auto 2")]),
    (0x007a, "ISO Auto Min Speed", &[]),
    (
        0x007b,
        "Cross Process",
        &[
            (0, "Off"),
            (1, "Random"),
            (2, "Preset 1"),
            (3, "Preset 2"),
            (4, "Preset 3"),
            (33, "Favorite 1"),
            (34, "Favorite 2"),
            (35, "Favorite 3"),
        ],
    ),
    (0x007d, "Lens Corr", &[]),
    (0x007e, "White Level", &[]),
    (
        0x007f,
        "Bleach Bypass Toning",
        &[
            (0, "Off"),
            (1, "Green"),
            (2, "Yellow"),
            (3, "Orange"),
            (4, "Red"),
            (5, "Magenta"),
            (6, "Purple"),
            (7, "Blue"),
            (8, "Cyan"),
            (65535, "n/a"),
        ],
    ),
    (0x0080, "Aspect Ratio", &[(0, "4:3"), (1, "3:2"), (2, "16:9"), (3, "1:1")]),
    (0x0082, "Blur Control", &[(0, "Off"), (1, "Low"), (2, "Medium"), (3, "High")]),
    (0x0085, "HDR", &[(0, "Off"), (1, "HDR Auto"), (2, "HDR 1"), (3, "HDR 2"), (4, "HDR 3"), (5, "HDR Advanced")]),
    (0x0087, "Shutter Type", &[(0, "Normal"), (1, "Electronic")]),
    (0x0088, "Neutral Density Filter", &[(0, "Off"), (1, "On")]),
    (0x008b, "ISO", &[]),
];

/// The tables of Nikon's cipher: by the serial number, by the shutter count.
const XLAT: [[u8; 256]; 2] = [
    [
        0xc1, 0xbf, 0x6d, 0x0d, 0x59, 0xc5, 0x13, 0x9d, 0x83, 0x61, 0x6b, 0x4f, 0xc7, 0x7f, 0x3d, 0x3d, 0x53, 0x59,
        0xe3, 0xc7, 0xe9, 0x2f, 0x95, 0xa7, 0x95, 0x1f, 0xdf, 0x7f, 0x2b, 0x29, 0xc7, 0x0d, 0xdf, 0x07, 0xef, 0x71,
        0x89, 0x3d, 0x13, 0x3d, 0x3b, 0x13, 0xfb, 0x0d, 0x89, 0xc1, 0x65, 0x1f, 0xb3, 0x0d, 0x6b, 0x29, 0xe3, 0xfb,
        0xef, 0xa3, 0x6b, 0x47, 0x7f, 0x95, 0x35, 0xa7, 0x47, 0x4f, 0xc7, 0xf1, 0x59, 0x95, 0x35, 0x11, 0x29, 0x61,
        0xf1, 0x3d, 0xb3, 0x2b, 0x0d, 0x43, 0x89, 0xc1, 0x9d, 0x9d, 0x89, 0x65, 0xf1, 0xe9, 0xdf, 0xbf, 0x3d, 0x7f,
        0x53, 0x97, 0xe5, 0xe9, 0x95, 0x17, 0x1d, 0x3d, 0x8b, 0xfb, 0xc7, 0xe3, 0x67, 0xa7, 0x07, 0xf1, 0x71, 0xa7,
        0x53, 0xb5, 0x29, 0x89, 0xe5, 0x2b, 0xa7, 0x17, 0x29, 0xe9, 0x4f, 0xc5, 0x65, 0x6d, 0x6b, 0xef, 0x0d, 0x89,
        0x49, 0x2f, 0xb3, 0x43, 0x53, 0x65, 0x1d, 0x49, 0xa3, 0x13, 0x89, 0x59, 0xef, 0x6b, 0xef, 0x65, 0x1d, 0x0b,
        0x59, 0x13, 0xe3, 0x4f, 0x9d, 0xb3, 0x29, 0x43, 0x2b, 0x07, 0x1d, 0x95, 0x59, 0x59, 0x47, 0xfb, 0xe5, 0xe9,
        0x61, 0x47, 0x2f, 0x35, 0x7f, 0x17, 0x7f, 0xef, 0x7f, 0x95, 0x95, 0x71, 0xd3, 0xa3, 0x0b, 0x71, 0xa3, 0xad,
        0x0b, 0x3b, 0xb5, 0xfb, 0xa3, 0xbf, 0x4f, 0x83, 0x1d, 0xad, 0xe9, 0x2f, 0x71, 0x65, 0xa3, 0xe5, 0x07, 0x35,
        0x3d, 0x0d, 0xb5, 0xe9, 0xe5, 0x47, 0x3b, 0x9d, 0xef, 0x35, 0xa3, 0xbf, 0xb3, 0xdf, 0x53, 0xd3, 0x97, 0x53,
        0x49, 0x71, 0x07, 0x35, 0x61, 0x71, 0x2f, 0x43, 0x2f, 0x11, 0xdf, 0x17, 0x97, 0xfb, 0x95, 0x3b, 0x7f, 0x6b,
        0xd3, 0x25, 0xbf, 0xad, 0xc7, 0xc5, 0xc5, 0xb5, 0x8b, 0xef, 0x2f, 0xd3, 0x07, 0x6b, 0x25, 0x49, 0x95, 0x25,
        0x49, 0x6d, 0x71, 0xc7,
    ],
    [
        0xa7, 0xbc, 0xc9, 0xad, 0x91, 0xdf, 0x85, 0xe5, 0xd4, 0x78, 0xd5, 0x17, 0x46, 0x7c, 0x29, 0x4c, 0x4d, 0x03,
        0xe9, 0x25, 0x68, 0x11, 0x86, 0xb3, 0xbd, 0xf7, 0x6f, 0x61, 0x22, 0xa2, 0x26, 0x34, 0x2a, 0xbe, 0x1e, 0x46,
        0x14, 0x68, 0x9d, 0x44, 0x18, 0xc2, 0x40, 0xf4, 0x7e, 0x5f, 0x1b, 0xad, 0x0b, 0x94, 0xb6, 0x67, 0xb4, 0x0b,
        0xe1, 0xea, 0x95, 0x9c, 0x66, 0xdc, 0xe7, 0x5d, 0x6c, 0x05, 0xda, 0xd5, 0xdf, 0x7a, 0xef, 0xf6, 0xdb, 0x1f,
        0x82, 0x4c, 0xc0, 0x68, 0x47, 0xa1, 0xbd, 0xee, 0x39, 0x50, 0x56, 0x4a, 0xdd, 0xdf, 0xa5, 0xf8, 0xc6, 0xda,
        0xca, 0x90, 0xca, 0x01, 0x42, 0x9d, 0x8b, 0x0c, 0x73, 0x43, 0x75, 0x05, 0x94, 0xde, 0x24, 0xb3, 0x80, 0x34,
        0xe5, 0x2c, 0xdc, 0x9b, 0x3f, 0xca, 0x33, 0x45, 0xd0, 0xdb, 0x5f, 0xf5, 0x52, 0xc3, 0x21, 0xda, 0xe2, 0x22,
        0x72, 0x6b, 0x3e, 0xd0, 0x5b, 0xa8, 0x87, 0x8c, 0x06, 0x5d, 0x0f, 0xdd, 0x09, 0x19, 0x93, 0xd0, 0xb9, 0xfc,
        0x8b, 0x0f, 0x84, 0x60, 0x33, 0x1c, 0x9b, 0x45, 0xf1, 0xf0, 0xa3, 0x94, 0x3a, 0x12, 0x77, 0x33, 0x4d, 0x44,
        0x78, 0x28, 0x3c, 0x9e, 0xfd, 0x65, 0x57, 0x16, 0x94, 0x6b, 0xfb, 0x59, 0xd0, 0xc8, 0x22, 0x36, 0xdb, 0xd2,
        0x63, 0x98, 0x43, 0xa1, 0x04, 0x87, 0x86, 0xf7, 0xa6, 0x26, 0xbb, 0xd6, 0x59, 0x4d, 0xbf, 0x6a, 0x2e, 0xaa,
        0x2b, 0xef, 0xe6, 0x78, 0xb6, 0x4e, 0xe0, 0x2f, 0xdc, 0x7c, 0xbe, 0x57, 0x19, 0x32, 0x7e, 0x2a, 0xd0, 0xb8,
        0xba, 0x29, 0x00, 0x3c, 0x52, 0x7d, 0xa8, 0x49, 0x3b, 0x2d, 0xeb, 0x25, 0x49, 0xfa, 0xa3, 0xaa, 0x39, 0xa7,
        0xc5, 0xa7, 0x50, 0x11, 0x36, 0xfb, 0xc6, 0x67, 0x4a, 0xf5, 0xa5, 0x12, 0x65, 0x7e, 0xb0, 0xdf, 0xaf, 0x4e,
        0xb3, 0x61, 0x7f, 0x2f,
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(fields: &'a [(&str, String)], name: &str) -> Option<&'a str> {
        fields.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }

    #[test]
    fn tells_models_apart() {
        assert!(is_model("Canon EOS REBEL T3", &["REBEL T3"]) && !is_model("Canon EOS REBEL T3i", &["REBEL T3"]));
        assert!(is_model("Canon EOS 5D", &["EOS 5D$"]) && !is_model("Canon EOS 5D Mark II", &["EOS 5D$"]));
        // Every table names its places in a camera's order and has some.
        assert!(CAMERA_INFO.iter().all(|(names, places)| !names.is_empty() && !places.is_empty()));
    }

    #[test]
    fn reads_canon_camera_info() {
        // An EOS 5D Mark III: 27 °C, 105 mm, 2.36 m, file 1001.
        let mut data = vec![0u8; 0x300];
        data[0x1b] = 155;
        data[0x23..0x25].copy_from_slice(&105u16.to_be_bytes());
        data[0x7d] = 1;
        data[0x8c..0x8e].copy_from_slice(&236u16.to_be_bytes());
        data[0xc0..0xc2].copy_from_slice(&5200u16.to_le_bytes());
        data[0x23c..0x242].copy_from_slice(b"1.2.3\0");
        data[0x28c..0x290].copy_from_slice(&1000u32.to_le_bytes());
        let info = canon_camera_info(&Value::Bytes(data), "Canon EOS 5D Mark III", true);
        assert_eq!(get(&info, "Camera Temperature"), Some("27 °C"));
        assert_eq!(get(&info, "Focal Length"), Some("105 mm"));
        assert_eq!(get(&info, "Camera Orientation"), Some("Rotate 90 CW"));
        assert_eq!(get(&info, "Focus Distance Upper"), Some("2.36 m"));
        assert_eq!(get(&info, "Color Temperature"), Some("5200 K"));
        assert_eq!(get(&info, "Firmware Version"), Some("1.2.3"));
        assert_eq!(get(&info, "File Index"), Some("1001"));
        // Cut short, or of an unknown camera: nothing made up.
        assert!(canon_camera_info(&Value::Bytes(vec![0; 9]), "Canon EOS 5D Mark III", true).is_empty());
        assert!(canon_camera_info(&Value::Bytes(vec![1; 900]), "Canon EOS 9000D", true).is_empty());
    }

    #[test]
    fn reads_canon_af_info_and_custom_functions() {
        // Three points, the first and third in focus, the second selected.
        let mut list = vec![0, 2, 3, 3, 5472, 3648, 5472, 3648];
        list.extend([1; 12]);
        list.extend([0b101, 0b010]);
        list[0] = list.len() as u32 * 2;
        let af = canon_af_info(&list, "Canon EOS 7D");
        assert_eq!(get(&af, "AF Area Mode"), Some("Single-point AF"));
        assert_eq!(get(&af, "AF Points In Focus"), Some("0, 2"));
        assert_eq!(get(&af, "AF Points Selected"), Some("1"));
        // One group of two functions.
        let words = vec![0, 1, 1, 32, 2, 0x0101, 1, 1, 0x060f, 1, 1];
        let custom = canon_custom_2(&Value::Numbers(words), "Canon EOS 7D");
        assert_eq!(get(&custom, "Exposure Level Increments"), Some("1/2 Stop"));
        assert_eq!(get(&custom, "Mirror Lockup"), Some("Enable"));
        // Counts that lead nowhere.
        assert!(canon_custom_2(&Value::Numbers(vec![0, 9, 1, u32::MAX, u32::MAX, 0x0101, u32::MAX, 1]), "").is_empty());
        let old = canon_custom(&[6, 0x0101, 0x0200], "Canon EOS 5D");
        assert_eq!(get(&old, "Set Function When Shooting"), Some("1"));
    }

    #[test]
    fn deciphers_nikon() {
        // A lens of 18–105 mm on a D7000, enciphered by the same XOR.
        let mut data = b"0204".to_vec();
        data.resize(0x20, 0);
        (data[0x0a], data[0x0c], data[0x0d], data[0x0e], data[0x0f]) = (110, 158, 64, 45, 106);
        let mut tags = BTreeMap::new();
        tags.insert(0x001d, Value::Text("6003405".into()));
        tags.insert(0x00a7, Value::Numbers(vec![1864]));
        tags.insert(0x0098, Value::Bytes(nikon_decipher(&data, 6003405, 1864)));
        let lens = nikon_lens_data(&tags, "NIKON D7000");
        assert_eq!(get(&lens, "Lens ID Number"), Some("158"));
        assert_eq!(get(&lens, "Focus Distance"), Some("5.62 m"));
        assert_eq!(get(&lens, "Shortest Focal Length"), Some("18.3 mm"));
        assert_eq!(get(&lens, "Longest Focal Length"), Some("106.8 mm"));
        assert_eq!(get(&lens, "Lens F-Stops"), Some("5.33"));
        // Without the keys only the version can be told.
        tags.remove(&0x00a7);
        assert_eq!(nikon_lens_data(&tags, "NIKON D7000").len(), 1);
    }

    #[test]
    fn deciphers_sony() {
        let mut data = vec![0u8; 0x60];
        for (i, plain) in [285u32 & 0xff, 1, 0].into_iter().enumerate() {
            data[0x3a + i] = (plain * plain * plain % 249) as u8;
        }
        let shutter = |model| sony_shutter(&Value::Bytes(data.clone()), model);
        assert_eq!(get(&shutter("ILCE-7M3"), "Shutter Count"), Some("285"));
        assert!(shutter("DSC-RX100").is_empty());
        let lens = |b: [u8; 8]| sony_lens(&b);
        assert_eq!(lens([0, 0, 0x24, 1, 0x05, 0x40, 0, 0]).as_deref(), Some("24–105 mm f/4"));
        assert_eq!(lens([0, 0, 0x16, 0, 0x50, 0x35, 0x56, 0]).as_deref(), Some("16–50 mm f/3.5–5.6"));
        assert_eq!(lens([0; 8]), None);
    }
}
