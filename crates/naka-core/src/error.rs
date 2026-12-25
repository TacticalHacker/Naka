//! Naka's one error type: every way a run of Naka can fail, in one enum.
//!
//! Each part of Naka has its own small error enum (`ConfigError`,
//! `StartError`, `ToolTableError`), listing the ways *that* part can fail.
//! [`NakaError`] wraps them all, so `main.rs` has one type to print, and a
//! function can use `?` on any of them.
//!
//! In Java you'd make these subclasses of one `NakaException`. Rust has no
//! subclasses: an enum with one case per kind of failure does the same job,
//! and `match` can't forget a case.
//!
//! Why `thiserror` and not `anyhow`? `anyhow` is a catch-all error for the
//! top of a program, handy when you only ever print errors. `thiserror`
//! keeps every case a real type, so code (and tests) can check *which*
//! failure happened. naka-core is a library, so it uses `thiserror`.

use std::path::PathBuf;

use crate::config::ConfigError;
use crate::router::ToolTableError;
use crate::upstream::StartError;

#[derive(Debug, thiserror::Error)]
pub enum NakaError {
    /// `transparent` prints the inner error's own message unchanged.
    /// `#[from]` writes `impl From<ConfigError> for NakaError`, which is what
    /// lets `?` turn a ConfigError into a NakaError by itself.
    #[error(transparent)]
    Config(#[from] ConfigError),

    #[error("server [{server}] {source}")]
    ServerStart {
        server: String,
        #[source]
        source: StartError,
    },

    #[error(transparent)]
    ToolNames(#[from] ToolTableError),

    #[error("could not open the log [{}]: {source}", path.display())]
    Log {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// Anything else that went wrong reading or writing, such as the
    /// replay page's network port being taken.
    /// `naka serve`: an agent's `key_env` names a variable that isn't set,
    /// or holds a key too short to be safe.
    #[error(
        "agent [{agent}] needs a key of at least 16 characters in the environment variable [{variable}]"
    )]
    Key { agent: String, variable: String },
    /// A `[[plugins]]` block whose file is missing or won't load.
    #[error("plugin [{plugin}] could not be loaded: {problem}")]
    Plugin { plugin: String, problem: String },
    /// A `[secrets]` entry whose environment variable isn't set.
    #[error("secret [{secret}] needs the environment variable [{variable}], which isn't set")]
    Secret { secret: String, variable: String },
    /// `naka serve` with no agent that has a key: nobody could connect.
    #[error("naka serve needs at least one [[agents]] block with key_env, so agents can sign in")]
    NoKeys,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_server_that_failed() {
        let error = NakaError::ServerStart {
            server: "files".to_string(),
            source: StartError::TimedOut { seconds: 120 },
        };
        assert_eq!(
            error.to_string(),
            "server [files] did not finish starting within [120]s"
        );
    }

    #[test]
    fn question_mark_converts_part_errors() {
        // `?` on a ToolTableError inside a function that returns NakaError:
        // the `#[from]` on `ToolNames` makes this compile.
        fn fails() -> Result<(), NakaError> {
            Err(ToolTableError::NoName {
                server: "files".to_string(),
            })?;
            Ok(())
        }
        assert!(matches!(fails(), Err(NakaError::ToolNames(_))));
    }
}
