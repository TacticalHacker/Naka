//! The `naka` program. It reads the config file, then hands over to the
//! proxy in `naka-core`. All the real logic lives in that library, where it
//! can be tested; this file only deals with the command line.
//!
//! Usage:
//!
//! ```text
//! naka <config file>                     run the proxy, starting the servers in the file
//! naka serve <config file>               the same, for agents connecting over HTTP
//! naka replay [log file | config file]   show the replay page
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use naka_core::config::{Config, default_log_path};
use naka_core::logger::Logger;
use naka_core::message_log::now_ms;
use naka_core::proxy::Proxy;
use naka_core::replay;

/// Where `naka replay` serves its page: http://127.0.0.1:7878
const REPLAY_PORT: u16 = 7878;

const USAGE: &str = "usage:
  naka <config file>                     run the proxy, starting the servers in the file
  naka serve <config file>               the same, for agents connecting over HTTP with keys
  naka replay [log file | config file]   show the replay page";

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
            [] => default_log_path(),
            // A config file: use the log file it names in `[naka]`. The
            // `if` after the pattern (a match guard) picks this arm only
            // for names ending in `.toml`.
            [path] if path.ends_with(".toml") => match Config::load(Path::new(path)) {
                Ok(config) => config.naka.log_path(),
                Err(e) => {
                    eprintln!("naka replay: {e}");
                    return ExitCode::from(2);
                }
            },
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

    // `naka serve <config>`: HTTP instead of stdin and stdout.
    let (serve, rest) = match args.as_slice() {
        [command, rest @ ..] if command == "serve" => (true, rest),
        rest => (false, rest),
    };
    let [config_path] = rest else {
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

    let proxy = Proxy::new(config, PathBuf::from(config_path), logger.clone());
    let result = if serve {
        proxy.serve().await
    } else {
        proxy.run().await
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            logger.error("naka.proxy.failed", &format!("[{e}]"));
            ExitCode::FAILURE
        }
    }
}
