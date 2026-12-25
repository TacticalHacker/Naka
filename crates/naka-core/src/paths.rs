//! Rules on the file paths inside a tool call.
//!
//! The allow-list in `policy.rs` only looks at a tool's name. That isn't
//! enough for file tools: allowing `read_text_file` would allow every file
//! the server can reach, `.env` files and private keys included. A path rule
//! looks inside the call's arguments and checks each path against:
//!
//! - `allow_under`: folders the path must be inside, and
//! - `deny_names`: names no part of the path may have, such as `.env`.
//!
//! In `naka.toml` a path rule sits under its agent:
//!
//! ```toml
//! [[agents.path_rules]]
//! tools = ["read_text_file"]
//! arguments = ["path"]
//! allow_under = ["~/Documents/Workspace"]
//! deny_names = [".env", "*.pem"]
//! ```

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

/// One path rule: which tools it covers, which of their arguments hold
/// paths, and where those paths may point.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathRule {
    /// Tools this rule applies to, by the server's own tool names.
    pub tools: Vec<String>,
    /// The argument names that hold a path, such as `path` or `paths`.
    /// An argument may be one string or a list of strings.
    pub arguments: Vec<String>,
    /// Every path must be inside one of these folders. Each one is a full
    /// path (`/work`, or `C:\work` on Windows) or starts with `~/`.
    pub allow_under: Vec<String>,
    /// No part of the path may have one of these names. `*` matches any run
    /// of characters, so `*.pem` matches `server.pem`. Case is ignored.
    #[serde(default)]
    pub deny_names: Vec<String>,
}

impl PathRule {
    /// True if this rule covers `tool`.
    pub fn applies_to(&self, tool: &str) -> bool {
        // `.iter().any(|t| t == tool)` is JavaScript's `tools.some(t => t === tool)`.
        // `|t| ...` is a closure: Rust's arrow function. Iterators in Rust are
        // lazy, like Java streams: `any` stops at the first match.
        self.tools.iter().any(|t| t == tool)
    }

    /// Checks every path in one call's `arguments`. Returns `Ok(())` when all
    /// of them pass, or `Err` with a sentence saying which one failed and why.
    ///
    /// It fails closed: a missing argument, or one that isn't text, is refused.
    pub fn check(&self, arguments: &Value) -> Result<(), String> {
        for name in &self.arguments {
            // `ok_or_else` turns an Option into a Result: Some(x) becomes
            // Ok(x), None becomes Err(whatever the closure returns). Then `?`
            // returns that Err straight away. Together they read like
            // "get the paths, or give up with this message".
            let paths = paths_in(&arguments[name])
                .ok_or_else(|| format!("argument `{name}` is missing or isn't a path"))?;
            for raw in paths {
                self.check_one(raw)?;
            }
        }
        Ok(())
    }

    /// Checks one path, exactly as the agent wrote it.
    fn check_one(&self, raw: &str) -> Result<(), String> {
        let real = resolve(raw).ok_or_else(|| {
            format!("`{raw}` isn't a full path, so Naka can't tell where it points")
        })?;

        // On Windows, `notes.txt:hidden` names a hidden second stream of data
        // inside `notes.txt` (an "alternate data stream"), and `.env::$DATA`
        // reads `.env` itself. Either way the name Naka sees is not the file
        // that gets read, so refuse any `:` inside a name. On macOS and Linux
        // `:` is an ordinary letter in a file name, so this only runs on
        // Windows.
        if cfg!(windows) && has_stream_name(Path::new(raw)) {
            return Err(format!(
                "`{raw}` has a `:` inside a name, which on Windows can read a \
                 different file than it seems to"
            ));
        }

        // Check the names twice: as written, and after following links. A
        // link called `notes.txt` that points at `.env` is caught by the
        // second check; a link called `.env` is caught by the first.
        for path in [Path::new(raw), real.as_path()] {
            if let Some(name) = self.denied_name_in(path) {
                return Err(format!(
                    "`{raw}` touches `{name}`, which is on the deny list"
                ));
            }
        }

        // `filter_map` keeps only the roots that resolve (dropping None), and
        // `any` asks whether the path sits inside at least one of them.
        // `starts_with` on a Path compares whole parts, not letters, so
        // `/work` does not count as inside `/wo`. A plain string check would
        // get that wrong.
        let inside = self
            .allow_under
            .iter()
            .filter_map(|root| resolve(root))
            .any(|root| real.starts_with(&root));
        if !inside {
            return Err(format!(
                "`{raw}` is outside the allowed folders ({})",
                self.allow_under.join(", ")
            ));
        }
        Ok(())
    }

    /// Returns the first part of `path` that matches a deny pattern, if any.
    fn denied_name_in(&self, path: &Path) -> Option<String> {
        for part in path.components() {
            // A path is made of parts: the root `/`, `..`, and plain names.
            // Only plain names (`Component::Normal`) can match a pattern.
            let Component::Normal(name) = part else {
                continue;
            };
            let name = name.to_string_lossy();
            // Windows drops dots and spaces at the end of a name, so
            // `.env.` and `.env ` open `.env`. Compare without them there.
            let compared = if cfg!(windows) {
                name.trim_end_matches(['.', ' '])
            } else {
                &name
            };
            if self.deny_names.iter().any(|p| name_matches(p, compared)) {
                return Some(name.into_owned());
            }
        }
        None
    }

    /// Checks things in the config that serde can't. `allowed_tools` is the
    /// agent's allow-list, so we can spot a rule that could never apply.
    pub fn validate(&self, allowed_tools: &[String]) -> Result<(), String> {
        if self.tools.is_empty() || self.arguments.is_empty() || self.allow_under.is_empty() {
            return Err(
                "a path rule needs at least one entry in tools, arguments and allow_under"
                    .to_string(),
            );
        }
        for root in &self.allow_under {
            if !(Path::new(root).is_absolute() || starts_at_home(root)) {
                return Err(format!(
                    "allow_under `{root}` must be a full path (such as `/work`, or \
                     `C:\\work` on Windows) or start with `~/`, so it can't depend on \
                     which folder Naka starts in"
                ));
            }
        }
        for tool in &self.tools {
            if !allowed_tools.contains(tool) {
                return Err(format!(
                    "path rule covers `{tool}`, but `{tool}` isn't in allowed_tools, \
                     so the rule would never run"
                ));
            }
        }
        Ok(())
    }
}

/// Reads the path or paths out of one argument. `None` if it's missing or
/// isn't text (or a list of text).
///
/// The `&str`s handed back don't copy any text: they point into the JSON in
/// `value`. Rust has no garbage collector to keep that JSON alive for you, so
/// it checks at compile time that the paths are never used after the JSON is
/// gone. That link is called a *lifetime*. With one borrowed input, Rust
/// works it out by itself; written out in full it would read
/// `fn paths_in<'a>(value: &'a Value) -> Option<Vec<&'a str>>`, meaning
/// "the output lives no longer than the input".
fn paths_in(value: &Value) -> Option<Vec<&str>> {
    match value {
        Value::String(s) => Some(vec![s.as_str()]),
        // `collect` can build an Option<Vec<_>> from an iterator of Options:
        // if any item is None, the whole result is None. So one non-text item
        // in the list refuses the whole call.
        Value::Array(items) => items.iter().map(|item| item.as_str()).collect(),
        _ => None,
    }
}

/// Turns what the agent wrote into the real location on disk, so tricks like
/// `/allowed/../../etc/passwd` or a link pointing elsewhere can't fool the
/// `allow_under` check. Returns `None` for a relative path, since we can't
/// know what folder the server would read it from.
fn resolve(raw: &str) -> Option<PathBuf> {
    let home = home_dir();
    let expanded = expand_home(raw, home.as_deref())?;
    if !expanded.is_absolute() {
        return None;
    }
    Some(follow_links(&remove_dots(&expanded)))
}

/// The user's home folder, the one `~` stands for.
///
/// macOS and Linux keep it in `HOME`. Windows keeps it in `USERPROFILE`
/// (such as `C:\Users\nikhil`) and usually has no `HOME` at all, except in
/// shells such as Git Bash that set one. So on Windows we look at
/// `USERPROFILE` first, then `HOME`, which is the order Rust's own
/// `std::env::home_dir` uses there.
///
/// `cfg!(windows)` is a plain `true` or `false` fixed at compile time. Both
/// branches are still compiled and type-checked on every platform, so a
/// mistake in the Windows branch shows up on Linux too. That is why we use it
/// here rather than `#[cfg(windows)]`, which would leave the code out of the
/// Linux build altogether.
pub(crate) fn home_dir() -> Option<OsString> {
    if cfg!(windows)
        && let Some(profile) = std::env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        return Some(profile);
    }
    std::env::var_os("HOME")
}

/// True if `raw` starts with the home folder: `~` alone, `~/`, or on
/// Windows also `~\`.
fn starts_at_home(raw: &str) -> bool {
    raw == "~" || raw.starts_with("~/") || (cfg!(windows) && raw.starts_with("~\\"))
}

/// Replaces a leading `~` with the home folder. Takes `home` as an argument
/// rather than reading it here, so tests can pass their own.
///
/// `pub(crate)` makes it visible to the rest of naka-core (config.rs uses it
/// for server arguments) but not outside the crate: like Java's
/// package-private, but for the whole library.
pub(crate) fn expand_home(raw: &str, home: Option<&OsStr>) -> Option<PathBuf> {
    // `PathBuf` is to `Path` what `String` is to `&str`: the owned version
    // you can change and keep, versus a borrowed view. `Path::new(raw)` just
    // views the text as a path; `to_path_buf()` makes an owned copy.
    if raw == "~" {
        return home.map(PathBuf::from);
    }
    if !starts_at_home(raw) {
        return Some(Path::new(raw).to_path_buf());
    }
    // `raw[2..]` is everything after `~/` (or `~\`). Adding it one name at a
    // time with `push` puts the platform's own separator between the names,
    // so `~/Documents/Workspace` becomes `C:\Users\nikhil\Documents\Workspace`
    // on Windows rather than a mix of `\` and `/`. Empty names (from `//`)
    // are skipped. Only Windows splits on `\` too: on macOS and Linux a
    // backslash is an ordinary letter in a file name.
    let separators: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    let mut path = PathBuf::from(home?);
    for name in raw[2..].split(separators).filter(|name| !name.is_empty()) {
        path.push(name);
    }
    Some(path)
}

/// True if any name in `path` has a `:` in it, as in `notes.txt:hidden`. The
/// `C:` at the start of a Windows path is a prefix, not a name, so it doesn't
/// count. Only called on Windows; see `check_one`.
fn has_stream_name(path: &Path) -> bool {
    path.components().any(|part| match part {
        Component::Normal(name) => name.to_string_lossy().contains(':'),
        _ => false,
    })
}

/// Removes `.` and `..` parts without touching the disk, the way Node's
/// `path.normalize` does: `/a/b/../c` becomes `/a/c`.
fn remove_dots(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Follows links for the part of `path` that exists. `canonicalize` (Node's
/// `fs.realpathSync`) only works on paths that exist, but a tool like
/// `write_file` names a file that doesn't exist yet. So we walk up to the
/// nearest folder that does exist, resolve that, and add the rest back on.
fn follow_links(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut missing: Vec<&OsStr> = Vec::new();
    loop {
        if let Ok(mut real) = existing.canonicalize() {
            for part in missing.iter().rev() {
                real.push(part);
            }
            return real;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                existing = parent;
            }
            // Nothing exists, not even the root: keep the cleaned path.
            _ => return path.to_path_buf(),
        }
    }
}

/// Does `name` match `pattern`? `*` matches any run of characters (including
/// none). Case is ignored, because macOS and Windows treat `.ENV` and `.env`
/// as the same file.
fn name_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let name = name.to_lowercase();
    let pieces: Vec<&str> = pattern.split('*').collect();
    // No `*` at all: the names must be equal.
    if pieces.len() == 1 {
        return pattern == name;
    }
    // With `*`: the first piece must start the name, the last piece must end
    // it, and the pieces in between must appear in order.
    let first = pieces[0];
    let last = pieces[pieces.len() - 1];
    if name.len() < first.len() + last.len() || !name.starts_with(first) || !name.ends_with(last) {
        return false;
    }
    let mut middle = &name[first.len()..name.len() - last.len()];
    for piece in &pieces[1..pieces.len() - 1] {
        match middle.find(piece) {
            Some(at) => middle = &middle[at + piece.len()..],
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Makes a fresh, empty folder for one test under the system temp folder,
    /// and returns its real path (on macOS, /tmp is itself a link).
    fn temp_folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("naka-paths-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    /// A rule allowing `read_text_file` inside `root`, never `.env` or `*.pem`.
    fn rule(root: &Path) -> PathRule {
        PathRule {
            tools: vec!["read_text_file".to_string()],
            arguments: vec!["path".to_string()],
            allow_under: vec![root.display().to_string()],
            deny_names: vec![".env".to_string(), "*.pem".to_string()],
        }
    }

    #[test]
    fn star_patterns() {
        assert!(name_matches("*.pem", "server.pem"));
        assert!(name_matches("*.PEM", "Server.pem"));
        assert!(name_matches(".env*", ".env.local"));
        assert!(name_matches("id_*.pub", "id_rsa.pub"));
        assert!(name_matches("a*b*c", "a--b--c"));
        assert!(!name_matches("*.pem", "pem"));
        assert!(!name_matches(".env", ".envrc"));
        assert!(!name_matches("a*b*c", "a--c--b"));
    }

    #[test]
    fn allows_a_file_inside_the_folder() {
        let root = temp_folder("inside");
        let file = root.join("notes.txt");
        assert_eq!(rule(&root).check(&json!({ "path": file })), Ok(()));
    }

    #[test]
    fn allows_a_new_file_that_does_not_exist_yet() {
        let root = temp_folder("new-file");
        let file = root.join("not-yet").join("draft.md");
        assert_eq!(rule(&root).check(&json!({ "path": file })), Ok(()));
    }

    #[test]
    fn refuses_a_file_outside_the_folder() {
        let root = temp_folder("outside");
        // Another temp folder rather than `/etc/passwd`, because `/etc` isn't
        // a full path on Windows (it has no drive), so it would be refused
        // for a different reason there.
        let elsewhere = temp_folder("outside-other").join("passwd");
        let error = rule(&root)
            .check(&json!({ "path": elsewhere }))
            .unwrap_err();
        assert!(error.contains("outside"), "error was: {error}");
    }

    #[test]
    fn refuses_dot_dot_tricks() {
        let root = temp_folder("dots");
        let sneaky = format!("{}/../../etc/passwd", root.display());
        assert!(rule(&root).check(&json!({ "path": sneaky })).is_err());
    }

    #[test]
    fn refuses_a_folder_that_only_shares_the_start_of_the_name() {
        // "/tmp/x-work-other" starts with the letters "/tmp/x-work", but it
        // is not inside that folder.
        let root = temp_folder("work");
        let neighbour = format!("{}-other/file.txt", root.display());
        assert!(rule(&root).check(&json!({ "path": neighbour })).is_err());
    }

    #[test]
    fn refuses_denied_names_even_inside_the_folder() {
        let root = temp_folder("denied");
        for name in [".env", ".ENV", "server.pem"] {
            let file = root.join(name);
            let result = rule(&root).check(&json!({ "path": file }));
            assert!(result.is_err(), "{name} should be refused");
        }
    }

    #[test]
    fn refuses_relative_paths() {
        let root = temp_folder("relative");
        assert!(rule(&root).check(&json!({ "path": "notes.txt" })).is_err());
    }

    #[test]
    fn refuses_a_missing_or_wrong_type_argument() {
        let root = temp_folder("missing");
        assert!(rule(&root).check(&json!({})).is_err());
        assert!(rule(&root).check(&json!({ "path": 42 })).is_err());
        assert!(rule(&root).check(&Value::Null).is_err());
    }

    #[test]
    fn checks_every_path_in_a_list() {
        let root = temp_folder("list");
        let mut list_rule = rule(&root);
        list_rule.arguments = vec!["paths".to_string()];
        let good = root.join("a.txt");
        assert_eq!(list_rule.check(&json!({ "paths": [good] })), Ok(()));
        // One bad path refuses the whole call.
        assert!(
            list_rule
                .check(&json!({ "paths": [good, "/etc/passwd"] }))
                .is_err()
        );
    }

    // `#[cfg(unix)]` compiles this test only on macOS and Linux, because
    // Windows makes links differently. Same idea as `#[cfg(test)]`: code
    // that exists only under some condition. There's no TS or Java
    // equivalent; it happens at compile time, not with an `if` at run time.
    #[cfg(unix)]
    #[test]
    fn follows_links_that_point_outside() {
        let root = temp_folder("link-out");
        let outside = temp_folder("link-target");
        std::fs::write(outside.join("secret.txt"), "hi").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("notes.txt")).unwrap();
        // Looks inside the folder, but the link leads out of it.
        let error = rule(&root)
            .check(&json!({ "path": root.join("notes.txt") }))
            .unwrap_err();
        assert!(error.contains("outside"), "error was: {error}");
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_that_point_at_a_denied_name() {
        let root = temp_folder("link-env");
        std::fs::write(root.join(".env"), "TOKEN=x").unwrap();
        std::os::unix::fs::symlink(root.join(".env"), root.join("notes.txt")).unwrap();
        assert!(
            rule(&root)
                .check(&json!({ "path": root.join("notes.txt") }))
                .is_err()
        );
    }

    #[test]
    fn expands_the_home_folder() {
        let home = OsStr::new("/home/roshan");
        // `PathBuf` compares part by part, not letter by letter, so this
        // passes on Windows too, where the result is `/home/roshan\Documents`.
        assert_eq!(
            expand_home("~/Documents", Some(home)),
            Some(PathBuf::from("/home/roshan/Documents"))
        );
        assert_eq!(
            expand_home("~", Some(home)),
            Some(PathBuf::from("/home/roshan"))
        );
        // Doubled slashes don't add empty names.
        assert_eq!(
            expand_home("~//Documents//Workspace", Some(home)),
            Some(PathBuf::from("/home/roshan/Documents/Workspace"))
        );
        // No HOME set: we can't expand it, so the path is refused.
        assert_eq!(expand_home("~/Documents", None), None);
        // `~user` style isn't supported; it stays as written (and is then
        // refused as a relative path).
        assert_eq!(
            expand_home("~bob/x", Some(home)),
            Some(PathBuf::from("~bob/x"))
        );
    }

    #[test]
    fn finds_names_with_a_colon() {
        assert!(has_stream_name(Path::new("/work/notes.txt:hidden")));
        assert!(has_stream_name(Path::new("/work/.env::$DATA")));
        assert!(!has_stream_name(Path::new("/work/notes.txt")));
    }

    // The tests below only exist in the Windows build, because they check
    // what Naka does differently there. `cargo test` on Linux skips them;
    // they run when someone runs `cargo test` on Windows.

    #[cfg(windows)]
    #[test]
    fn windows_splits_home_paths_on_either_slash() {
        let home = OsStr::new(r"C:\Users\nikhil");
        let expected = Some(PathBuf::from(r"C:\Users\nikhil\Documents\Workspace"));
        assert_eq!(expand_home(r"~\Documents\Workspace", Some(home)), expected);
        assert_eq!(expand_home("~/Documents/Workspace", Some(home)), expected);
    }

    #[cfg(windows)]
    #[test]
    fn windows_refuses_data_streams() {
        let root = temp_folder("streams");
        std::fs::write(root.join(".env"), "TOKEN=x").unwrap();
        for name in ["notes.txt:hidden", ".env::$DATA"] {
            let file = format!("{}\\{name}", root.display());
            let result = rule(&root).check(&json!({ "path": file }));
            assert!(result.is_err(), "{name} should be refused");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_refuses_denied_names_with_trailing_dots_or_spaces() {
        let root = temp_folder("trailing");
        for name in [".env.", ".env ", "server.pem.."] {
            let file = format!("{}\\{name}", root.display());
            let result = rule(&root).check(&json!({ "path": file }));
            assert!(result.is_err(), "{name:?} should be refused");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_accepts_drive_paths_in_allow_under() {
        let allowed = vec!["read_text_file".to_string()];
        let mut r = rule(Path::new(r"C:\work"));
        assert!(r.validate(&allowed).is_ok());
        r.allow_under = vec![r"~\work".to_string()];
        assert!(r.validate(&allowed).is_ok());
        // No drive: it would depend on which drive Naka starts on.
        r.allow_under = vec![r"\work".to_string()];
        assert!(r.validate(&allowed).is_err());
    }

    #[test]
    fn validate_catches_config_mistakes() {
        let allowed = vec!["read_text_file".to_string()];
        let mut r = rule(&temp_folder("validate"));
        assert!(r.validate(&allowed).is_ok());

        r.allow_under = vec!["~/work".to_string()];
        assert!(r.validate(&allowed).is_ok(), "home folder");

        r.allow_under = vec!["work".to_string()];
        assert!(r.validate(&allowed).is_err(), "relative folder");

        r.allow_under = vec!["~/work".to_string()];
        r.tools = vec!["write_file".to_string()];
        assert!(r.validate(&allowed).is_err(), "tool not in allowed_tools");

        r.tools = vec![];
        assert!(r.validate(&allowed).is_err(), "empty tools");
    }
}
