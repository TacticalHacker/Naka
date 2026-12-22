//! The `naka` program. It reads the config file, then hands over to the
//! proxy in `naka-core`. All the real logic lives in that library, where it
//! can be tested; this file only deals with the command line.
//!
//! Usage:
//!
//! ```text
//! naka <config file>        run the proxy, starting the servers in the file
//! naka replay [log file]    show the replay page
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use naka_core::config::Config;
use naka_core::logger::Logger;
use naka_core::message_log::now_ms;
use naka_core::proxy::Proxy;
use naka_core::replay;

/// Where every message is logged: `/tmp/naka.log` on macOS and Linux, and
/// `naka.log` in the temp folder on Windows, which has no `/tmp` (usually
/// `C:\Users\<you>\AppData\Local\Temp\naka.log`). A fixed place is fine for
/// now; it moves into the config with the audit log work later in milestone 1.
///
/// macOS keeps `/tmp/naka.log` rather than `temp_dir()`, because there
/// `temp_dir()` is a long per-user folder under `/var/folders`, and the docs
/// and the replay page's default both say `/tmp/naka.log`.
fn log_path() -> PathBuf {
    if cfg!(windows) {
        std::env::temp_dir().join("naka.log")
    } else {
        PathBuf::from("/tmp/naka.log")
    }
}

/// Until agents get their own keys (milestone 2), every caller is checked
/// as the agent named "claude", so the config needs an `[[agents]]` block
/// with that name.
const AGENT: &str = "claude";

/// Where `naka replay` serves its page: http://127.0.0.1:7878
const REPLAY_PORT: u16 = 7878;

const USAGE: &str = "usage:
  naka <config file>        run the proxy, starting the servers in the file
  naka replay [log file]    show the replay page";

// `#[tokio::main]` sets up Tokio's async runtime and runs `main` inside it.
// Node has its event loop built in; Rust leaves the choice of runtime to
// you, and this macro is the one-line way to start Tokio's.
#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // `naka replay [log file]`: serve the replay page instead of the proxy.
    // `as_slice()` lets us match on the list's shape, like destructuring an
    // array in JS: `[first, ...rest]`.
    if let [command, rest @ ..] = args.as_slice()
        && command == "replay"
    {
        let log = match rest {
            [] => log_path(),
            [path] => PathBuf::from(path),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        };
        return match replay::serve(log, REPLAY_PORT).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("naka replay: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let [config_path] = args.as_slice() else {
        // Before this version, the server's command came after the config
        // path. Say where it lives now, instead of a bare usage message.
        if args.len() > 1 {
            eprintln!(
                "naka: servers are now listed in the config file, as [servers.<id>] tables.\n\
                 See naka.example.toml, then run: naka <config file>"
            );
        }
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };

    // One logger for this run. Its run id is the time Naka started, which
    // is also the session number in the message log and the replay page.
    let logger = Logger::new(now_ms());

    // Check the whole config before starting anything, and refuse to run
    // with a clear message if it's wrong (ADR 0007). The logger writes to
    // stderr: stdout belongs to the MCP messages.
    let config = match Config::load(Path::new(config_path)) {
        Ok(config) => config,
        Err(e) => {
            logger.error("naka.config.failed", &format!("[{e}]"));
            return ExitCode::from(2);
        }
    };

    let proxy = Proxy::new(
        config,
        AGENT,
        PathBuf::from(config_path),
        log_path(),
        logger.clone(),
    );
    match proxy.run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            logger.error("naka.proxy.failed", &format!("[{e}]"));
            ExitCode::FAILURE
        }
    }
}
