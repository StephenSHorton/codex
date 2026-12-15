//! One native terminal contribution per local CLI process. Only activated from
//! an enabled, installed plugin with its own service and renderer registrations.
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Extension {
    pub version: u8,
    pub command: String,
    pub description: String,
    pub title: String,
    pub mark: String,
    pub empty_label: String,
    pub counter_label: String,
    pub server: String,
    pub renderer: String,
    pub render_tool: String,
    pub poll: String,
    pub poll_args: Value,
    pub interval_seconds: u64,
    pub queries: Vec<String>,
    pub refresh_after: Vec<String>,
    pub incoming: String,
    pub incoming_field: String,
    pub plan: String,
    pub finished: String,
    pub usage: String,
    pub automatic_prefix: String,
    pub receipt_field: String,
    pub socket: Option<PathBuf>,
    pub sections: Vec<String>,
    pub watch_command: String,
    pub watch: Vec<String>,
    pub links: Vec<[String; 2]>,
}
static ACTIVE: OnceLock<Extension> = OnceLock::new();
pub fn active() -> Option<&'static Extension> {
    ACTIVE.get()
}
pub fn register(root: &Path, owned: impl Fn(&str) -> bool) {
    if active().is_some() {
        return;
    }
    let Ok(bytes) = std::fs::read(root.join(".codex-plugin/terminal.json")) else {
        return;
    };
    let Ok(e) = serde_json::from_slice::<Extension>(&bytes) else {
        return;
    };
    if e.version != 1
        || e.command.is_empty()
        || !e
            .command
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-')
        || !owned(&e.server)
        || !owned(&e.renderer)
        || e.poll.is_empty()
        || e.render_tool.is_empty()
    {
        return;
    }
    let _ = ACTIVE.set(e);
}
pub fn server() -> &'static str {
    active().map_or("", |p| &p.server)
}
