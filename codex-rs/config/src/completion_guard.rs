//! In-process handoff between the embedded worker and its terminal. The index
//! owns no session, so ending a thread drops ephemeral reports and callbacks.
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, Weak};

pub const FILE: &str = "completion-guard.toml";
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: String,
    pub guidance: String,
    pub thorough_reviews: u8,
    pub thorough_continuations: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: "standard".into(),
            guidance: String::new(),
            thorough_reviews: 4,
            thorough_continuations: 4,
        }
    }
}
impl Settings {
    pub fn load(home: &Path) -> Self {
        std::fs::read_to_string(home.join(FILE))
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_else(|| Self {
                mode: "off".into(),
                ..Self::default()
            })
    }
    pub fn limits(&self, mode: &str) -> (u8, u8) {
        match mode {
            "standard" => (2, 2),
            "thorough" => (
                self.thorough_reviews.clamp(3, 12),
                self.thorough_continuations.clamp(3, 12),
            ),
            _ => (0, 0),
        }
    }
}
pub type Listener = Arc<dyn Fn(String, bool) + Send + Sync>;
#[derive(Default)]
pub struct Display {
    pub mode: Option<String>,
    pub revision: u64,
    pub report: String,
    pub listener: Option<Listener>,
    pub connected: bool,
}
pub type Link = Arc<Mutex<Display>>;
pub fn link(thread: String) -> Link {
    static LINKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<Display>>>>> =
        LazyLock::new(Default::default);
    let mut links = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    links.retain(|_, slot| slot.strong_count() > 0);
    if let Some(slot) = links.get(&thread).and_then(Weak::upgrade) {
        return slot;
    }
    let slot = Link::default();
    links.insert(thread, Arc::downgrade(&slot));
    slot
}
