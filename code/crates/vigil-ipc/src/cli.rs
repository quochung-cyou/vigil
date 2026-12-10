//! The command line of a process on the bus: one flag reader for every node
//! binary, so each binary's `parse` is a pure function a test can call
//! (vigil-supervisor tests/plan_args.rs runs every plan's arguments through
//! them).
//!
//! It fails closed: a flag the process does not know, a positional argument,
//! a value flag with no value and a flag given twice are refused, so a
//! misspelt optional flag stops the process at start instead of being
//! silently ignored.

use std::path::PathBuf;
use std::str::FromStr;

/// `--ns DIR`: the Linux backend's namespace directory (ignored on QNX). The
/// supervisor appends it to every process it starts with one.
pub const NS: &str = "--ns";

/// This process's arguments, without the program name.
pub fn args() -> Vec<String> {
    std::env::args().skip(1).collect()
}

/// A parser's result, or exit 2 with `bin: why` on stderr (the supervisor's
/// log shows a refused command line once, before anything is opened).
pub fn or_exit<T>(bin: &str, parsed: Result<T, String>) -> T {
    parsed.unwrap_or_else(|why| {
        eprintln!("{bin}: {why}");
        std::process::exit(2)
    })
}

/// A value given on the command line (`--name VALUE`) or in a file named
/// there (`--name-file FILE`, written at commissioning so a plan is the same
/// on every site).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    Inline(String),
    File(PathBuf),
}

impl Given {
    /// The value: inline as given, or the file's contents trimmed.
    pub fn read(&self) -> std::io::Result<String> {
        match self {
            Given::Inline(v) => Ok(v.clone()),
            Given::File(f) => std::fs::read_to_string(f)
                .map(|s| s.trim().to_string())
                .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", f.display()))),
        }
    }
}

/// A command line read against the flags one process knows.
#[derive(Debug, Default)]
pub struct Flags {
    values: Vec<(&'static str, String)>,
    switches: Vec<&'static str>,
}

impl Flags {
    /// Read `args` (without the program name): `values` take one value each,
    /// `switches` none. Refused: a flag in neither list, a positional
    /// argument, a value flag at the end or followed by another flag, and a
    /// flag given twice.
    pub fn parse(args: &[String], values: &[&'static str], switches: &[&'static str]) -> Result<Flags, String> {
        let mut f = Flags::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(&flag) = values.iter().find(|v| **v == a.as_str()) {
                if f.values.iter().any(|(k, _)| *k == flag) {
                    return Err(format!("{flag} is given twice"));
                }
                match it.next() {
                    Some(v) if !v.starts_with("--") => f.values.push((flag, v.clone())),
                    _ => return Err(format!("{flag} needs a value")),
                }
            } else if let Some(&flag) = switches.iter().find(|s| **s == a.as_str()) {
                if f.switches.contains(&flag) {
                    return Err(format!("{flag} is given twice"));
                }
                f.switches.push(flag);
            } else if a.starts_with('-') {
                return Err(format!("unknown flag {a}"));
            } else {
                return Err(format!("unexpected argument {a:?}"));
            }
        }
        Ok(f)
    }

    pub fn value(&self, flag: &str) -> Option<&str> {
        self.values.iter().find(|(k, _)| *k == flag).map(|(_, v)| v.as_str())
    }

    pub fn need(&self, flag: &str) -> Result<&str, String> {
        self.value(flag).ok_or_else(|| format!("{flag} is required"))
    }

    pub fn path(&self, flag: &str) -> Option<PathBuf> {
        self.value(flag).map(PathBuf::from)
    }

    pub fn need_path(&self, flag: &str) -> Result<PathBuf, String> {
        self.need(flag).map(PathBuf::from)
    }

    pub fn has(&self, flag: &str) -> bool {
        self.switches.iter().any(|s| *s == flag)
    }

    /// `--ns DIR`, if given.
    pub fn ns(&self) -> Option<PathBuf> {
        self.path(NS)
    }

    /// The number after `flag`, or `default` without it. A value that does
    /// not parse as a `T` is refused, never replaced by the default.
    pub fn num<T: FromStr>(&self, flag: &str, default: T) -> Result<T, String> {
        self.num_opt(flag).map(|v| v.unwrap_or(default))
    }

    /// The number after `flag`, if given; a value that does not parse is refused.
    pub fn num_opt<T: FromStr>(&self, flag: &str) -> Result<Option<T>, String> {
        match self.value(flag) {
            None => Ok(None),
            Some(v) => v.parse().map(Some).map_err(|_| format!("{flag}: {v:?} is not a valid number here")),
        }
    }

    /// `flag VALUE` or `file_flag FILE`: exactly one of the two.
    pub fn given(&self, flag: &str, file_flag: &str) -> Result<Given, String> {
        match (self.value(flag), self.path(file_flag)) {
            (Some(v), None) => Ok(Given::Inline(v.to_string())),
            (None, Some(f)) => Ok(Given::File(f)),
            (Some(_), Some(_)) => Err(format!("{flag} and {file_flag}: give one, not both")),
            (None, None) => Err(format!("{flag} VALUE or {file_flag} FILE is required")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn known_flags_are_read_and_everything_else_is_refused() {
        let f = Flags::parse(&a(&["--state", "/data/x", "--publish", "--ns", "/tmp/n"]), &["--state", NS], &["--publish"]).unwrap();
        assert_eq!(f.value("--state"), Some("/data/x"));
        assert!(f.has("--publish"));
        assert_eq!(f.ns(), Some(PathBuf::from("/tmp/n")));
        assert_eq!(f.value("--other"), None);
        let refused = |args: &[&str]| Flags::parse(&a(args), &["--state", NS], &["--publish"]).unwrap_err();
        assert!(refused(&["--stat", "/data/x"]).contains("unknown flag --stat"), "a misspelt flag");
        assert!(refused(&["-v"]).contains("unknown flag -v"));
        assert!(refused(&["/data/x"]).contains("unexpected argument"), "a positional argument");
        assert!(refused(&["--state"]).contains("needs a value"), "a value flag at the end");
        assert!(refused(&["--state", "--publish"]).contains("needs a value"), "a flag as a value");
        assert!(refused(&["--state", "a", "--state", "b"]).contains("twice"));
        assert!(refused(&["--publish", "--publish"]).contains("twice"));
    }

    #[test]
    fn numbers_that_do_not_parse_are_refused_not_defaulted() {
        let f = Flags::parse(&a(&["--width", "640", "--baud", "fast", "--end-m", "-1.5"]), &["--width", "--baud", "--end-m", "--height"], &[]).unwrap();
        assert_eq!(f.num::<usize>("--width", 1), Ok(640));
        assert_eq!(f.num::<usize>("--height", 360), Ok(360), "absent: the default");
        assert!(f.num::<u32>("--baud", 921_600).unwrap_err().contains("\"fast\""));
        assert_eq!(f.num::<f64>("--end-m", 0.0), Ok(-1.5));
        assert!(f.num::<usize>("--end-m", 0).is_err(), "a negative size");
        assert_eq!(f.num_opt::<u64>("--frames"), Ok(None));
    }

    #[test]
    fn a_value_comes_inline_or_from_its_file_never_both() {
        let parse = |args: &[&str]| Flags::parse(&a(args), &["--serial", "--serial-file"], &[]).unwrap().given("--serial", "--serial-file");
        assert_eq!(parse(&["--serial", "VRN-1"]), Ok(Given::Inline("VRN-1".into())));
        assert_eq!(parse(&["--serial-file", "/data/s"]), Ok(Given::File("/data/s".into())));
        assert!(parse(&["--serial", "VRN-1", "--serial-file", "/data/s"]).is_err());
        assert!(parse(&[]).unwrap_err().contains("required"));
    }
}
