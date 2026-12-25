//! The tool table: one list of tools built from every server, and the way
//! back from a tool's name to the server that owns it.
//!
//! Two servers can both have a tool called `search`. So the agent sees each
//! tool with its server's ID in front, joined by a double underscore
//! (ADR 0006, in `docs/decisions/0006-tool-naming.md`):
//!
//! ```text
//! server "files", tool "read_text_file"  ->  agent sees "files__read_text_file"
//! server "github", tool "search"         ->  agent sees "github__search"
//! ```
//!
//! When a call comes in, Naka looks the name up here to find the server and
//! the tool's real name. It looks it up in a table, never by splitting the
//! name at `__`, because tool names can contain underscores too.

use std::collections::BTreeMap;

use serde_json::Value;

/// The longest tool name every major AI model accepts (ADR 0006).
const MAX_EXPOSED_LEN: usize = 64;

/// Why a server's tools couldn't join the table. Naka refuses to start
/// then, rather than guess (ADR 0006).
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ToolTableError {
    #[error("server [{server}] listed a tool with no name")]
    NoName { server: String },
    #[error("tool [{name}] from server [{server}] is longer than {MAX_EXPOSED_LEN} characters")]
    TooLong { name: String, server: String },
    #[error("two tools would both be called [{name}]; rename a server ID in naka.toml")]
    Clash { name: String },
}

/// Where a tool really lives.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// The server ID from naka.toml, such as `files`.
    pub server: String,
    /// The tool's own name on that server, such as `read_text_file`.
    pub tool: String,
}

impl Route {
    /// How rules in naka.toml name this tool: `files/read_text_file`.
    pub fn rule_key(&self) -> String {
        format!("{}/{}", self.server, self.tool)
    }
}

/// Every tool from every server, under the names the agent sees.
#[derive(Debug, Default, Clone)]
pub struct ToolTable {
    /// Agent-facing name -> where it really lives.
    routes: BTreeMap<String, Route>,
    /// The tool descriptions to hand the agent for `tools/list`, renamed.
    listing: Vec<Value>,
}

impl ToolTable {
    /// An empty table. Fill it with [`ToolTable::add_server`].
    pub fn new() -> ToolTable {
        ToolTable::default()
    }

    /// Adds one server's tools, as that server listed them. Refuses (with a
    /// sentence saying why) if a name is too long or would clash with a
    /// tool already in the table; ADR 0006 says Naka refuses to start then,
    /// rather than guess.
    pub fn add_server(&mut self, server: &str, tools: &[Value]) -> Result<(), ToolTableError> {
        for tool in tools {
            let Some(name) = tool["name"].as_str() else {
                return Err(ToolTableError::NoName {
                    server: server.to_string(),
                });
            };
            let exposed = exposed_name(server, name);
            if exposed.len() > MAX_EXPOSED_LEN {
                return Err(ToolTableError::TooLong {
                    name: exposed,
                    server: server.to_string(),
                });
            }
            // `contains_key` before `insert`: a clash is an error, not an
            // overwrite. (A Java `Map.put` would silently replace the first.)
            if self.routes.contains_key(&exposed) {
                return Err(ToolTableError::Clash { name: exposed });
            }
            self.routes.insert(
                exposed.clone(),
                Route {
                    server: server.to_string(),
                    tool: name.to_string(),
                },
            );

            // Copy the server's description of the tool, and change only
            // its name. `clone` makes a full copy of the JSON, so the
            // server's original list stays as it was.
            let mut renamed = tool.clone();
            renamed["name"] = Value::String(exposed);
            self.listing.push(renamed);
        }
        Ok(())
    }

    /// Where the tool the agent called really lives, or None if no server
    /// has a tool by that name.
    pub fn route(&self, exposed: &str) -> Option<&Route> {
        self.routes.get(exposed)
    }

    /// Every tool, renamed, ready to send as the `tools/list` result.
    pub fn listing(&self) -> &[Value] {
        &self.listing
    }

    /// How many tools came from `server`.
    pub fn count_for(&self, server: &str) -> usize {
        let mut count = 0;
        for route in self.routes.values() {
            if route.server == server {
                count += 1;
            }
        }
        count
    }
}

/// The name the agent sees: `<server>__<tool>`, with any character the AI
/// models don't accept (anything but letters, digits, `_` and `-`) turned
/// into `_`. So `files` + `read.file` becomes `files__read_file`.
pub fn exposed_name(server: &str, tool: &str) -> String {
    let mut name = String::with_capacity(server.len() + 2 + tool.len());
    name.push_str(server);
    name.push_str("__");
    for c in tool.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            name.push(c);
        } else {
            name.push('_');
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table() -> ToolTable {
        let mut table = ToolTable::new();
        table
            .add_server(
                "files",
                &[
                    json!({ "name": "read_text_file", "description": "Read a file" }),
                    json!({ "name": "search" }),
                ],
            )
            .unwrap();
        table
            .add_server("github", &[json!({ "name": "search" })])
            .unwrap();
        table
    }

    #[test]
    fn same_tool_name_on_two_servers_stays_apart() {
        let table = table();
        assert_eq!(table.route("files__search").unwrap().server, "files");
        assert_eq!(table.route("github__search").unwrap().server, "github");
        assert_eq!(table.listing().len(), 3);
    }

    #[test]
    fn routes_back_to_the_real_name_and_keeps_the_description() {
        let table = table();
        let route = table.route("files__read_text_file").unwrap();
        assert_eq!(route.tool, "read_text_file");
        assert_eq!(route.rule_key(), "files/read_text_file");
        assert_eq!(table.listing()[0]["name"], "files__read_text_file");
        assert_eq!(table.listing()[0]["description"], "Read a file");
    }

    #[test]
    fn unknown_names_have_no_route() {
        assert!(table().route("read_text_file").is_none());
    }

    #[test]
    fn replaces_characters_models_refuse() {
        assert_eq!(exposed_name("files", "read.file v2"), "files__read_file_v2");
    }

    #[test]
    fn refuses_a_clash() {
        let mut table = ToolTable::new();
        // "a.b" and "a_b" both become "s__a_b".
        let error = table
            .add_server("s", &[json!({ "name": "a.b" }), json!({ "name": "a_b" })])
            .unwrap_err();
        assert_eq!(
            error,
            ToolTableError::Clash {
                name: "s__a_b".to_string()
            }
        );
    }

    #[test]
    fn refuses_a_name_that_is_too_long() {
        let mut table = ToolTable::new();
        let long = "x".repeat(70);
        assert!(table.add_server("s", &[json!({ "name": long })]).is_err());
    }

    #[test]
    fn counts_tools_per_server() {
        assert_eq!(table().count_for("files"), 2);
        assert_eq!(table().count_for("github"), 1);
    }
}
