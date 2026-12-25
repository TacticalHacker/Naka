//! Runs Naka as a stdio proxy in front of every server in naka.toml.
//!
//! ```text
//!                                              ┌─ pipes ─> server "files"
//! agent (e.g. Claude Code) <─ stdin/stdout ─> Naka
//!                                              └─ pipes ─> server "memory"
//! ```
//!
//! The agent starts Naka as if it were one MCP server. Naka starts every
//! server listed in naka.toml, then passes messages between them. What to do
//! with each message is decided in `gateway.rs`; this file only moves bytes.
//!
//! ## One loop owns everything
//!
//! Messages arrive from several places at once: the agent, and each server.
//! Each source gets a small reader task that turns lines into [`Event`]s and
//! sends them down one channel. A single loop reads that channel and is the
//! only code that touches stdout, the server pipes, the log and the gateway.
//!
//! In Java you'd likely share these between threads and guard them with
//! locks. Here nothing is shared: one owner, everyone else sends it messages
//! (the "actor" style). No locks, so no lock bugs, and the borrow checker
//! can see that nothing else touches the gateway.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Stdout};
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::clock::SystemClock;
use crate::config::Config;
use crate::error::NakaError;
use crate::gateway::{Gateway, Step};
use crate::logger::Logger;
use crate::message_log::LogWriter;
use crate::router::ToolTable;
use crate::upstream::Upstream;

/// How long servers get to answer waiting calls and exit after the agent
/// hangs up.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Something that happened, sent to the main loop by a reader task.
///
/// The loop `match`es on these, and the compiler checks every case is
/// handled: add a new kind of event and every `match` that misses it stops
/// compiling, which is how Rust stops you forgetting one.
enum Event {
    FromAgent(String),
    AgentClosed,
    FromServer {
        server: String,
        line: String,
    },
    ServerClosed {
        server: String,
    },
    /// About once a second, so held calls that waited too long get refused
    /// even when nothing else is happening.
    Tick,
}

/// Naka in proxy mode. Build it with [`Proxy::new`], then [`Proxy::run`].
pub struct Proxy {
    config: Config,
    agent: String,
    config_path: PathBuf,
    log_path: PathBuf,
    /// Status lines go here. Its run id is also this run's session number
    /// in the message log.
    logger: Logger,
}

impl Proxy {
    /// The agent name and the log file come from the config's `[naka]`
    /// table; `config_path` is only recorded in the log.
    pub fn new(config: Config, config_path: PathBuf, logger: Logger) -> Proxy {
        Proxy {
            agent: config.naka.agent.clone(),
            log_path: config.naka.log_path(),
            config,
            config_path,
            logger,
        }
    }

    /// Starts every server, then passes messages until the agent hangs up.
    ///
    /// Every message is also written to the log file, one JSON line each
    /// (see `message_log.rs`), so `naka replay` can show it later.
    ///
    /// **Never print to stdout anywhere in Naka.** Stdout is the MCP channel
    /// back to the agent, so a stray `println!` would arrive as a broken
    /// message. Use the log file, or the logger (stderr), for people.
    pub async fn run(self) -> Result<(), NakaError> {
        // Start every server, one after the other, in server ID order. If
        // any fails, Naka refuses to start: better a clear error now than an
        // agent that's quietly missing tools.
        let run_id = self.logger.run_id();
        let mut upstreams = Vec::new();
        for (id, server_config) in &self.config.servers {
            // ADR 0009: a server without a box can do anything your user
            // account can. Say so once per server, at every start.
            if server_config.sandbox.is_none() {
                self.logger.info(
                    "proxy.server.unsandboxed",
                    &format!(
                        "server [{id}] runs without a sandbox: it can reach everything your user account can"
                    ),
                );
            }
            self.logger.info(
                "proxy.server.starting",
                &format!(
                    "starting server [{id}]: [{}]",
                    server_config.launch_line(run_id, id).join(" ")
                ),
            );
            match Upstream::start(id, server_config, run_id).await {
                Ok(upstream) => {
                    self.logger.info(
                        "proxy.server.ready",
                        &format!(
                            "server [{id}] ready: [{}], [{}] tools in [{:.2}]s",
                            upstream.info.as_deref().unwrap_or("no name given"),
                            upstream.tools.len(),
                            upstream.took.as_secs_f64()
                        ),
                    );
                    upstreams.push(upstream);
                }
                Err(source) => {
                    return Err(NakaError::ServerStart {
                        server: id.clone(),
                        source,
                    });
                }
            }
        }

        // One tool list from every server. A clash or a name that's too long
        // stops Naka here (ADR 0006).
        let mut tools = ToolTable::new();
        let mut summaries = Vec::new();
        for upstream in &upstreams {
            tools.add_server(&upstream.id, &upstream.tools)?;
            // The server's box, for the replay page. `servers[...]` looks
            // the settings up by ID; the ID came from that same map, so it
            // is always there.
            let settings = &self.config.servers[&upstream.id];
            // A boxed server with no `sandbox_network` line gets none.
            let network = if settings.sandbox.is_some() {
                Some(settings.sandbox_network.unwrap_or_default())
            } else {
                None
            };
            summaries.push(json!({
                "id": upstream.id,
                "command": upstream.command.join(" "),
                "server": upstream.info,
                "tools": upstream.tools.len(),
                "sandbox": settings.sandbox,
                "sandbox_image": settings.sandbox_image,
                "sandbox_network": network,
                "sandbox_folders": settings.sandbox_folders,
            }));
        }
        self.logger.info(
            "proxy.ready",
            &format!(
                "ready: [{}] servers, [{}] tools, agent [{}], log [{}]",
                upstreams.len(),
                tools.listing().len(),
                self.agent,
                self.log_path.display()
            ),
        );

        let total_tools = tools.listing().len();
        // The same error for both steps: the log couldn't be opened or
        // written. A closure (`|source| ...`) builds it, with the path.
        let log_error = |source| NakaError::Log {
            path: self.log_path.clone(),
            source,
        };
        let mut log = LogWriter::open(&self.log_path, self.logger.run_id())
            .await
            .map_err(log_error)?;
        log.write_start(&self.agent, &self.config_path, &summaries)
            .await
            .map_err(log_error)?;

        // One channel for every event. `unbounded` means senders never wait;
        // fine here, since the loop keeps up with a handful of pipes.
        let (events, mut inbox) = mpsc::unbounded_channel::<Event>();

        // A reader task per server. Each keeps the server's stdout; the loop
        // keeps its stdin (to write calls) and its process handle.
        let mut stdins: BTreeMap<String, ChildStdin> = BTreeMap::new();
        let mut children: Vec<(String, Child)> = Vec::new();
        // The container guards stay here until the run ends; dropping them
        // removes the containers (see `ContainerGuard`).
        let mut containers = Vec::new();
        for upstream in upstreams {
            if let Some(container) = upstream.container {
                containers.push(container);
            }
            // `upstream` is moved apart here: its fields go to three new
            // owners. Rust lets you take a struct to pieces like this as
            // long as each piece ends up with exactly one owner.
            let id = upstream.id;
            let mut lines = upstream.lines;
            stdins.insert(id.clone(), upstream.stdin);
            children.push((id.clone(), upstream.child));

            // `events.clone()` gives this task its own sender. The `move`
            // in `async move` hands `lines`, `id` and that sender to the
            // task, which then owns them.
            let events = events.clone();
            tokio::spawn(async move {
                while let Ok(Some(line)) = lines.next_line().await {
                    let event = Event::FromServer {
                        server: id.clone(),
                        line,
                    };
                    if events.send(event).is_err() {
                        return;
                    }
                }
                let _ = events.send(Event::ServerClosed { server: id });
            });
        }

        // The reader task for the agent.
        let agent_events = events.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(tokio::io::stdin()).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if agent_events.send(Event::FromAgent(line)).is_err() {
                    return;
                }
            }
            let _ = agent_events.send(Event::AgentClosed);
        });
        // The ticker. `interval` is like `setInterval` in JS, except you
        // await each tick instead of passing a callback.
        let tick_events = events.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            loop {
                ticker.tick().await;
                if tick_events.send(Event::Tick).is_err() {
                    return;
                }
            }
        });

        // The loop doesn't send events to itself, so it drops its own sender.
        // (The ticker never stops, so the channel never closes; the loop
        // ends through the deadline below instead.)
        drop(events);

        // `Box::new(SystemClock)` puts the real clock on the heap, so the
        // gateway can hold it as "some Clock" (see `clock.rs`).
        let mut gateway = Gateway::new(
            tools,
            self.config.agents,
            &self.agent,
            Box::new(SystemClock),
            self.config.naka.approval_timeout_ms(),
        );
        // Tools the agent's rules don't mention are left out of its list.
        let hidden = total_tools - gateway.visible_tools().len();
        self.logger.info(
            "proxy.tools.listed",
            &format!(
                "agent [{}] sees [{}] tools; [{hidden}] hidden because its rules don't allow them",
                self.agent,
                total_tools - hidden
            ),
        );
        let mut stdout = tokio::io::stdout();
        let mut running = children.len();
        // Set once the agent hangs up: how long servers have left to finish.
        let mut deadline: Option<Instant> = None;

        loop {
            // Wait for the next event, or for the deadline if there is one.
            let next = match deadline {
                None => inbox.recv().await,
                Some(deadline) => match tokio::time::timeout_at(deadline, inbox.recv()).await {
                    Ok(next) => next,
                    Err(_) => break,
                },
            };
            let Some(event) = next else {
                break;
            };

            let steps = match event {
                Event::FromAgent(line) => gateway.from_agent(&line),
                Event::FromServer { server, line } => gateway.from_server(&server, &line),
                Event::ServerClosed { server } => {
                    running -= 1;
                    self.logger.info(
                        "proxy.server.stopped",
                        &format!("server [{server}] stopped"),
                    );
                    gateway.server_closed(&server)
                }
                Event::Tick => gateway.expire_held(),
                Event::AgentClosed => {
                    // The agent is finished. Give the servers a moment to
                    // answer calls already sent; below, once nothing is
                    // waiting, Naka closes their stdin.
                    deadline = Some(Instant::now() + SHUTDOWN_GRACE);
                    Vec::new()
                }
            };

            for step in steps {
                match step {
                    Step::ToAgent(line) => write_line(&mut stdout, &line).await,
                    Step::ToServer { server, line } => {
                        // `get_mut` borrows the pipe out of the map so we can
                        // write to it. None if it's already closed.
                        if let Some(stdin) = stdins.get_mut(&server)
                            && stdin
                                .write_all(format!("{line}\n").as_bytes())
                                .await
                                .is_ok()
                        {
                            let _ = stdin.flush().await;
                        }
                    }
                    Step::Log(record) => {
                        // A failed log write shouldn't cut the agent off.
                        if let Err(e) = log.write(&record).await {
                            self.logger.error(
                                "proxy.log.failed",
                                &format!(
                                    "could not write log [{}]: [{e}]",
                                    self.log_path.display()
                                ),
                            );
                        }
                    }
                }
            }

            if deadline.is_some() {
                // Closing a server's stdin is how the MCP spec asks a stdio
                // server to stop. Some servers stop at once, dropping calls
                // they were still working on, so wait until no call is
                // waiting. `clear` drops every pipe in the map, closing them.
                if !gateway.has_waiting_calls() {
                    stdins.clear();
                }
                // With a tick every second, `timeout_at` above rarely fires,
                // so check the deadline here too.
                let out_of_time = match deadline {
                    Some(end) => Instant::now() >= end,
                    None => false,
                };
                if running == 0 || out_of_time {
                    break;
                }
            }
        }

        // Any server still running after the grace period is stopped.
        for (id, mut child) in children {
            if let Ok(None) = child.try_wait() {
                self.logger.info(
                    "proxy.server.killed",
                    &format!("server [{id}] did not stop in time, so Naka stopped it"),
                );
                let _ = child.kill().await;
            }
        }
        // Remove any container still there. Happens on its own when
        // `containers` goes out of scope; written out so it's easy to see.
        drop(containers);
        Ok(())
    }
}

/// Writes one line to the agent. If the agent has gone away the write
/// fails; there's nobody left to tell, so we carry on quietly.
async fn write_line(stdout: &mut Stdout, line: &str) {
    if stdout
        .write_all(format!("{line}\n").as_bytes())
        .await
        .is_ok()
    {
        let _ = stdout.flush().await;
    }
}
