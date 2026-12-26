//! Reads the words after a command: options, their values, and paths.

use std::ffi::OsString;
use std::path::PathBuf;

/// Why a command does not run to its end.
#[derive(Debug, PartialEq)]
pub enum Stop {
    /// Its help was asked for.
    Help,
    /// The command is wrong.
    Wrong(String),
    /// The command is right, the work did not succeed.
    Failed(String),
}

/// Most mistakes are in the command itself.
impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self::Wrong(message)
    }
}

pub enum Word {
    Option(String),
    Path(PathBuf),
}

pub struct Args<'a> {
    rest: std::slice::Iter<'a, OsString>,
    only_paths: bool,
    /// The option read last and, from `--name=value`, a value not taken yet.
    name: String,
    joined: Option<OsString>,
}

impl<'a> Args<'a> {
    pub fn new(args: &'a [OsString]) -> Self {
        Self { rest: args.iter(), only_paths: false, name: String::new(), joined: None }
    }

    pub fn next(&mut self) -> Result<Option<Word>, Stop> {
        if self.joined.is_some() {
            return Err(Stop::Wrong(format!("{} takes no value", self.name)));
        }
        let Some(arg) = self.rest.next() else { return Ok(None) };
        let text = arg.to_string_lossy();
        if self.only_paths || !text.starts_with('-') {
            // One that is not there stays as it was typed, for the message.
            let path = PathBuf::from(arg);
            return Ok(Some(Word::Path(super::full_path(&path).unwrap_or(path))));
        }
        (self.name, self.joined) = match text.split_once('=') {
            Some((name, value)) if text.starts_with("--") => (name.to_owned(), Some(value.into())),
            _ => (text.into_owned(), None),
        };
        match self.name.as_str() {
            "--" => {
                self.only_paths = true;
                self.next()
            }
            "-h" | "--help" => Err(Stop::Help),
            _ => Ok(Some(Word::Option(self.name.clone()))),
        }
    }

    /// The value of the option read last.
    pub fn value(&mut self) -> Result<OsString, Stop> {
        let value = self.joined.take().or_else(|| self.rest.next().cloned());
        value.ok_or_else(|| Stop::Wrong(format!("{} needs a value", self.name)))
    }

    pub fn text(&mut self) -> Result<String, Stop> {
        Ok(self.value()?.to_string_lossy().into_owned())
    }

    /// The value as `read` understands it.
    pub fn read<T>(&mut self, read: impl Fn(&str) -> Option<T>) -> Result<T, Stop> {
        let text = self.text()?;
        read(&text).ok_or_else(|| Stop::Wrong(format!("{}: {text:?} is not one of its values", self.name)))
    }

    /// The value as `read` checks it, which says what is wrong with it.
    pub fn check<T>(&mut self, read: impl Fn(&str) -> Result<T, String>) -> Result<T, Stop> {
        let text = self.text()?;
        read(&text).map_err(|e| Stop::Wrong(format!("{}: {e}", self.name)))
    }

    pub fn unknown(&self) -> Stop {
        Stop::Wrong(format!("unknown option {}", self.name))
    }
}
