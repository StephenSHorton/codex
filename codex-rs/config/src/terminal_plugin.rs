//! Native terminal contributions registered once per local CLI process. Only activated from
//! an enabled, installed plugin with its own service and renderer registrations.
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Extension {
    #[serde(skip)]
    pub id: usize,
    #[serde(skip)]
    pub panel: String,
    #[serde(skip)]
    pub detail: String,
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
    /// Opt in to native terminal origin metadata and turn close notifications.
    pub terminal_context: bool,
    pub automatic_prefix: String,
    /// Exact queue notification to present as an extension event, never a permission signal.
    pub automatic_message: String,
    pub automatic_label: String,
    pub chat_events: std::collections::BTreeMap<String, String>,
    pub chat_labels: std::collections::BTreeMap<String, String>,
    pub chat_accent: String,
    pub chat_card_url: String,
    pub receipt_field: String,
    pub socket: Option<PathBuf>,
    pub sections: Vec<String>,
    pub watch_command: String,
    pub watch: Vec<String>,
    pub links: Vec<[String; 2]>,
}
impl Extension {
    pub fn matches_automatic_message(&self, text: &str) -> bool {
        !self.automatic_prefix.is_empty()
            && text.starts_with(&self.automatic_prefix)
            && text == self.automatic_message
    }
}
// Registrations live for the process. Events and picker callbacks retain a
// stable index even if another thread loads additional plugins later.
static ACTIVE: RwLock<Vec<&'static Extension>> = RwLock::new(Vec::new());
pub fn all() -> Vec<&'static Extension> {
    ACTIVE.read().unwrap_or_else(|e| e.into_inner()).clone()
}
pub fn get(id: usize) -> Option<&'static Extension> {
    ACTIVE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .copied()
}
pub fn by_server(server: &str) -> Option<&'static Extension> {
    all().into_iter().find(|p| p.server == server)
}
pub fn register(root: &Path, owned: impl Fn(&str) -> bool) {
    let Ok(bytes) = std::fs::read(root.join(".codex-plugin/terminal.json")) else {
        return;
    };
    let Ok(mut e) = serde_json::from_slice::<Extension>(&bytes) else {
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
    let mut plugins = ACTIVE.write().unwrap_or_else(|e| e.into_inner());
    if plugins.iter().any(|p| {
        p.command == e.command
            || p.server == e.server
            || p.renderer == e.server
            || p.server == e.renderer
            || p.renderer == e.renderer
    }) {
        return;
    }
    e.id = plugins.len();
    e.panel = format!("terminal_plugin-dashboard-{}", e.command);
    e.detail = format!("terminal_plugin-detail-{}", e.command);
    plugins.push(Box::leak(Box::new(e)));
}
