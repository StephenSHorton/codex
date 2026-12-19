//! A local extension may supply short labels for chat. These are display projections only.
//! Keep the original call, output and prompt for disclosure, raw mode and replay.
use super::activity_preview::clipped_line;
use crate::terminal_hyperlinks::HyperlinkLine;
use crate::terminal_hyperlinks::TerminalHyperlink;
use codex_config::terminal_plugin::Extension;
use ratatui::style::{Color, Stylize};
use ratatui::text::Line;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

fn clean(s: &str) -> String {
    s.chars()
        .take(320)
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn field(row: &Value, key: &str) -> String {
    clean(row[key].as_str().unwrap_or_default())
}

fn color(hex: &str) -> Option<Color> {
    let s = hex.strip_prefix('#')?;
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some(Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

fn accent(p: &Extension) -> Color {
    color(&p.chat_accent).unwrap_or_else(crate::style::accent_color)
}

pub(super) fn wake(p: &Extension, width: u16) -> HyperlinkLine {
    let title = clean(&p.title);
    let label = clean(&p.automatic_label);
    clipped_line(
        Line::from(vec![
            title.fg(accent(p)).bold(),
            "  ".into(),
            label.bold(),
            format!("  ·  /{}", p.command).dim(),
        ]),
        width,
    )
}

// The extension supplies the origin. A received reference can fill only the two
// path segments, never supply its own destination or terminal escape sequences.
fn card_link(template: &str, reference: &str) -> Option<String> {
    let (team, number) = reference.split_once('#')?;
    if team.is_empty()
        || number.is_empty()
        || !team
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        || !number.bytes().all(|c| c.is_ascii_digit())
        || !template.contains("{team}")
        || !template.contains("{number}")
    {
        return None;
    }
    let root = url::Url::parse(template).ok()?;
    let url =
        url::Url::parse(&template.replace("{team}", team).replace("{number}", number)).ok()?;
    (url.scheme() == "https" && url.origin() == root.origin()).then(|| url.to_string())
}

#[derive(Debug)]
struct Event {
    link: Option<String>,
    tag: String,
    reference: String,
    title: String,
    color: Color,
}

impl Event {
    fn new(p: &Extension, m: &Value) -> Self {
        let body = m["text"].as_str().unwrap_or_default();
        let head = &body[..body.floor_char_boundary(512)];
        let tag = p
            .chat_events
            .iter()
            .filter(|(key, _)| !key.is_empty() && head.contains(key.as_str()))
            .max_by_key(|(key, _)| key.len())
            .map(|(_, v)| clean(v))
            .unwrap_or_else(|| field(m, "reason").replace('_', " "));
        let from = field(m, "from");
        let system = m["from_kind"].as_str() == Some(p.server.as_str());
        let tag = if from.is_empty() || system {
            tag
        } else if tag.is_empty() {
            from
        } else {
            format!("{from} · {tag}")
        };
        let title = field(m, "thread_title");
        let light = crate::terminal_palette::default_bg().is_some_and(|(r, g, b)| {
            u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 128000
        });
        let shade = m["look"]["custom"]["--color-accent"][if light { 2 } else { 1 }]
            .as_str()
            .and_then(color)
            .unwrap_or_else(|| accent(p));
        Self {
            tag,
            link: card_link(&p.chat_card_url, &field(m, "thread")),
            reference: field(m, "thread"),
            title: if title.is_empty() && !system {
                clean(body.lines().next().unwrap_or_default())
            } else {
                title
            },
            color: shade,
        }
    }
}

/// Parse structured notice data once at completion, never on every terminal redraw.
#[derive(Debug)]
pub(super) struct Chat {
    title: String,
    accent: Color,
    label: String,
    detail: String,
    incoming: bool,
    events: Vec<Event>,
    empty: bool,
    refused: bool,
}

impl Chat {
    pub(super) fn new(p: &Extension, tool: &str, args: Option<&Value>) -> Option<Self> {
        let args = args.unwrap_or(&Value::Null);
        let action = field(args, "action");
        let label = p
            .chat_labels
            .get(&format!("{tool}.{action}"))
            .or_else(|| p.chat_labels.get(tool))?;
        let mut detail = [
            "/card",
            "/args/p_card",
            "/thread",
            "/topic",
            "/name",
            "/org",
            "/project",
        ]
        .iter()
        .find_map(|k| args.pointer(k).and_then(Value::as_str))
        .map(clean)
        .unwrap_or_default();
        if let Some(verdict) = args.pointer("/args/p_verdict").and_then(Value::as_str) {
            detail = clean(verdict).replace('_', " ");
        } else if detail.is_empty()
            && !action.is_empty()
            && !p.chat_labels.contains_key(&format!("{tool}.{action}"))
        {
            detail = action.replace('_', " ");
        }
        Some(Self {
            title: clean(&p.title),
            accent: accent(p),
            label: clean(label),
            detail,
            incoming: tool == p.incoming,
            events: vec![],
            empty: false,
            refused: false,
        })
    }

    pub(super) fn finish(&mut self, p: &Extension, content: &[Value]) {
        for block in content {
            let Some(raw) = block["text"].as_str() else {
                continue;
            };
            if raw.len() > 1024 * 1024 {
                continue;
            }
            let Ok(row) = serde_json::from_str::<Value>(raw) else {
                continue;
            };
            self.refused |= row["ok"] == false || row["done"] == false || row["error"].is_string();
            if self.incoming
                && let Some(items) = row[&p.incoming_field].as_array()
            {
                self.empty = items.is_empty();
                self.events
                    .extend(items.iter().take(5).map(|m| Event::new(p, m)));
            }
        }
    }

    pub(super) fn refused(&self) -> bool {
        self.refused
    }

    pub(super) fn important(&self) -> bool {
        !self.events.is_empty() || self.refused
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "{}  {}{}",
            self.title,
            self.label,
            if self.detail.is_empty() {
                String::new()
            } else {
                format!(" · {}", self.detail)
            }
        )
    }

    pub(super) fn lines(&self, width: u16, status: Option<bool>) -> Vec<HyperlinkLine> {
        let mut header = vec![
            self.title.clone().fg(self.accent).bold(),
            "  ".into(),
            self.label.clone().bold(),
        ];
        if status == Some(false) || self.refused {
            header.push("  ·  Failed".red().bold());
        } else if status.is_none() {
            header.push("…".dim());
        } else if self.empty && self.events.is_empty() {
            header.push("  ·  No new messages".dim());
        }
        if !self.detail.is_empty() {
            header.push(format!("  ·  {}", self.detail).dim());
        }
        let mut lines = vec![clipped_line(Line::from(header), width)];
        for event in &self.events {
            let mut spans = vec!["  │ ".fg(event.color)];
            if !event.tag.is_empty() {
                spans.push(format!("{}  ", event.tag).bold());
            }
            let offset: usize = spans.iter().map(|span| span.width()).sum();
            if !event.reference.is_empty() {
                spans.push(format!("{}  ", event.reference).fg(event.color).bold());
            }
            spans.push(event.title.clone().into());
            let mut line = clipped_line(Line::from(spans), width);
            let end = offset + event.reference.width();
            if let Some(link) = &event.link
                && end < line.line.width()
            {
                line.hyperlinks
                    .push(TerminalHyperlink::web(offset..end, link.clone()));
            }
            lines.push(line);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Extension {
        serde_json::from_value(json!({
            "title":"◈ Orbit","server":"orbit","command":"orbit",
            "automaticPrefix":"Signal.", "automaticMessage":"Signal. Read the inbox.", "automaticLabel":"Automatic update",
            "chatAccent":"#e2703a", "incoming":"inbox", "incomingField":"messages",
            "chatLabels":{"inbox":"Inbox","act":"Action","act.read":"Read card"},
            "chatEvents":{"is ready":"Ready"},
            "chatCardUrl":"https://example.org/card/{team}/{number}?app=board"
        })).unwrap()
    }

    #[test]
    fn event_summary_preserves_identity_without_printing_instructions() {
        let p = fixture();
        let mut chat = Chat::new(&p, "inbox", None).unwrap();
        let data = json!({"messages":[
            {"thread":"ops#42","from_kind":"orbit","from":"Orbit","thread_title":"Antenna aligned","text":"A card is ready. Secret instructions"},
            {"thread":"ops#43","from":"Alice\u{001b}\u{202e}","thread_title":"Notes","reason":"review"}
        ]});
        chat.finish(&p, &[json!({"text":data.to_string()})]);
        let rows = chat.lines(80, Some(true));
        assert!(chat.important());
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[1].line.to_string(),
            "  │ Ready  ops#42  Antenna aligned"
        );
        assert_eq!(rows[1].hyperlinks.len(), 1);
        assert_eq!(
            rows[2].line.to_string(),
            "  │ Alice · review  ops#43  Notes"
        );
        assert_eq!(
            rows[0].line.spans[0].style.fg,
            Some(Color::Rgb(226, 112, 58))
        );
        for w in [1, 8, 12, 16] {
            let lines = chat.lines(w, Some(true));
            assert!(
                lines
                    .iter()
                    .all(|l| l.line.width() <= w as usize && l.hyperlinks.is_empty())
            );
        }
        assert!(!p.matches_automatic_message("Signal. Discussion"));
        assert!(p.matches_automatic_message("Signal. Read the inbox."));
        assert_eq!(
            wake(&p, 80).line.to_string(),
            "◈ Orbit  Automatic update  ·  /orbit"
        );
    }

    #[test]
    fn actions_require_opt_in_and_refusals_stay_visible() {
        let p = fixture();
        assert!(Chat::new(&p, "unknown", None).is_none());
        let mut chat = Chat::new(
            &p,
            "act",
            Some(&json!({"action":"read","args":{"p_card":"ops#1","p_text":"private"}})),
        )
        .unwrap();
        assert_eq!(chat.summary(), "◈ Orbit  Read card · ops#1");
        chat.finish(&p, &[json!({"text":"{\"ok\":false}"})]);
        assert!(chat.important());
        assert!(
            chat.lines(80, Some(true))[0]
                .line
                .to_string()
                .contains("Failed")
        );
        let mut inbox = Chat::new(&p, "inbox", None).unwrap();
        inbox.finish(&p, &[json!({"text":"{\"messages\":[]}"})]);
        assert!(!inbox.important());
        assert!(
            inbox.lines(80, Some(true))[0]
                .line
                .to_string()
                .contains("No new messages")
        );
    }

    #[test]
    fn card_destinations_cannot_be_supplied_by_a_message() {
        let template = fixture().chat_card_url;
        assert_eq!(
            card_link(&template, "ops#42").as_deref(),
            Some("https://example.org/card/ops/42?app=board")
        );
        for bad in ["../#42", "bad#1?x", "#42", "ops#", "file://x#4"] {
            assert!(card_link(&template, bad).is_none());
        }
        assert!(card_link("file:///{team}/{number}", "ops#4").is_none());
    }
}
