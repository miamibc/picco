//! The command line: what the words after `picco` ask for, and the commands
//! that work without a window, for scripts. Its words are English whatever the
//! interface speaks, so that scripts can count on them.

mod args;
mod create;
mod export;
mod mcp;
mod photos;
mod record;

use args::{Args, Stop};
use picco_core::photos::Photos;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

const HELP: &str = "\
Usage: picco [FOLDERS/PHOTOS...]
       picco COMMAND [options] [FOLDERS/PHOTOS...]

Opens Picco, the photo organizer. Folders are added to the library; the first
photo opens at once. If Picco runs already, it gets them.

Commands, which open no window:

  list                  find photos by name, tag, date, place, color...
  info                  what is known of a photo
  tag, star, caption    change what is known of photos
  rotate                turn photos
  export                write photos with their edits into a folder
  collage               put photos on one page
  movie                 make a film of photos
  duplicates            find files that are the same
  folders               show and change the folders of the library
  mcp                   let an AI agent work with the library
  help [COMMAND]        this text, or the one about a command

  -h, --help            this text, or the one about a command
  -v, -V, --version     the version
  --                    what follows is folders and photos, even if it starts
                        with a dash

A folder called as a command is, such as \"list\", opens as ./list.
The exit code is 0 when all went well, 1 when something failed, 2 when the
command is wrong.
";

/// A command that works without a window.
pub struct Command {
    name: &'static str,
    help: &'static str,
    run: fn(&mut Args, &mut Out) -> Result<(), Stop>,
}

static COMMANDS_BY_NAME: [Command; 12] = [
    photos::LIST,
    photos::INFO,
    photos::TAG,
    photos::STAR,
    photos::CAPTION,
    photos::ROTATE,
    export::EXPORT,
    create::COLLAGE,
    create::MOVIE,
    photos::DUPLICATES,
    photos::FOLDERS,
    mcp::MCP,
];

/// The Help > Command Line list.
pub const COMMANDS: &[(&str, &[(&str, &str)])] = &[
    (
        "Picco",
        &[
            (tr_mark!("picco FOLDER…"), tr_mark!("Add folders to the library")),
            (tr_mark!("picco PHOTO…"), tr_mark!("Open a photo")),
            ("picco -h, --help", tr_mark!("Show help on the command line")),
            ("picco -v, -V, --version", tr_mark!("Show the version")),
            ("picco -- …", tr_mark!("Take names that start with a dash as files")),
        ],
    ),
    (
        "picco export",
        &[
            (tr_mark!("picco export --to DIR FOLDER…"), tr_mark!("Write photos with their edits into a folder")),
            ("--max-side N", tr_mark!("Longest side in pixels")),
            ("--quality Q", tr_mark!("JPEG quality: auto, normal, maximum, minimum or 1 to 100")),
            (tr_mark!("--watermark TEXT"), tr_mark!("Text in the lower right corner")),
            ("--numbers", tr_mark!("Numbers before the file names")),
            ("--sort name|date", tr_mark!("The order of the photos")),
            ("--starred", tr_mark!("Only starred photos")),
            ("--hidden", tr_mark!("Hidden photos, too")),
            ("--videos copy|frame|mp4", tr_mark!("Copy videos, take the first frame, or encode MP4")),
            ("-q, --quiet", tr_mark!("Print only errors")),
            ("-h, --help", tr_mark!("Show all of this in the terminal")),
        ],
    ),
    (
        tr_mark!("Other commands; each has its own --help"),
        &[
            ("picco list", tr_mark!("Find photos by name, tag, date, place or color")),
            ("picco info", tr_mark!("Show what is known of a photo")),
            ("picco tag, star, caption", tr_mark!("Change tags, stars and captions of many photos")),
            ("picco rotate", tr_mark!("Turn photos")),
            ("picco collage", tr_mark!("Put photos on one page")),
            ("picco movie", tr_mark!("Make a film of photos")),
            ("picco duplicates", tr_mark!("Find files that are the same")),
            ("picco folders", tr_mark!("Show and change the folders of the library")),
            ("picco mcp", tr_mark!("Let an AI agent work with the library (MCP)")),
        ],
    ),
];

/// What a command line asks for.
#[derive(Debug, PartialEq)]
pub enum Asked {
    /// The window, with these photos and folders: all exist, and their paths
    /// are full, so that they mean the same wherever Picco starts next.
    Window(Vec<PathBuf>),
    /// A command, with what follows its name.
    Run(&'static Command, Vec<OsString>),
    /// Only this text.
    Print(String),
    /// Nothing; this is what is wrong.
    Wrong(String),
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl PartialEq for Command {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

pub fn read(args: &[OsString]) -> Asked {
    let find = |name: &str| COMMANDS_BY_NAME.iter().find(|c| c.name == name);
    // A folder that is really called "export" still opens on its own.
    let command = args.first().and_then(|a| a.to_str()).filter(|a| args.len() > 1 || !Path::new(a).exists());
    match command {
        Some("help") => match args.get(1).map(|about| about.to_string_lossy()) {
            None => return Asked::Print(HELP.into()),
            Some(about) => match find(&about) {
                Some(command) => return Asked::Print(command.help.into()),
                None => return Asked::Wrong(format!("no help on {about}")),
            },
        },
        Some("version") if args.len() == 1 => return Asked::Print(version()),
        Some(name) => {
            if let Some(command) = find(name) {
                return Asked::Run(command, args[1..].to_vec());
            }
        }
        None => {}
    }
    let mut paths = Vec::new();
    let mut only_paths = false;
    for arg in args {
        let text = arg.to_string_lossy();
        match &*text {
            _ if only_paths || !text.starts_with('-') => match full_path(Path::new(arg)) {
                Some(path) => paths.push(path),
                None => return Asked::Wrong(format!("{text}: no such file or folder")),
            },
            "--" => only_paths = true,
            "-h" | "--help" => return Asked::Print(HELP.into()),
            "-v" | "-V" | "--version" => return Asked::Print(version()),
            _ => return Asked::Wrong(format!("unknown option {text}")),
        }
    }
    Asked::Window(paths)
}

fn version() -> String {
    format!("picco {}\n", env!("PICCO_VERSION"))
}

/// The path from the root, of something that exists. Links stay as they are
/// given, unless `..` has to be followed through them.
pub fn full_path(path: &Path) -> Option<PathBuf> {
    let full = std::path::absolute(path).ok().filter(|p| p.exists())?;
    let full = if full.components().any(|c| c == Component::ParentDir) { full.canonicalize().ok()? } else { full };
    // Without the slash at the end.
    Some(full.components().collect())
}

/// Where a command prints: results to `out`, everything else to `err`.
pub struct Out<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    /// Something went wrong, though the command went on.
    failed: bool,
    pub quiet: bool,
}

// What cannot be printed is lost: the reader, such as `head`, has had enough.
impl Out<'_> {
    fn line(&mut self, text: &str) {
        let _ = writeln!(self.out, "{text}");
    }

    /// A path as the system has it, which need not be text.
    fn path(&mut self, path: &Path, end: u8) {
        #[cfg(unix)]
        let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
        #[cfg(not(unix))]
        let text = path.to_string_lossy();
        #[cfg(not(unix))]
        let bytes = text.as_bytes();
        let _ = self.out.write_all(bytes).and_then(|()| self.out.write_all(&[end]));
    }

    fn flush(&mut self) {
        let _ = self.out.flush();
    }

    fn json(&mut self, value: &serde_json::Value) {
        self.line(&format!("{value:#}"));
    }

    fn note(&mut self, text: String) {
        let _ = writeln!(self.err, "{text}");
    }

    fn problem(&mut self, path: &Path, why: impl std::fmt::Display) {
        self.failed = true;
        self.note(format!("{}: {why}", path.display()));
    }

    fn problems(&mut self, photos: &Photos) {
        for (path, why) in &photos.problems {
            self.problem(path, why);
        }
    }
}

/// Runs a command; returns the exit code.
pub fn run(command: &Command, args: &[OsString], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut io = Out { out, err, failed: false, quiet: false };
    match (command.run)(&mut Args::new(args), &mut io) {
        Ok(()) => io.failed.into(),
        Err(Stop::Help) => {
            io.line(command.help.trim_end());
            0
        }
        Err(Stop::Wrong(message)) => {
            let name = command.name;
            io.note(format!("picco {name}: {message}\nTry: picco {name} --help"));
            2
        }
        Err(Stop::Failed(message)) => {
            io.note(format!("picco {}: {message}", command.name));
            1
        }
    }
}

/// The value of `--sort`.
fn by_date(order: &str) -> Option<bool> {
    match order {
        "date" => Some(true),
        "name" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Runs a command: its exit code, what it printed, and what it said.
    pub fn run(command: &Command, args: &[&str]) -> (i32, String, String) {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = super::run(command, &args, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    fn asked(args: &[&str]) -> Asked {
        read(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn answers_the_usual_options() {
        for args in [&["-h"][..], &["--help"], &["help"]] {
            assert_eq!(asked(args), Asked::Print(HELP.into()));
        }
        for command in &COMMANDS_BY_NAME {
            assert_eq!(asked(&["help", command.name]), Asked::Print(command.help.into()));
            assert_eq!(run(command, &["--help"]), (0, command.help.into(), String::new()));
            assert!(command.help.starts_with(&format!("Usage: picco {}", command.name)));
            assert!(command.help.lines().chain(HELP.lines()).all(|line| line.len() <= 80), "{command:?}");
            assert!(HELP.contains(command.name), "{command:?}");
        }
        for args in ["-v", "-V", "--version", "version"] {
            assert_eq!(asked(&[args]), Asked::Print(format!("picco {}\n", env!("PICCO_VERSION"))));
        }
        assert_eq!(asked(&["export", "-q"]), Asked::Run(&export::EXPORT, vec!["-q".into()]));
        assert_eq!(asked(&["--nonsense"]), Asked::Wrong("unknown option --nonsense".into()));
    }

    #[test]
    fn opens_only_what_exists_by_its_full_path() {
        assert_eq!(asked(&[]), Asked::Window(vec![]));
        // Tests run in the crate's folder.
        let here = std::env::current_dir().unwrap();
        let text = |asked: Asked| match asked {
            Asked::Window(paths) => paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        let full = |path: &str| here.join(path).display().to_string();
        assert_eq!(text(asked(&["src/", "./po"])), [full("src"), full("po")]);
        assert_eq!(text(asked(&["."])), [here.display().to_string()]);
        let up = here.parent().unwrap().canonicalize().unwrap();
        assert_eq!(asked(&[".."]), Asked::Window(vec![up]));
        for args in [&["no-such-folder"][..], &["--", "--version"], &["src", ""]] {
            assert!(matches!(asked(args), Asked::Wrong(m) if m.contains("no such file")), "{args:?}");
        }
    }
}
