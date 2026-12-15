//! Personal Hearth footer and panel. All requests use the displayed thread's
//! existing MCP connection. Refreshes never queue a model turn or read the inbox.
use super::*;
use codex_app_server_client::AppServerRequestHandle;
use codex_app_server_protocol::{
    ClientRequest, McpServerToolCallParams, McpServerToolCallResponse, RequestId,
};
use ratatui::style::{Color, Stylize};
use ratatui::text::Line;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;
use uuid::Uuid;

const PANEL: &str = "hearth-dashboard";
const DETAIL: &str = "hearth-detail";
type Rows = Vec<Value>;
fn text(v: &Value, key: &str) -> String {
    v[key]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect()
}
fn blocks(content: &[Value]) -> Rows {
    content
        .iter()
        .filter_map(|v| v["text"].as_str())
        .map(|s| serde_json::from_str(s).unwrap_or_else(|_| json!({"text":s})))
        .collect()
}
#[derive(Default, Clone, Debug)]
pub(crate) struct Badge {
    count: Option<u64>,
    name: String,
    messages: u64,
    held: bool,
    lead: String,
    accent: Value,
    rose: bool,
    pulse: Option<Instant>,
    error: bool,
}
impl Badge {
    fn update(&mut self, row: &Value, opened: bool) {
        let Some(n) = row["count"].as_u64() else {
            self.error = true;
            return;
        };
        self.error = false;
        self.rose = !opened
            && self
                .count
                .is_some_and(|old| n > old || (old == n && self.rose));
        self.count = Some(n);
        let session = &row["codex"];
        if session.is_object() {
            self.name = text(session, "name");
            let messages = session["messages"].as_u64().unwrap_or(0);
            if messages > self.messages {
                self.pulse = Some(Instant::now())
            }
            self.messages = messages;
            self.held = session["held"].as_bool().unwrap_or(false);
        }
        let claims = &row["claims"];
        self.accent = if claims["accent"].is_object() {
            claims["accent"].clone()
        } else {
            session["accent"].clone()
        };
        let mut labels = vec![];
        if claims["super"] == true {
            labels.push("Super Lead".to_string());
        }
        if let Some(list) = claims["projects"].as_array() {
            if list.len() > 2 {
                labels.push(format!("{} projects", list.len()))
            } else {
                labels.extend(
                    list.iter()
                        .map(|v| text(&json!({"name":v}), "name"))
                        .filter(|s| !s.is_empty()),
                );
            }
        }
        self.lead = labels.join(", ");
    }
    fn color(&self) -> Color {
        let light = crate::terminal_palette::default_bg()
            .map(|(r, g, b)| u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 128000)
            .unwrap_or(self.accent["mode"] == "light");
        let hex = text(&self.accent, if light { "light" } else { "dark" });
        let n = hex
            .strip_prefix('#')
            .and_then(|x| x.get(..6))
            .and_then(|x| u32::from_str_radix(x, 16).ok())
            .unwrap_or(0xe2703a);
        Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
    }
    pub(crate) fn pulsing(&self) -> bool {
        self.pulse
            .is_some_and(|t| t.elapsed() < Duration::from_millis(2100))
    }
    pub(crate) fn line(&self, width: u16) -> Line<'static> {
        let color = self.color();
        let mut mark = color;
        if self.pulsing()
            && let Some(t) = self.pulse
            && let Color::Rgb(r, g, b) = color
        {
            let k = (t.elapsed().as_secs_f32() * 1.496).sin() * 0.55;
            let lift = |c: u8| c + ((255 - c) as f32 * k) as u8;
            mark = Color::Rgb(lift(r), lift(g), lift(b));
        }
        let mut line = Line::from("⛩".fg(mark));
        if width < 40 {
            return line;
        }
        let mut tail = Line::default();
        if self.messages > 0 {
            tail.push_span(format!(" {}", self.messages).fg(color).bold());
        }
        if self.error {
            tail.push_span(" · disconnected".dim())
        } else if let Some(n) = self.count.filter(|n| *n > 0) {
            tail.push_span(" · ".dim());
            tail.push_span(
                format!("{n}{}", if self.rose { "↑" } else { "" })
                    .fg(color)
                    .bold(),
            );
            tail.push_span(if self.rose {
                " waiting".fg(color)
            } else {
                " waiting".dim()
            });
        }
        if self.held {
            tail.push_span(" ⏸".dim());
        }
        let name = if self.name.is_empty() {
            "no name"
        } else {
            &self.name
        };
        let budget = (width as usize).saturating_sub(9);
        if name.width() + tail.width() + 2 <= budget {
            line.push_span(format!(" {name}").dim());
        }
        if tail.width() + line.width() <= budget {
            line.extend(tail.spans);
        }
        if !self.lead.is_empty() && self.lead.width() + line.width() + 3 <= budget {
            line.push_span(" · ".dim());
            line.push_span(self.lead.clone().fg(color));
        }
        line
    }
}
#[derive(Default)]
pub(super) struct State {
    badge: Badge,
    timer: Option<Uuid>,
    serial: u64,
    recent: Rows,
    data: Dashboard,
}
#[derive(Default, Debug)]
pub(crate) struct Dashboard {
    status: Value,
    waiting: Rows,
    messages: Rows,
    cards: Rows,
    errors: Vec<String>,
}
#[derive(Clone, Debug)]
pub(crate) struct Action {
    label: String,
    tool: &'static str,
    args: Value,
    input: Option<&'static str>,
}
#[derive(Debug)]
pub(crate) enum Event {
    Poll(Uuid),
    Refresh(bool),
    Updated(u64, Result<Value, String>, Option<Box<Dashboard>>),
    Detail(String, Value),
    Confirm(Action),
    Execute(Action),
    Done(Result<Rows, String>),
}
async fn call(
    handle: &AppServerRequestHandle,
    id: ThreadId,
    tool: &str,
    args: Value,
) -> Result<Rows, String> {
    let request = ClientRequest::McpServerToolCall {
        request_id: RequestId::String(format!("hearth-{}", Uuid::new_v4())),
        params: McpServerToolCallParams {
            thread_id: id.to_string(),
            server: "hearth".into(),
            environment_id: None,
            tool: tool.into(),
            arguments: Some(args),
            meta: None,
        },
    };
    let response: McpServerToolCallResponse =
        tokio::time::timeout(Duration::from_secs(20), handle.request_typed(request))
            .await
            .map_err(|_| format!("{tool} timed out"))?
            .map_err(|e| e.to_string())?;
    let rows = blocks(&response.content);
    if response.is_error == Some(true) || rows.first().is_some_and(|v| v["ok"] == false) {
        return Err(response
            .content
            .first()
            .map(|v| text(v, "text"))
            .unwrap_or_else(|| format!("{tool} failed")));
    }
    Ok(rows)
}
impl Dashboard {
    async fn load(h: &AppServerRequestHandle, id: ThreadId) -> Self {
        let (s, w, m, c) = tokio::join!(
            call(h, id, "status", json!({})),
            call(h, id, "waiting", json!({})),
            call(h, id, "for_me", json!({})),
            call(h, id, "cards", json!({}))
        );
        let mut errors = vec![];
        let mut get = |r: Result<Rows, String>| {
            r.unwrap_or_else(|e| {
                errors.push(e);
                vec![]
            })
        };
        let status = get(s)
            .into_iter()
            .find(|v| v["ok"] == true)
            .unwrap_or_default();
        let waiting = get(w);
        let messages = get(m)
            .into_iter()
            .flat_map(|v| v["messages"].as_array().cloned().unwrap_or_default())
            .collect();
        let cards = get(c);
        Self {
            status,
            waiting,
            messages,
            cards,
            errors,
        }
    }
}
impl ChatWidget {
    fn paint_hearth(&mut self) {
        self.bottom_pane.set_hearth_badge(self.hearth.badge.clone());
    }
    pub(super) fn set_hearth_connection(&mut self, ready: bool) {
        self.bottom_pane.set_hearth_ready(ready);
        if !ready {
            self.hearth.timer = None;
            return;
        }
        if self.hearth.timer.is_none()
            && let Some(id) = self.thread_id()
        {
            let token = Uuid::new_v4();
            self.hearth.timer = Some(token);
            self.app_event_tx
                .send(AppEvent::Hearth(id, Event::Poll(token)));
        }
    }
    pub(super) fn hearth_tool_finished(&mut self, tool: &str, content: &[Value]) {
        if self.hearth.timer.is_none() {
            return;
        }
        if tool == "codex_inbox" {
            for row in blocks(content) {
                if let Some(messages) = row["messages"].as_array()
                    && !messages.is_empty()
                {
                    self.hearth.badge.pulse = Some(Instant::now());
                    self.hearth.recent.extend(messages.iter().cloned());
                    let n = self.hearth.recent.len().saturating_sub(5);
                    self.hearth.recent.drain(..n);
                    self.paint_hearth();
                }
            }
        }
        if matches!(
            tool,
            "take_name" | "codex_inbox" | "answer" | "act" | "seen" | "claim" | "leave"
        ) && let Some(id) = self.thread_id()
        {
            self.app_event_tx
                .send(AppEvent::Hearth(id, Event::Refresh(false)));
        }
    }
    pub(super) fn open_hearth(&mut self) {
        self.hearth.badge.rose = false;
        self.paint_hearth();
        let panel = self.hearth_panel(true);
        self.show_selection_view(panel);
        if let Some(id) = self.thread_id() {
            self.app_event_tx
                .send(AppEvent::Hearth(id, Event::Refresh(true)));
        }
    }
    pub(crate) fn hearth_event(&mut self, id: ThreadId, event: Event, h: AppServerRequestHandle) {
        let tx = self.app_event_tx.clone();
        match event {
            Event::Poll(token) => {
                if self.hearth.timer != Some(token) {
                    return;
                }
                let later = tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    later.send(AppEvent::Hearth(id, Event::Poll(token)));
                });
                self.hearth_event(id, Event::Refresh(false), h);
            }
            Event::Refresh(full) => {
                self.hearth.serial += 1;
                let seq = self.hearth.serial;
                tokio::spawn(async move {
                    let (count, panel) =
                        tokio::join!(call(&h, id, "waiting", json!({"count":true})), async {
                            if full {
                                Some(Box::new(Dashboard::load(&h, id).await))
                            } else {
                                None
                            }
                        });
                    let count = count.and_then(|v| {
                        v.into_iter()
                            .find(|r| r["count"].is_u64())
                            .ok_or_else(|| "Waiting count unavailable".into())
                    });
                    tx.send(AppEvent::Hearth(id, Event::Updated(seq, count, panel)));
                });
            }
            Event::Updated(seq, count, panel) => {
                if self.hearth.timer.is_none() {
                    return;
                }
                if seq == self.hearth.serial {
                    if let Ok(row) = count {
                        self.hearth.badge.update(&row, panel.is_some());
                    } else {
                        self.hearth.badge.error = true
                    }
                    self.paint_hearth();
                }
                if let Some(panel) = panel {
                    self.hearth.data = *panel;
                    let params = self.hearth_panel(false);
                    self.replace_selection_view_if_present(PANEL, params);
                }
            }
            Event::Detail(kind, row) => self.hearth_detail(id, &kind, &row),
            Event::Confirm(action) => self.hearth_confirm(id, action),
            Event::Execute(action) => {
                self.bottom_pane.dismiss_active_view_if_id(DETAIL);
                tokio::spawn(async move {
                    let result = call(&h, id, action.tool, action.args).await;
                    tx.send(AppEvent::Hearth(id, Event::Done(result)));
                });
            }
            Event::Done(result) => {
                if let Err(error) = result {
                    self.add_error_message(error);
                } else {
                    self.hearth_event(
                        id,
                        Event::Refresh(self.selected_index_for_present_view(PANEL).is_some()),
                        h,
                    );
                }
            }
        }
    }
}
fn link(name: &str, url: String) -> SelectionItem {
    SelectionItem {
        name: name.into(),
        description: Some("Open in Hearth".into()),
        dismiss_on_select: true,
        actions: vec![Box::new(move |tx| {
            tx.send(AppEvent::OpenUrlInBrowser { url: url.clone() })
        })],
        ..Default::default()
    }
}
fn item(
    id: ThreadId,
    name: String,
    description: String,
    event: impl Fn() -> Event + Send + Sync + 'static,
) -> SelectionItem {
    SelectionItem {
        name,
        description: Some(description),
        dismiss_on_select: false,
        actions: vec![Box::new(move |tx| tx.send(AppEvent::Hearth(id, event())))],
        ..Default::default()
    }
}
fn field(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|key| text(v, key))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}
fn action(
    id: ThreadId,
    label: &str,
    tool: &'static str,
    args: Value,
    input: Option<&'static str>,
) -> SelectionItem {
    let a = Action {
        label: label.into(),
        tool,
        args,
        input,
    };
    item(
        id,
        label.into(),
        input.unwrap_or("Review").into(),
        move || Event::Confirm(a.clone()),
    )
}
fn moves(id: ThreadId, kind: &str, r: &Value) -> Vec<SelectionItem> {
    let mut items = vec![];
    let card = text(r, "ref");
    let act = |label: &str, key: &str, args: Value, input| {
        action(id, label, "act", json!({"action":key,"args":args}), input)
    };
    if kind == "Message" && r["n"].is_number() && r["thread"].is_string() {
        items.push(action(
            id,
            "Mark seen",
            "seen",
            json!({"thread":r["thread"],"n":r["n"]}),
            None,
        ));
    }
    if kind == "Waiting" {
        match r["what"].as_str().unwrap_or_default() {
            "question" if !card.is_empty() && r["question"].is_number() => {
                for opt in r["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|o| o["option"].is_number())
                {
                    let label = format!(
                        "{}  {}{}",
                        opt["option"],
                        text(opt, "label"),
                        if opt["recommended"] == true {
                            " (recommended)"
                        } else {
                            ""
                        }
                    );
                    items.push(action(
                        id,
                        &label,
                        "answer",
                        json!({"card":card,"question":r["question"],"option":opt["option"]}),
                        None,
                    ));
                }
                items.push(action(
                    id,
                    "Reply",
                    "answer",
                    json!({"card":card,"question":r["question"]}),
                    Some("Your answer"),
                ));
            }
            "land_it" | "is_this_done" => {
                let check = field(r, &["check", "id"]);
                if !check.is_empty() {
                    items.push(act(
                        if r["what"] == "land_it" {
                            "Land it"
                        } else {
                            "Done"
                        },
                        "decide_check",
                        json!({"p_check":check,"p_verdict":"done"}),
                        None,
                    ));
                    items.push(act(
                        "Not done",
                        "decide_check",
                        json!({"p_check":check,"p_verdict":"not_done"}),
                        Some("What is not done"),
                    ));
                }
            }
            "block" if !card.is_empty() => {
                items.push(act("I did it", "block_done", json!({"p_card":card}), None))
            }
            "blocker" if r["id"].is_string() => items.push(act(
                "Handled",
                "blocker_seen",
                json!({"p_comment":r["id"]}),
                None,
            )),
            _ => {}
        }
    }
    if kind == "Card"
        && !card.is_empty()
        && !matches!(r["state"].as_str(), Some("done" | "canceled"))
    {
        if r["state"] == "not_yet" {
            items.push(act("Start", "start_card", json!({"p_card":card}), None));
        }
        if matches!(
            r["state"].as_str(),
            Some("working" | "needs_answer" | "waiting" | "paused")
        ) {
            if r["paused"] == true && r["paused_all"] != true {
                items.push(act(
                    "Carry on",
                    "pause_card",
                    json!({"p_card":card,"p_pause":false}),
                    None,
                ));
            } else if r["state"] == "working" && r["paused"] != true {
                items.push(act(
                    "Pause",
                    "pause_card",
                    json!({"p_card":card,"p_pause":true}),
                    None,
                ));
            }
            items.push(act("Stop", "stop_card", json!({"p_card":card}), None));
        }
        items.push(act(
            "Comment",
            "add_comment",
            json!({"p_card":card}),
            Some("Your comment"),
        ));
        items.push(act(
            "Cancel card",
            "cancel_card",
            json!({"p_card":card}),
            Some("Reason for cancelling"),
        ));
    }
    items
}
impl ChatWidget {
    fn hearth_panel(&self, loading: bool) -> SelectionViewParams {
        let d = &self.hearth.data;
        let mut items = vec![];
        let b = &self.hearth.badge;
        let name = if b.name.is_empty() {
            "no name"
        } else {
            b.name.as_str()
        };
        let mut subtitle = vec![name.to_string()];
        if let Some(n) = b.count {
            subtitle.push(format!("{n} waiting"))
        }
        if !b.lead.is_empty() {
            subtitle.push(b.lead.clone())
        }
        if let Some(c) = d.status["computer"].as_str() {
            subtitle.push(c.to_string());
        }
        if b.held || d.status["your_sessions_paused"] == true {
            subtitle.push("Paused".into())
        }
        if loading {
            subtitle.push("Refreshing…".into())
        }
        if !d.errors.is_empty() {
            subtitle.push(d.errors.join(" · "))
        }
        if let Some(id) = self.thread_id() {
            items.push(item(
                id,
                "Refresh".into(),
                "Check Hearth now".into(),
                || Event::Refresh(true),
            ));
            if b.name.is_empty() {
                items.push(action(
                    id,
                    "Take a name",
                    "take_name",
                    json!({}),
                    Some("Session name"),
                ));
            }
            let mut rows = |label: &'static str, rows: &[Value]| {
                for row in rows {
                    let title = field(
                        row,
                        &["text", "need", "title", "card_title", "why", "label"],
                    );
                    let reference = field(row, &["ref", "from", "thread"]);
                    let state = field(row, &["state", "what"]).replace('_', " ");
                    let row = row.clone();
                    items.push(item(
                        id,
                        format!("{label}  {reference}"),
                        if state.is_empty() {
                            title
                        } else {
                            format!("{state} · {title}")
                        },
                        move || Event::Detail(label.into(), row.clone()),
                    ));
                }
            };
            rows("Message", &d.messages);
            rows("Waiting", &d.waiting);
            rows(
                "Recent",
                &self
                    .hearth
                    .recent
                    .iter()
                    .rev()
                    .filter(|m| !d.messages.iter().any(|v| v["id"] == m["id"]))
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            rows("Card", &d.cards);
        }
        items.push(link("Home", "https://app.hearth.cards/".into()));
        items.push(link("Talk", "https://app.hearth.cards/talk".into()));
        SelectionViewParams {
            view_id: Some(PANEL),
            title: Some("⛩ Hearth".into()),
            subtitle: Some(subtitle.join(" · ")),
            items,
            footer_hint: Some(standard_popup_hint_line()),
            ..SelectionViewParams::picker()
        }
    }
    fn hearth_detail(&mut self, id: ThreadId, kind: &str, r: &Value) {
        let mut items = moves(id, kind, r);
        let reference = field(r, &["ref", "from", "thread"]);
        if let Some((repo, num)) = reference.split_once('#')
            && repo.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && num.parse::<u64>().is_ok()
        {
            items.push(link(
                "Open card",
                format!("https://app.hearth.cards/card/{repo}/{num}"),
            ));
        }
        let mut body = vec![];
        for key in [
            "card_title",
            "title",
            "text",
            "need",
            "why",
            "context",
            "steps",
            "then",
            "at",
        ] {
            let s = text(r, key);
            if !s.is_empty() && !body.contains(&s) {
                body.push(s)
            }
        }
        let failed = &r["failed_check"];
        if let Some(tail) = failed["tail"].as_str() {
            body.push(text(failed, "command"));
            body.extend(
                tail.lines()
                    .rev()
                    .take(8)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(|s| s.chars().filter(|c| !c.is_control()).collect()),
            );
        }
        items.push(SelectionItem {
            name: "Back".into(),
            dismiss_on_select: true,
            ..Default::default()
        });
        self.show_selection_view(SelectionViewParams {
            view_id: Some(DETAIL),
            title: Some(format!("{kind} · {reference}")),
            subtitle: Some(body.join("\n")),
            items,
            footer_hint: Some(standard_popup_hint_line()),
            ..SelectionViewParams::picker()
        });
    }
    fn hearth_confirm(&mut self, id: ThreadId, a: Action) {
        if let Some(prompt) = a.input {
            let tx = self.app_event_tx.clone();
            self.bottom_pane.show_text_prompt(CustomPromptView::new(
                a.label.clone(),
                prompt.into(),
                String::new(),
                None,
                Box::new(move |words| {
                    let words = words.trim();
                    if words.is_empty() {
                        return;
                    }
                    let mut a = a.clone();
                    match a.tool {
                        "take_name" => a.args["name"] = json!(words),
                        "answer" => a.args["words"] = json!(words),
                        _ => {
                            let key = if a.args["action"] == "add_comment" {
                                "p_text"
                            } else {
                                "p_reason"
                            };
                            a.args["args"][key] = json!(words);
                        }
                    }
                    a.input = None;
                    tx.send(AppEvent::Hearth(id, Event::Confirm(a)));
                }),
            ));
            return;
        }
        let context = field(&a.args, &["card", "name", "thread"]);
        let target = if context.is_empty() {
            field(&a.args["args"], &["p_card", "p_check"])
        } else {
            context
        };
        let words = [
            text(&a.args, "words"),
            field(&a.args["args"], &["p_text", "p_reason"]),
        ]
        .join(" ");
        let mut yes = item(id, a.label.clone(), target.clone(), move || {
            Event::Execute(a.clone())
        });
        yes.dismiss_on_select = true;
        self.show_selection_view(SelectionViewParams {
            title: Some(format!("Confirm in Hearth · {target}")),
            subtitle: Some(words),
            items: vec![
                SelectionItem {
                    name: "Go back".into(),
                    dismiss_on_select: true,
                    ..Default::default()
                },
                yes,
            ],
            footer_hint: Some(standard_popup_hint_line()),
            ..SelectionViewParams::confirmation()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_footer_tracks_changes_and_acknowledges_on_open() {
        let mut badge = Badge::default();
        let mut data = json!({"count":5,"codex":{"accent":{"light":"#b2de12","dark":"#b2de12"}}});
        badge.update(&data, false);
        let line = badge.line(100);
        assert_eq!(line.to_string(), "⛩ no name · 5 waiting");
        assert_eq!(line.spans[0].style.fg, Some(Color::Rgb(178, 222, 18)));
        assert_eq!(line.spans[3].style.fg, line.spans[0].style.fg);
        data["count"] = json!(6);
        data["codex"] = json!({"name":"Bridge","held":true,"messages":1});
        data["claims"] = json!({"projects":["Studio"]});
        badge.update(&data, false);
        assert!(badge.pulsing());
        assert_eq!(
            badge.line(100).to_string(),
            "⛩ Bridge 1 · 6↑ waiting ⏸ · Studio"
        );
        badge.update(&data, true);
        assert!(!badge.line(100).to_string().contains('↑'));
        assert_eq!(badge.line(24).to_string(), "⛩");
    }

    #[test]
    fn question_choices_include_zero_and_need_card_context() {
        let id = ThreadId::new();
        let mut row =
            json!({"what":"question","question":1,"options":[{"option":0,"label":"First"}]});
        assert!(moves(id, "Waiting", &row).is_empty());
        row["ref"] = json!("test#1");
        assert!(
            moves(id, "Waiting", &row)
                .iter()
                .any(|item| item.name.contains("First"))
        );
        assert!(moves(id, "Message", &row).is_empty());
    }
}
