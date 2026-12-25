//! Running an MCP server inside a box: a Docker container that can only see
//! the folders you list, and no network unless you allow it.
//!
//! Naka's rules only see what a call *asks* for. A buggy or hostile server
//! could still read other files, or send data somewhere, once a call reaches
//! it. A container limits what the server itself can touch (ADR 0009).
//!
//! Naka doesn't run containers itself. It writes the `docker run` command
//! from the server's settings in `naka.toml` and starts that instead of the
//! server:
//!
//! ```text
//! [servers.files]                               docker run --rm -i
//! command = "mcp-server-filesystem"               --name naka-1766-files
//! args = ["~/Documents/Workspace"]       ──>      --network none
//! sandbox = "docker"                              --cap-drop ALL
//! sandbox_image = "naka-files"                    --security-opt no-new-privileges
//! sandbox_folders = ["~/Documents/Workspace"]     -v /home/you/Documents/Workspace:/home/you/Documents/Workspace
//!                                                 naka-files
//!                                                 mcp-server-filesystem /home/you/Documents/Workspace
//! ```
//!
//! Each folder appears inside the box at the same path as outside, so paths
//! in tool calls (and Naka's path rules) mean the same thing on both sides.

use serde::{Deserialize, Serialize};

/// Which kind of box (ADR 0009).
///
/// Adding gVisor as a second case made every `match` on this enum stop
/// compiling until it handled gVisor too. That's how Rust makes sure no
/// part of Naka forgets a new kind.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxKind {
    /// A plain Docker container.
    Docker,
    /// A Docker container run by gVisor (`runsc`), which puts its own
    /// kernel between the server and yours, so a hole in the Linux kernel
    /// is much harder to use. Linux only; `runsc` must be installed and
    /// registered with Docker.
    Gvisor,
}

/// What network the box gets.
///
/// `#[default]` marks the case `Network::default()` gives, so a server with
/// a box but no `sandbox_network` line gets no network at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    /// No network: the server can't reach the internet or your local network.
    #[default]
    None,
    /// Docker's usual network: the server can reach the internet.
    Bridge,
}

impl Network {
    /// The word Docker uses for it, for `--network`.
    fn docker_name(self) -> &'static str {
        match self {
            Network::None => "none",
            Network::Bridge => "bridge",
        }
    }
}

/// The name Naka gives a server's container. It holds the run id, so two
/// runs of Naka never pick the same name.
pub fn container_name(run_id: u64, server: &str) -> String {
    format!("naka-{run_id}-{server}")
}

/// The full `docker run` command for a boxed server, program first.
///
/// `folders` and `server_command` must already have `~` expanded: Docker
/// needs full paths, and no shell runs in between to expand them.
pub fn docker_command(
    kind: SandboxKind,
    name: &str,
    image: &str,
    network: Network,
    folders: &[String],
    env_names: &[String],
    server_command: &[String],
) -> Vec<String> {
    let mut command = vec![
        "docker".to_string(),
        "run".to_string(),
        // Delete the container when the server exits.
        "--rm".to_string(),
        // Keep stdin open: that's the MCP channel to the server.
        "-i".to_string(),
        "--name".to_string(),
        name.to_string(),
        "--network".to_string(),
        network.docker_name().to_string(),
        // Drop the special powers Linux gives processes (such as changing
        // file owners or the network), and don't let the server gain any.
        "--cap-drop".to_string(),
        "ALL".to_string(),
        "--security-opt".to_string(),
        "no-new-privileges".to_string(),
    ];
    // gVisor is a different "runtime" for the same `docker run`.
    if kind == SandboxKind::Gvisor {
        command.push("--runtime".to_string());
        command.push("runsc".to_string());
    }
    for folder in folders {
        command.push("-v".to_string());
        command.push(format!("{folder}:{folder}"));
    }
    // `-e NAME` with no value: Docker copies NAME from its own
    // environment, which Naka sets. The value never appears on the command
    // line, where other users on the computer could see it.
    for name in env_names {
        command.push("-e".to_string());
        command.push(name.clone());
    }
    command.push(image.to_string());
    for part in server_command {
        command.push(part.clone());
    }
    command
}

/// Makes sure a server's container is gone when Naka stops, however it
/// stops.
///
/// This uses `Drop`, a trait Rust calls on a value at the moment it goes
/// away: when its owner ends, or when the program unwinds from a crash. It
/// works like Java's try-with-resources or a `finally` block, but you can't
/// forget to write it: wherever the guard goes away, the clean-up runs.
///
/// Why it's needed: stopping the `docker` program doesn't always stop the
/// container it started, so a stuck server could keep running in the
/// background after Naka has gone.
#[derive(Debug)]
pub struct ContainerGuard {
    name: String,
}

impl ContainerGuard {
    pub fn new(name: String) -> ContainerGuard {
        ContainerGuard { name }
    }
}

impl Drop for ContainerGuard {
    fn drop(&mut self) {
        // `docker rm -f` stops and deletes it. If the container already
        // exited, Docker says it doesn't exist; that's fine, so the result
        // is ignored. This is the plain (blocking) std version of
        // `Command`, because `drop` can't be async.
        let _ = std::process::Command::new("docker")
            .args(["rm", "-f", &self.name])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_docker_command() {
        let command = docker_command(
            SandboxKind::Docker,
            "naka-7-files",
            "naka-files",
            Network::None,
            &["/home/ada/Work".to_string()],
            &[],
            &[
                "mcp-server-filesystem".to_string(),
                "/home/ada/Work".to_string(),
            ],
        );
        assert_eq!(
            command.join(" "),
            "docker run --rm -i --name naka-7-files --network none \
             --cap-drop ALL --security-opt no-new-privileges \
             -v /home/ada/Work:/home/ada/Work \
             naka-files mcp-server-filesystem /home/ada/Work"
        );
    }

    #[test]
    fn no_network_unless_asked() {
        assert_eq!(Network::default(), Network::None);
        let command = docker_command(
            SandboxKind::Docker,
            "n",
            "img",
            Network::Bridge,
            &[],
            &[],
            &["s".to_string()],
        );
        assert!(command.join(" ").contains("--network bridge"));
    }

    #[test]
    fn names_containers_by_run_and_server() {
        assert_eq!(container_name(1766, "files"), "naka-1766-files");
    }
}

#[cfg(test)]
mod gvisor_tests {
    use super::*;

    #[test]
    fn gvisor_adds_the_runsc_runtime() {
        let command = docker_command(
            SandboxKind::Gvisor,
            "n",
            "img",
            Network::None,
            &[],
            &[],
            &["s".to_string()],
        );
        let joined = command.join(" ");
        assert!(joined.contains("--runtime runsc"), "{joined}");
        assert!(joined.contains("--network none"), "{joined}");
    }
}
