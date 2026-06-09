use crate::globiter::GlobArgs;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

pub(crate) struct CurrentArgGlobs {
    paths: glob::Paths,
    separator: Option<char>,
}

impl CurrentArgGlobs {
    fn new(paths: glob::Paths, arg: &OsString) -> Self {
        Self {
            paths,
            separator: preferred_separator(arg),
        }
    }

    fn format_path(&self, path: PathBuf) -> OsString {
        match self.separator {
            Some('/') => OsString::from(path.to_string_lossy().replace('\\', "/")),
            _ => path.into_os_string(),
        }
    }
}

/// Windows replacement for `std::env::ArgsOs`
#[cfg_attr(test, allow(dead_code))]
pub struct ArgsOs {
    pub(crate) args: GlobArgs<'static>,
    pub(crate) current_arg_globs: Option<CurrentArgGlobs>,
}

impl ArgsOs {
    /// Expects result of `GetCommandLineW`
    #[inline]
    pub(crate) fn from_raw_command_line(cmd: &'static [u16]) -> Self {
        Self {
            args: GlobArgs::new(cmd),
            current_arg_globs: None,
        }
    }
}

/// Windows replacement for `std::env::Args`
pub struct Args {
    pub(crate) iter: ArgsOs,
}

fn first_non_error<T,E,I>(iter: &mut I) -> Option<T> where I: Iterator<Item=Result<T,E>> {
    loop {
        match iter.next() {
            Some(Ok(item)) => return Some(item),
            None => return None,
            Some(Err(_)) => {},
        }
    }
}

fn preferred_separator(arg: &OsString) -> Option<char> {
    let arg = arg.to_string_lossy();
    let wildcard_index = arg
        .char_indices()
        .find(|(_, c)| matches!(c, '*' | '?' | '['))
        .map_or(arg.len(), |(index, _)| index);

    arg[..wildcard_index]
        .chars()
        .rev()
        .find(|c| matches!(c, '/' | '\\'))
        .or_else(|| {
            arg[wildcard_index..]
                .chars()
                .find(|c| matches!(c, '/' | '\\'))
        })
        .and_then(|separator| (separator == '/').then_some('/'))
}

impl Iterator for Args {
    type Item = String;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|s| s.to_string_lossy().into_owned())
    }
}

impl Iterator for ArgsOs {
    type Item = OsString;

    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(current) = &mut self.current_arg_globs {
            if let Some(path) = first_non_error(&mut current.paths) {
                return Some(current.format_path(path));
            }
        }
        let arg = self.args.next()?; // if None — end of args
        let glob_opts = glob::MatchOptions { case_sensitive: false, ..Default::default() };
        if let Some(Ok(mut glob_iter)) = arg.pattern.as_ref().map(move |pat| glob::glob_with(pat, glob_opts)) {
            let first_glob = first_non_error(&mut glob_iter);
            self.current_arg_globs = Some(CurrentArgGlobs::new(glob_iter, &arg.text));
            match first_glob {
                Some(path) => self.current_arg_globs.as_ref().map(|current| current.format_path(path)),
                None => {
                    // non-matching patterns are passed as regular strings
                    self.current_arg_globs = None;
                    Some(arg.text)
                },
            }
            // Invalid patterns are passed as regular strings
        } else {
            // valid, but non-wildcard args passed as is, in order to avoid normalizing slashes
            Some(arg.text)
        }
    }
}

impl fmt::Debug for Args {
    #[cold]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.iter.fmt(f)
    }
}

impl fmt::Debug for ArgsOs {
    #[cold]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.args.fmt(f)
    }
}


#[test]
fn finds_cargo_toml() {
    let cmd = "foo.exe _not_?a?_[f]ilename_ \"_not_?a?_[p]attern_\" Cargo.tom?".chars().map(|c| c as u16).collect::<Vec<_>>();
    let args = ArgsOs::from_raw_command_line(Box::leak(cmd.into_boxed_slice()));
    let iter = Args { iter: args };
    assert_eq!("\"foo.exe _not_?a?_[f]ilename_ \\\"_not_?a?_[p]attern_\\\" Cargo.tom?\"", format!("{:?}", iter));
    let args: Vec<_> = iter.collect();
    assert_eq!(4, args.len());
    assert_eq!("foo.exe", &args[0]);
    assert_eq!("_not_?a?_[f]ilename_", &args[1]);
    assert_eq!("_not_?a?_[p]attern_", &args[2]);
    assert_eq!("Cargo.toml", &args[3]);
}

#[test]
fn unquoted_slashes_unchanged() {
    let cmd = r#"foo.exe //// .. ./ \\\\"#.chars().map(|c| c as u16).collect::<Vec<_>>();
    let args = ArgsOs::from_raw_command_line(Box::leak(cmd.into_boxed_slice()));
    let iter = Args { iter: args };
    let args: Vec<_> = iter.collect();
    assert_eq!(5, args.len());
    assert_eq!("foo.exe", &args[0]);
    assert_eq!("////", &args[1]);
    assert_eq!("..", &args[2]);
    assert_eq!("./", &args[3]);
    assert_eq!(r#"\\\\"#, &args[4]);
}

#[test]
fn expanded_forward_slash_globs_keep_forward_slashes() {
    let cmd = "foo.exe src/*.rs".chars().map(|c| c as u16).collect::<Vec<_>>();
    let iter = ArgsOs::from_raw_command_line(Box::leak(cmd.into_boxed_slice()));
    let args: Vec<_> = iter.map(|c| c.to_string_lossy().into_owned()).collect();
    assert!(args.iter().any(|arg| arg == "src/argsiter.rs"));
    assert!(!args.iter().any(|arg| arg.contains("src\\")));
}

#[test]
#[cfg(windows)]
fn expanded_backslash_globs_keep_backslashes() {
    let cmd = r"foo.exe src\*.rs".chars().map(|c| c as u16).collect::<Vec<_>>();
    let iter = ArgsOs::from_raw_command_line(Box::leak(cmd.into_boxed_slice()));
    let args: Vec<_> = iter.map(|c| c.to_string_lossy().into_owned()).collect();
    assert!(args.iter().any(|arg| arg == r"src\argsiter.rs"));
    assert!(!args.iter().any(|arg| arg.contains("src/")));
}

#[test]
fn preferred_separator_uses_the_separator_nearest_the_wildcard() {
    assert_eq!(Some('/'), preferred_separator(&OsString::from("c:/Windows/*.exe")));
    assert_eq!(None, preferred_separator(&OsString::from(r"c:\Windows\*.exe")));
    assert_eq!(None, preferred_separator(&OsString::from(r"c:/Windows\*.exe")));
    assert_eq!(Some('/'), preferred_separator(&OsString::from("src*/argsiter.rs")));
}

#[test]
fn finds_readme_case_insensitive() {
    let cmd = "foo.exe _not_?a?_[f]ilename_ \"_not_?a?_[p]attern_\" read*.MD".chars().map(|c| c as u16).collect::<Vec<_>>();
    let iter = ArgsOs::from_raw_command_line(Box::leak(cmd.into_boxed_slice()));
    let args: Vec<_> = iter.map(|c| c.to_string_lossy().to_string()).collect();
    assert_eq!(4, args.len());
    assert_eq!("foo.exe", &args[0]);
    assert_eq!("_not_?a?_[f]ilename_", &args[1]);
    assert_eq!("_not_?a?_[p]attern_", &args[2]);
    assert_eq!("README.md", &args[3]);
}
