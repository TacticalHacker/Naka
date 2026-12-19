//! The `naka` program. It reads the config file, then hands over to the
//! proxy in `naka-core`. All the real logic lives in that library, where it
//! can be tested; this file only deals with the command line.
//!
//! Usage:
//!
//! ```text
//! naka <config file> <server command> [server args...]   run the proxy
//! naka replay [log file]                                  show the replay page
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use naka_core::config::Config;
use naka_core::{proxy, replay};

/// Where every message is logged. A fixed path is fine for now; it moves
/// into the config with the audit log work later in milestone 1.
const LOG_PATH: &str = "/tmp/naka.log";

/// Until agents get their own keys (milestone 2), every caller is checked
/// as the agent named "claude", so the config needs an `[[agents]]` block
/// with that name.
const AGENT: &str = "claude";

/// Where `naka replay` serves its page: http://127.0.0.1:7878
const REPLAY_PORT: u16 = 7878;

const USAGE: &str = "usage:
  naka <config file> <server command> [server args...]   run the proxy
  naka replay [log file]                                  show the replay page";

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
            [] => PathBuf::from(LOG_PATH),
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

    // Everything after the config path is the command that starts the server.
    let Some((config_path, server_command)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if server_command.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }

    // Check the whole config before starting anything, and refuse to run
    // with a clear message if it's wrong (ADR 0007). `eprintln!` writes to
    // stderr: stdout belongs to the MCP messages.
    let config = match Config::load(Path::new(config_path)) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("naka: {e}");
            return ExitCode::from(2);
        }
    };

    match proxy::run(
        server_command,
        &config.agents,
        AGENT,
        Path::new(config_path),
        Path::new(LOG_PATH),
    )
    .await
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("naka: {e}");
            ExitCode::FAILURE
        }
    }
}
