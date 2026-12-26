//! Format plugins: programs of the user's choice that open files for Picco.
//!
//! A plugin is a program of its own, as ffmpeg is: it gets the path to a file
//! and gives back a picture (PNG, PPM or another format Picco reads), on its
//! standard output or in a file. The user lists them in Options, extensions
//! against a command; they are kept in `plugins.txt` in the settings folder:
//!
//! ```text
//! cr2, nef = dcraw_emu -w -Z - {file}
//! ```
//!
//! `{file}` stands for the photo's path (added at the end when missing),
//! `{out}` for a PNG file the program is to write instead of its output, and
//! `{temp}` for an empty folder of its own. No shell is involved: words are
//! split at spaces, quotes keep them together.

use crate::media::MediaKind;
use crate::video::{hidden, locate};
use image::DynamicImage;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// How long a program may work on one file.
const PATIENCE: Duration = Duration::from_secs(120);

/// More than any picture a camera makes; a program that goes on is stopped.
const MOST_OUTPUT: u64 = 2 << 30;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plugin {
    /// Extensions as the user wrote them: "cr2, .NEF".
    pub extensions: String,
    pub command: String,
}

/// What is in use now.
static PLUGINS: RwLock<Vec<Plugin>> = RwLock::new(Vec::new());

impl Plugin {
    /// The extensions, small and without dots.
    pub fn list(&self) -> impl Iterator<Item = String> + '_ {
        self.extensions
            .split([',', ';', ' '])
            .map(|e| e.trim().trim_start_matches(['*', '.']).to_ascii_lowercase())
            .filter(|e| !e.is_empty())
    }

    /// The program the command starts with, if it is there.
    pub fn program(&self) -> Option<PathBuf> {
        let words = words(&self.command);
        let first = Path::new(words.first()?);
        if first.components().count() > 1 { first.is_file().then(|| first.to_owned()) } else { locate(words.first()?) }
    }
}

/// The plugins in use.
pub fn all() -> Vec<Plugin> {
    PLUGINS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Puts `plugins` to use.
pub fn set(plugins: Vec<Plugin>) {
    *PLUGINS.write().unwrap_or_else(|e| e.into_inner()) = plugins;
}

/// The plugin for files like `path`. Videos have none: ffmpeg plays them.
fn plugin_for(path: &Path) -> Option<Plugin> {
    let plugins = PLUGINS.read().unwrap_or_else(|e| e.into_inner());
    if plugins.is_empty() {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    plugins.iter().find(|p| !p.command.trim().is_empty() && p.list().any(|e| e == extension)).cloned()
}

/// Whether a plugin opens files like `path`.
pub fn opens(path: &Path) -> bool {
    plugin_for(path).is_some()
}

/// The picture a plugin makes of the file; `None` when there is no plugin
/// for it.
pub(crate) fn decode(path: &Path, kind: MediaKind) -> Option<io::Result<DynamicImage>> {
    (kind != MediaKind::Video).then(|| plugin_for(path)).flatten().map(|plugin| run(&plugin, path, PATIENCE))
}

/// Splits a command into words, as a shell would, without anything else a
/// shell does. Backslashes are ordinary: Windows paths have them.
fn words(command: &str) -> Vec<String> {
    let (mut out, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for c in command.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
}

/// A folder of its own for one run, gone with it.
struct Temp(PathBuf);

impl Temp {
    fn new() -> io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("picco-plugin-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(plugin: &Plugin, path: &Path, patience: Duration) -> io::Result<DynamicImage> {
    let words = words(&plugin.command);
    let name = words.first().cloned().unwrap_or_default();
    let program =
        plugin.program().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{name}: no such program")))?;
    // Programs take a name like "-x.nef" for an option.
    let path = std::path::absolute(path)?;
    let temp = Temp::new()?;
    let made = temp.0.join("out.png");
    let mut command = hidden(program);
    let mut named = false;
    for word in &words[1..] {
        named |= word.contains("{file}");
        command.arg(fill(word, &[("{file}", &path), ("{out}", &made), ("{temp}", &temp.0)]));
    }
    if !named {
        command.arg(&path);
    }
    let mut child =
        command.current_dir(&temp.0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // Both outputs are read at once: a full pipe would stop the program.
    let read = |pipe: Option<Box<dyn Read + Send>>, most: u64| {
        std::thread::spawn(move || {
            let mut data = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(most).read_to_end(&mut data);
            }
            data
        })
    };
    let output = read(child.stdout.take().map(|p| Box::new(p) as _), MOST_OUTPUT);
    let errors = read(child.stderr.take().map(|p| Box::new(p) as _), 1 << 20);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > patience {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("{name} took too long")));
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let output = output.join().unwrap_or_default();
    let output = if made.is_file() { std::fs::read(&made)? } else { output };
    if output.is_empty() {
        let errors = errors.join().unwrap_or_default();
        let errors = String::from_utf8_lossy(&errors);
        let last = errors.lines().rev().find(|l| !l.trim().is_empty()).map(str::trim);
        let why = last.map_or_else(|| format!("no picture ({status})"), str::to_owned);
        return Err(io::Error::other(format!("{name}: {why}")));
    }
    image::load_from_memory(&output).map_err(|e| io::Error::other(format!("{name}: {e}")))
}

/// `word` with the names in it replaced by paths, which need not be text.
fn fill(word: &str, names: &[(&str, &Path)]) -> std::ffi::OsString {
    let mut out = std::ffi::OsString::new();
    let mut rest = word;
    while let Some((at, name, path)) =
        names.iter().filter_map(|(name, path)| Some((rest.find(name)?, *name, *path))).min_by_key(|found| found.0)
    {
        out.push(&rest[..at]);
        out.push(path);
        rest = &rest[at + name.len()..];
    }
    out.push(rest);
    out
}

/// Camera RAW files, for the ready-made plugins.
const RAW: &str = "3fr, arw, cr2, cr3, crw, dcr, dng, erf, iiq, kdc, mef, mos, mrw, nef, nrw, orf, pef, raf, raw, rw2, \
                   rwl, sr2, srf, srw, x3f";

/// Ready-made plugins that develop RAW files: the program's name and the
/// plugin, for the programs installed here.
pub fn ready_made() -> Vec<(&'static str, Plugin)> {
    // darktable is not on the PATH outside Linux.
    let darktable = locate("darktable-cli").map(|_| "darktable-cli".to_owned()).or_else(|| {
        [
            "/Applications/darktable.app/Contents/MacOS/darktable-cli",
            r"C:\Program Files\darktable\bin\darktable-cli.exe",
        ]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .map(|path| format!("\"{path}\""))
    });
    let plugin = |command: String| Plugin { extensions: RAW.to_owned(), command };
    let mut out = Vec::new();
    if locate("dcraw_emu").is_some() {
        // The camera's white balance, to the standard output.
        out.push(("LibRaw", plugin("dcraw_emu -w -Z - {file}".to_owned())));
    }
    if let Some(program) = darktable {
        // Settings and a library of its own: the user's stay untouched, and
        // darktable itself may be open.
        out.push((
            "darktable",
            plugin(format!("{program} {{file}} {{out}} --core --configdir {{temp}} --library :memory:")),
        ));
    }
    out
}

/// The plugins as `plugins.txt` has them.
pub fn parse(text: &str) -> Vec<Plugin> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(extensions, command)| Plugin {
            extensions: extensions.trim().to_owned(),
            command: command.trim().to_owned(),
        })
        .collect()
}

pub fn format(plugins: &[Plugin]) -> String {
    plugins
        .iter()
        .filter(|p| !p.extensions.trim().is_empty() || !p.command.trim().is_empty())
        .map(|p| format!("{} = {}\n", p.extensions.trim().replace('=', ""), p.command.trim()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_commands_and_fills_in_paths() {
        assert_eq!(
            words(r#""C:\Program Files\dt.exe" -w  '' {file}"#),
            [r"C:\Program Files\dt.exe", "-w", "", "{file}"]
        );
        let (file, out) = (Path::new("/a b/{out}.nef"), Path::new("/t/out.png"));
        let names = [("{file}", file), ("{out}", out)];
        assert_eq!(fill("--in={file}", &names), "--in=/a b/{out}.nef");
        assert_eq!(fill("{out}:{file}", &names), "/t/out.png:/a b/{out}.nef");
    }

    #[test]
    fn keeps_plugins_as_text() {
        let text = "cr2, .NEF = dcraw_emu -w -Z - {file}\n";
        let plugins = parse(&format!("# mine\n{text}broken\n"));
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].list().collect::<Vec<_>>(), ["cr2", "nef"]);
        assert_eq!(format(&plugins), text);
        // An `=` in the command stays.
        assert_eq!(parse("x = a --b=c")[0].command, "a --b=c");
        assert_eq!(format(&[Plugin::default()]), "");
    }

    /// Slow, and needs the programs and a RAW file:
    /// `RAW=photo.nef cargo test -p picco-core ready_made -- --ignored`.
    #[test]
    #[ignore]
    fn ready_made_plugins_develop_a_raw_file() {
        let photo = PathBuf::from(std::env::var_os("RAW").expect("RAW=photo"));
        for (name, plugin) in ready_made() {
            let img = run(&plugin, &photo, PATIENCE).unwrap();
            println!("{name}: {}x{}", img.width(), img.height());
            assert!(img.width() > 1000, "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn runs_a_program_and_reads_its_picture() {
        let dir = std::env::temp_dir().join(format!("picco-test-plugin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("a photo.xyz");
        image::RgbImage::from_pixel(3, 2, image::Rgb([9, 8, 7]))
            .save_with_format(&photo, image::ImageFormat::Png)
            .unwrap();
        let with = |command: &str| {
            let plugin = Plugin { extensions: "xyz".into(), command: command.into() };
            run(&plugin, &photo, Duration::from_millis(500))
        };
        // On the standard output, the path added at the end; and in a file.
        assert_eq!(with("cat").unwrap().to_rgb8().get_pixel(0, 0).0, [9, 8, 7]);
        assert_eq!(with("cp {file} {out}").unwrap().width(), 3);
        // What went wrong is told.
        assert!(with("cat {file}.gone").unwrap_err().to_string().starts_with("cat: "));
        assert!(with("no-such-program-here").unwrap_err().to_string().contains("no such program"));
        assert_eq!(with("sleep 5 {temp}").err().map(|e| e.kind()), Some(io::ErrorKind::Other));
        assert_eq!(with("tail -f {file}").unwrap_err().kind(), io::ErrorKind::TimedOut);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
