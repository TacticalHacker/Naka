//! An example Naka rule plugin: mail only to company addresses.
//!
//! Naka calls `check` with one tool call as JSON (see
//! docs/architecture/plugin-interface.md) and reads back a decision. This
//! plugin looks for recipient lists in the arguments (`to`, `cc`, `bcc`)
//! and denies the call if any address isn't at an allowed domain. The
//! domains come from the plugin's `config` in naka.toml:
//!
//! ```toml
//! [[plugins]]
//! name = "company-mail"
//! file = "plugins/company-mail/target/wasm32-unknown-unknown/release/company_mail.wasm"
//! tools = ["mail/send_email"]
//! config = { domains = "example.com,example.org" }
//! ```

use extism_pdk::{FnResult, config, plugin_fn};
use serde_json::{Value, json};

/// `#[plugin_fn]` exports this function from the .wasm file under its own
/// name, and handles moving the input and output across the boundary.
#[plugin_fn]
pub fn check(input: String) -> FnResult<String> {
    let call: Value = serde_json::from_str(&input)?;
    let domains = config::get("domains")?.unwrap_or_default();
    let mut allowed = Vec::new();
    for domain in domains.split(',') {
        let domain = domain.trim().to_lowercase();
        if !domain.is_empty() {
            allowed.push(domain);
        }
    }

    for field in ["to", "cc", "bcc"] {
        for address in addresses(&call["arguments"][field]) {
            let domain = match address.rsplit_once('@') {
                Some((_, domain)) => domain.trim().trim_end_matches('>').to_lowercase(),
                None => String::new(),
            };
            if !allowed.contains(&domain) {
                let reason = format!("{address} is not a company address");
                return Ok(json!({ "decision": "deny", "reason": reason }).to_string());
            }
        }
    }
    Ok(json!({ "decision": "allow" }).to_string())
}

/// A recipient field may be one string ("a@x.com, b@y.com") or a list.
fn addresses(field: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut add = |text: &str| {
        for part in text.split(',') {
            let part = part.trim();
            if !part.is_empty() {
                found.push(part.to_string());
            }
        }
    };
    if let Some(text) = field.as_str() {
        add(text);
    }
    if let Some(list) = field.as_array() {
        for item in list {
            if let Some(text) = item.as_str() {
                add(text);
            }
        }
    }
    found
}
