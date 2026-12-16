//! Native terminal plugin surface. All requests use the displayed thread's
//! existing MCP connection. Refreshes never queue a model turn or read the inbox.
mod notice;
use super::*;
use codex_config::terminal_plugin::{Extension, all, get};
pub(crate) use notice::Notices;
fn spec(key: usize) -> &'static Extension {
    static EMPTY: std::sync::LazyLock<Extension> = std::sync::LazyLock::new(|| {
        #[cfg(test)]
        return Extension {
            title: "Example".into(),
            mark: "◆".into(),
            empty_label: "example".into(),
            counter_label: "pending".into(),
            links: vec![["Info".into(), "https://example.org".into()]],
            ..Default::default()
        };
        #[cfg(not(test))]
        Extension::default()
    });
    get(key).unwrap_or(&EMPTY)
}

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

type Rows = Vec<Value>;
fn text(v: &Value, key: &str) -> String {
    clean_text(v[key].as_str().unwrap_or_default())
}
fn clean_text(value: &str) -> String {
    value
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
    notice: Option<notice::Notice>,
    key: usize,
    hidden: bool,
    count: Option<u64>,
    name: String,
    messages: u64,
    held: bool,
    detail: String,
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
        self.hidden = row["hidden"] == true;
        self.error = false;
        self.rose = !opened
            && self
                .count
                .is_some_and(|old| n > old || (old == n && self.rose));
        self.count = Some(n);
        self.name = text(row, "name");
        let messages = row["messages"].as_u64().unwrap_or(0);
        if messages > self.messages {
            self.pulse = Some(Instant::now())
        }
        self.messages = messages;
        self.held = row["held"] == true;
        self.accent = row["accent"].clone();
        // Earlier v1 renderers supplied this optional footer text as "lead".
        self.detail = field(row, &["detail", "lead"]);
    }
    fn color(&self) -> Color {
        let light = crate::terminal_palette::default_bg()
            .map(|(r, g, b)| u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 128000)
            .unwrap_or(self.accent["mode"] == "light");
        let hex = text(&self.accent, if light { "light" } else { "dark" });
        let Some(n) = hex
            .strip_prefix('#')
            .and_then(|x| x.get(..6))
            .and_then(|x| u32::from_str_radix(x, 16).ok())
        else {
            return crate::style::accent_color();
        };
        Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
    }
    pub(crate) fn pulsing(&self) -> bool {
        self.pulse
            .is_some_and(|t| t.elapsed() < Duration::from_millis(2100))
    }
    pub(crate) fn line(&self, width: u16) -> Line<'static> {
        let key = self.key;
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
        let mut line = Line::from(spec(key).mark.as_str().fg(mark));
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
                format!(" {}", spec(key).counter_label).fg(color)
            } else {
                format!(" {}", spec(key).counter_label).dim()
            });
        }
        if self.held {
            tail.push_span(" ⏸".dim());
        }
        let name = if self.name.is_empty() {
            spec(key).empty_label.as_str()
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
        if !self.detail.is_empty() && self.detail.width() + line.width() + 3 <= budget {
            line.push_span(" · ".dim());
            line.push_span(self.detail.clone().fg(color));
        }
        line
    }
}
#[derive(Debug, Clone)]
pub(crate) struct Badges(pub Vec<Badge>);
impl Default for Badges {
    fn default() -> Self {
        Self(vec![Badge::default()])
    }
}
impl Badges {
    pub(crate) fn pulsing(&self) -> bool {
        self.0.iter().any(Badge::pulsing)
    }
    pub(crate) fn layout(&self, width: u16) -> (Line<'static>, Vec<(usize, u16, u16)>) {
        let mut line = Line::default();
        let mut hits = vec![];
        let share = usize::from(width) / self.0.len().max(1);
        for badge in &self.0 {
            let part = badge.line(share as u16);
            let start = line.width() + if hits.is_empty() { 0 } else { 2 };
            let end = start + part.width();
            if end > usize::from(width) {
                break;
            }
            if start > 0 {
                line.push_span("  ");
            }
            line.extend(part.spans);
            hits.push((badge.key, start as u16, end as u16));
        }
        (line, hits)
    }
}
#[derive(Default)]
pub(super) struct Slots(Vec<State>);
impl Slots {
    fn ensure(&mut self, key: usize) {
        while self.0.len() <= key {
            let mut state = State::default();
            state.badge.key = self.0.len();
            self.0.push(state);
        }
    }
    pub(super) fn forget_quota(&mut self) {
        for s in &mut self.0 {
            s.forget_quota()
        }
    }
}
impl std::ops::Index<usize> for Slots {
    type Output = State;
    fn index(&self, k: usize) -> &State {
        &self.0[k]
    }
}
impl std::ops::IndexMut<usize> for Slots {
    fn index_mut(&mut self, k: usize) -> &mut State {
        self.ensure(k);
        &mut self.0[k]
    }
}
#[derive(Default)]
pub(super) struct State {
    badge: Badge,
    ready: bool,
    timer: Option<Uuid>,
    #[cfg(unix)]
    input: Option<(String, tokio::net::UnixStream)>,
    pending_quota: Option<Value>,
    last_quota: Option<(Instant, Value)>,
    serial: u64,
    recent: Rows,
    read_inbox: bool,
    data: Value,
    usage: Option<(String, i64, i64)>,
    section: String,
    notes: std::sync::Arc<tokio::sync::Mutex<()>>,
}
#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct Action {
    label: String,
    tool: String,
    args: Value,
    input: Option<String>,
    path: Option<String>,
}
#[derive(Debug)]
pub(crate) enum Event {
    Command(String),
    Poll(Uuid),
    Refresh(bool),
    Updated(u64, bool, Result<Value, String>),
    Detail(Value),
    Confirm(Action),
    Execute(Action),
    Done(Result<Rows, String>),
}
fn terminal_meta(key: usize, kind: &str) -> Option<Value> {
    spec(key)
        .terminal_context
        .then(|| json!({"com.codex/terminal":{"kind":kind}}))
}

async fn render(
    key: usize,
    h: &AppServerRequestHandle,
    id: ThreadId,
    args: Value,
) -> Result<Value, String> {
    let p = spec(key);
    let v = rpc(
        h,
        id,
        &p.renderer,
        &p.render_tool,
        args,
        terminal_meta(key, "view"),
    )
    .await?
    .into_iter()
    .next()
    .ok_or("Missing extension data")?;
    if let Some(error) = v["error"].as_str() {
        return Err(error.into());
    }
    Ok(v)
}
async fn call_with_origin(
    key: usize,
    h: &AppServerRequestHandle,
    id: ThreadId,
    tool: &str,
    args: Value,
    meta: Option<Value>,
) -> Result<Rows, String> {
    rpc(
        h,
        id,
        &spec(key).server,
        tool,
        args,
        meta.or_else(|| terminal_meta(key, "read")),
    )
    .await
}
async fn rpc(
    handle: &AppServerRequestHandle,
    id: ThreadId,
    server: &str,
    tool: &str,
    args: Value,
    meta: Option<Value>,
) -> Result<Rows, String> {
    let request = ClientRequest::McpServerToolCall {
        request_id: RequestId::String(format!("terminal_plugin-{}", Uuid::new_v4())),
        params: McpServerToolCallParams {
            thread_id: id.to_string(),
            server: server.to_string(),
            environment_id: None,
            tool: tool.into(),
            arguments: Some(args),
            meta,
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
// The plugin service verifies the connecting process. A random, single-use
// receipt links that socket to this thread's MCP session. Neither the
// prompt nor a model-generated tool argument participates in this exchange.
#[cfg(unix)]
async fn witness(
    path: &std::path::Path,
    receipt_field: &str,
    id: ThreadId,
    turn: &str,
    action: Option<&Action>,
) -> Option<(tokio::net::UnixStream, Value)> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    tokio::time::timeout(Duration::from_millis(800), async {
        let ticket = Uuid::new_v4().to_string();
        let mut stream = tokio::net::UnixStream::connect(path).await.ok()?;
        let mut req =
            json!({"kind":"codex-enter","ticket":ticket,"thread":id.to_string(),"turn":turn});
        if let Some(a) = action {
            req["panel"] = json!({"tool":a.tool,"args":a.args});
        }
        stream.write_all(format!("{req}\n").as_bytes()).await.ok()?;
        let mut line = String::new();
        BufReader::new(&mut stream)
            .read_line(&mut line)
            .await
            .ok()?;
        if serde_json::from_str::<Value>(&line).ok()?["ok"] != true {
            return None;
        }
        Some((stream, json!({(receipt_field):ticket})))
    })
    .await
    .ok()
    .flatten()
}

impl ChatWidget {
    #[cfg(unix)]
    fn terminal_plugin_socket(&self, key: usize) -> Option<std::path::PathBuf> {
        let p = get(key)?;
        if self.terminal_plugin[key].timer.is_none() || p.receipt_field.is_empty() {
            return None;
        }
        p.socket.clone().filter(|path| path.is_absolute())
    }

    #[cfg(unix)]
    pub(crate) async fn terminal_plugin_admitted(
        &mut self,
        id: ThreadId,
        turn: &str,
        h: AppServerRequestHandle,
    ) {
        for plugin in all() {
            let key = plugin.id;
            self.terminal_plugin.ensure(key);
            if self.terminal_plugin[key].ready {
                self.admit_terminal(key, id, turn, h.clone()).await;
            }
        }
    }
    #[cfg(unix)]
    async fn admit_terminal(
        &mut self,
        key: usize,
        id: ThreadId,
        turn: &str,
        h: AppServerRequestHandle,
    ) {
        self.terminal_plugin[key].input = None;
        if let Some(mut meta) = terminal_meta(key, "typed") {
            meta["com.codex/terminal"]["turn"] = json!(turn);
            let p = spec(key);
            tokio::spawn(async move {
                let _ =
                    call_with_origin(key, &h, id, &p.poll, p.poll_args.clone(), Some(meta)).await;
            });
            return;
        }
        let Some(path) = self.terminal_plugin_socket(key) else {
            return;
        };
        let Some((line, meta)) = witness(&path, &spec(key).receipt_field, id, turn, None).await
        else {
            return;
        };
        self.terminal_plugin[key].input = Some((turn.to_string(), line));
        tokio::spawn(async move {
            let _ = call_with_origin(
                key,
                &h,
                id,
                &spec(key).poll,
                spec(key).poll_args.clone(),
                Some(meta),
            )
            .await;
        });
    }
    // Queue changes have no body. An idle thread can also start a wake directly.
    // Matching text can only trigger a display refresh, never a permission change.
    pub(super) fn refresh_queued_notices(&self, started: Option<&[UserInput]>) {
        let Some(id) = self.thread_id() else { return };
        for (key, state) in self.terminal_plugin.0.iter().enumerate() {
            let prefix = spec(key).automatic_prefix.as_str();
            if state.timer.is_some()
                && !prefix.is_empty()
                && started.is_none_or(|items| {
                    items.iter().any(
                        |item| matches!(item, UserInput::Text{text,..} if text.starts_with(prefix)),
                    )
                })
            {
                self.app_event_tx
                    .send(AppEvent::TerminalPlugin(id, key, Event::Refresh(false)));
            }
        }
    }
    pub(super) fn terminal_plugin_turn_started(&mut self, turn: &str) {
        for plugin in all() {
            let key = plugin.id;
            let before = self.token_usage();
            self.terminal_plugin[key].usage =
                Some((turn.into(), before.input_tokens, before.output_tokens));
        }
    }
    pub(super) fn terminal_plugin_finished(&mut self, turn: &str, ms: Option<i64>) {
        for key in 0..self.terminal_plugin.0.len() {
            let after = self.token_usage();
            let usage = self.terminal_plugin[key]
                .usage
                .take()
                .filter(|(t, _, _)| t == turn)
                .map(|(_, i, o)| {
                    let input = after.input_tokens.saturating_sub(i).max(0);
                    let output = after.output_tokens.saturating_sub(o).max(0);
                    json!({
                        "turn": turn,
                        "tokens_in": input,
                        "tokens_out": output,
                        "ms": ms.unwrap_or(0).max(0)
                    })
                });
            let read = std::mem::take(&mut self.terminal_plugin[key].read_inbox);
            if spec(key).terminal_context {
                self.terminal_plugin_note(key, &spec(key).finished, json!({"turn":turn}));
            } else if read {
                self.terminal_plugin_note(
                    key,
                    &spec(key).finished,
                    json!({"turn":turn,"usage":usage}),
                );
            }
            #[cfg(unix)]
            if self.terminal_plugin[key]
                .input
                .as_ref()
                .is_some_and(|(t, _)| t == turn)
            {
                self.terminal_plugin[key].input = None;
            }
        }
    }
}

async fn refresh(
    key: usize,
    h: &AppServerRequestHandle,
    id: ThreadId,
    full: bool,
    section: String,
    recent: Rows,
) -> Result<Value, String> {
    let p = spec(key);
    let mut queries = Value::Null;
    let mut errors = vec![];
    let mut args = json!({"section":section,"recent":recent});
    if p.terminal_context {
        args["full"] = json!(full);
    }
    let poll = call_with_origin(key, h, id, &p.poll, p.poll_args.clone(), None);
    let load = async {
        if full {
            let mut jobs = tokio::task::JoinSet::new();
            for q in p.queries.iter().take(12) {
                let h = h.clone();
                let q = q.clone();
                jobs.spawn(async move {
                    let v = call_with_origin(key, &h, id, &q, json!({}), None).await;
                    (q, v)
                });
            }
            while let Some(Ok((k, v))) = jobs.join_next().await {
                match v {
                    Ok(rows) => queries[k] = json!(rows),
                    Err(e) => errors.push(e),
                }
            }
        }
    };
    let (result, _) = tokio::join!(poll, load);
    args["poll"] = json!(result?);
    args["queries"] = queries;
    let mut data = render(key, h, id, args).await?;
    data["errors"] = json!(errors);
    Ok(data)
}
impl State {
    pub(super) fn forget_quota(&mut self) {
        self.pending_quota = None;
        self.last_quota = None;
    }

    // Token-count notifications can repeat the last snapshot many times per
    // turn. Coalesce those repeats for one existing plugin polling interval.
    fn should_send_quota(&mut self, args: &Value, interval: u64) -> bool {
        if let Some((at, last)) = &self.last_quota
            && at.elapsed() < Duration::from_secs(interval.max(10))
            && ["windows", "plan", "account", "model"]
                .iter()
                .all(|key| last[*key] == args[*key])
        {
            return false;
        }
        self.last_quota = Some((Instant::now(), args.clone()));
        true
    }
}

// Only the two subscription windows are exported. Do not forward account
// display strings, credits, billing controls, or token statistics.
fn quota_note(
    snapshot: &RateLimitSnapshot,
    plugin: &Extension,
    account: Option<&StatusAccountDisplay>,
    plan: Option<PlanType>,
    model: &str,
) -> Option<Value> {
    use sha2::{Digest, Sha256};
    let windows: Vec<_> = [
        ("primary", &snapshot.primary),
        ("secondary", &snapshot.secondary),
    ]
    .into_iter()
    .filter_map(|(key, window)| {
        let window = window.as_ref()?;
        Some(json!({
            "key": key,
            "usedPercent": window.used_percent,
            "windowMinutes": window.window_duration_mins,
            "resetsAt": window.resets_at,
        }))
    })
    .collect();
    if windows.is_empty() {
        return None;
    }
    let account = match account {
        Some(StatusAccountDisplay::ChatGpt {
            email: Some(email),
            workspace,
            ..
        }) if !email.trim().is_empty() => {
            let mut digest = Sha256::new();
            for field in [
                "terminal-usage-v1",
                &plugin.server,
                &plugin.command,
                &email.trim().to_lowercase(),
                workspace.as_deref().unwrap_or_default(),
            ] {
                digest.update(field.as_bytes());
                digest.update([0]);
            }
            Some(format!("{:x}", digest.finalize()))
        }
        _ => None,
    };
    let plan = snapshot
        .plan_type
        .filter(|p| *p != PlanType::Unknown)
        .or(plan)
        .filter(|p| *p != PlanType::Unknown);
    Some(json!({
        "account": account,
        "plan": plan,
        "windows": windows,
        "observedAt": chrono::Utc::now().timestamp(),
        "model": model,
    }))
}

impl ChatWidget {
    pub(super) fn terminal_plugin_quota(
        &mut self,
        snapshot: &RateLimitSnapshot,
        account_source: bool,
    ) {
        for plugin in all().into_iter().filter(|plugin| !plugin.usage.is_empty()) {
            self.send_quota(plugin.id, snapshot, account_source);
        }
    }
    fn send_quota(&mut self, key: usize, snapshot: &RateLimitSnapshot, account_source: bool) {
        let plugin = spec(key);
        let account = account_source
            .then_some(self.status_account_display.as_ref())
            .flatten();
        let Some(args) = quota_note(
            snapshot,
            plugin,
            account,
            account_source.then_some(self.plan_type).flatten(),
            self.current_model(),
        ) else {
            return;
        };
        if !self.terminal_plugin[key].should_send_quota(&args, plugin.interval_seconds) {
            return;
        }
        // The initial account read can precede the thread's MCP connection.
        if self.terminal_plugin[key].timer.is_none() {
            self.terminal_plugin[key].pending_quota = Some(args);
        } else {
            self.terminal_plugin_note(key, &plugin.usage, args);
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture_plugin_notice(&mut self) {
        self.terminal_plugin_connected_on_attach(0);
        self.terminal_plugin[0].badge.notice = notice::Notice::parse(
            0,
            &json!({
                "summary":"Incoming item","details":["Expanded detail"],"action":"Inspect"
            }),
            Color::Green,
        );
        self.paint_terminal_plugin();
        self.bottom_pane.set_task_running(true);
    }
    fn paint_terminal_plugin(&mut self) {
        let badges = Badges(
            self.terminal_plugin
                .0
                .iter()
                .filter(|s| s.ready && (!s.badge.hidden || s.badge.error))
                .map(|s| s.badge.clone())
                .collect(),
        );
        self.bottom_pane
            .set_terminal_plugin_ready(!badges.0.is_empty());
        self.bottom_pane.set_terminal_plugin_badge(badges);
    }
    pub(super) fn set_terminal_plugin_connection(&mut self, key: usize, ready: bool) {
        self.terminal_plugin[key].ready = ready;
        self.paint_terminal_plugin();
        if !ready {
            self.terminal_plugin[key].badge.notice = None;
            self.terminal_plugin[key].timer = None;
            #[cfg(unix)]
            {
                self.terminal_plugin[key].input = None;
            }
            return;
        }
        if self.terminal_plugin[key].timer.is_none()
            && get(key).is_some()
            && let Some(id) = self.thread_id()
        {
            let token = Uuid::new_v4();
            self.terminal_plugin[key].timer = Some(token);
            if let Some(args) = self.terminal_plugin[key].pending_quota.take() {
                self.terminal_plugin_note(key, &spec(key).usage, args);
            }
            self.app_event_tx
                .send(AppEvent::TerminalPlugin(id, key, Event::Poll(token)));
        }
    }
    pub(super) fn terminal_plugin_tool_finished(
        &mut self,
        key: usize,
        tool: &str,
        content: &[Value],
    ) {
        if self
            .terminal_plugin
            .0
            .get(key)
            .is_none_or(|s| s.timer.is_none())
        {
            return;
        }
        if !spec(key).incoming.is_empty() && tool == spec(key).incoming {
            for row in blocks(content) {
                if let Some(messages) = row[&spec(key).incoming_field].as_array()
                    && !messages.is_empty()
                {
                    self.terminal_plugin[key].badge.pulse = Some(Instant::now());
                    self.terminal_plugin[key].read_inbox = true;
                    self.terminal_plugin[key]
                        .recent
                        .extend(messages.iter().cloned());
                    let n = self.terminal_plugin[key].recent.len().saturating_sub(5);
                    self.terminal_plugin[key].recent.drain(..n);
                    self.paint_terminal_plugin();
                }
            }
        }
        if spec(key).refresh_after.iter().any(|s| s == tool)
            && let Some(id) = self.thread_id()
        {
            self.app_event_tx
                .send(AppEvent::TerminalPlugin(id, key, Event::Refresh(false)));
        }
    }
    pub(super) fn terminal_plugin_note(&self, key: usize, tool: &'static str, args: Value) {
        if !tool.is_empty()
            && self
                .terminal_plugin
                .0
                .get(key)
                .is_some_and(|s| s.timer.is_some())
            && let Some(id) = self.thread_id()
        {
            self.app_event_tx.send(AppEvent::TerminalPlugin(
                id,
                key,
                Event::Execute(Action {
                    tool: tool.into(),
                    path: None,
                    args,
                    label: String::new(),
                    input: None,
                }),
            ));
        }
    }

    pub(super) fn terminal_plugin_command(&mut self, key: usize, args: &str) {
        self.terminal_plugin.ensure(key);
        let Some(id) = self.thread_id() else { return };
        let p = spec(key);
        let args = args.trim();
        if !p.watch_command.is_empty() && args == p.watch_command && !p.watch.is_empty() {
            self.app_event_tx.send(AppEvent::TerminalPluginWatch(key));
            return;
        }
        if args == "reconnect" {
            self.terminal_plugin[key].timer = None;
            self.app_event_tx
                .send(AppEvent::CheckTerminalPluginConnection(id));
            self.set_terminal_plugin_connection(key, true);
        }
        if args.is_empty()
            || matches!(args, "open" | "reconnect")
            || p.sections.iter().any(|x| x == args)
        {
            self.terminal_plugin[key].section = if p.sections.iter().any(|x| x == args) {
                args.into()
            } else {
                String::new()
            };
            self.show_terminal_plugin(key);
        } else {
            self.app_event_tx.send(AppEvent::TerminalPlugin(
                id,
                key,
                Event::Command(args.into()),
            ));
        }
    }
    pub(super) fn open_terminal_plugin(&mut self, key: usize) {
        self.terminal_plugin.ensure(key);
        self.terminal_plugin[key].section.clear();
        self.show_terminal_plugin(key);
    }
    fn show_terminal_plugin(&mut self, key: usize) {
        self.terminal_plugin[key].badge.rose = false;
        self.paint_terminal_plugin();
        let panel = self.terminal_plugin_panel(key, true);
        self.show_selection_view(panel);
        if let Some(id) = self.thread_id() {
            self.app_event_tx
                .send(AppEvent::TerminalPlugin(id, key, Event::Refresh(true)));
        }
    }
    pub(crate) fn terminal_plugin_event(
        &mut self,
        key: usize,
        id: ThreadId,
        event: Event,
        h: AppServerRequestHandle,
    ) {
        self.terminal_plugin.ensure(key);
        let tx = self.app_event_tx.clone();
        match event {
            Event::Poll(token) => {
                if self.terminal_plugin[key].timer != Some(token) {
                    return;
                }
                let later = tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(spec(key).interval_seconds.max(10)))
                        .await;
                    later.send(AppEvent::TerminalPlugin(id, key, Event::Poll(token)));
                });
                self.terminal_plugin_event(key, id, Event::Refresh(false), h);
            }
            Event::Command(command) => {
                tokio::spawn(async move {
                    let action = render(key, &h, id, json!({"command":command}))
                        .await
                        .and_then(|v| {
                            serde_json::from_value::<Action>(v["confirm"].clone())
                                .map_err(|_| "Invalid plugin command".to_string())
                        });
                    tx.send(AppEvent::TerminalPlugin(
                        id,
                        key,
                        match action {
                            Ok(a) => Event::Confirm(a),
                            Err(e) => Event::Done(Err(e)),
                        },
                    ));
                });
            }
            Event::Refresh(full) => {
                self.terminal_plugin[key].serial += 1;
                let seq = self.terminal_plugin[key].serial;
                let section = self.terminal_plugin[key].section.clone();
                let recent = self.terminal_plugin[key].recent.clone();
                tokio::spawn(async move {
                    let data = refresh(key, &h, id, full, section, recent).await;
                    tx.send(AppEvent::TerminalPlugin(
                        id,
                        key,
                        Event::Updated(seq, full, data),
                    ));
                });
            }
            Event::Updated(seq, full, result) => {
                if self.terminal_plugin[key].timer.is_none() {
                    return;
                }
                if seq == self.terminal_plugin[key].serial {
                    if let Ok(v) = &result {
                        let badge = &mut self.terminal_plugin[key].badge;
                        badge.update(&v["badge"], full);
                        badge.notice = notice::Notice::parse(key, &v["notice"], badge.color());
                    } else {
                        self.terminal_plugin[key].badge.error = true
                    }
                    self.paint_terminal_plugin();
                }
                if full {
                    self.terminal_plugin[key].data =
                        result.unwrap_or_else(|e| json!({"errors":[e]}));
                    let params = self.terminal_plugin_panel(key, false);
                    self.replace_selection_view_if_present(spec(key).panel.as_str(), params);
                }
            }
            Event::Detail(row) => self.terminal_plugin_detail(key, id, &row),
            Event::Confirm(action) => self.terminal_plugin_confirm(key, id, action),
            Event::Execute(action) => {
                let background = action.label.is_empty();
                if !background {
                    self.bottom_pane
                        .dismiss_active_view_if_id(spec(key).detail.as_str());
                }
                let notes = self.terminal_plugin[key].notes.clone();
                #[cfg(unix)]
                let socket = self.terminal_plugin_socket(key);
                tokio::spawn(async move {
                    let _guard = notes.lock().await;
                    #[cfg(unix)]
                    let proof = if let Some(path) = socket {
                        witness(
                            &path,
                            &spec(key).receipt_field,
                            id,
                            &Uuid::new_v4().to_string(),
                            Some(&action),
                        )
                        .await
                    } else {
                        None
                    };
                    #[cfg(unix)]
                    let meta = proof.as_ref().map(|(_, m)| m.clone());
                    #[cfg(not(unix))]
                    let meta = None;
                    let meta = meta.or_else(|| {
                        terminal_meta(key, if background { "note" } else { "confirmed" })
                    });
                    let result = if action.tool.starts_with("native/") {
                        if meta.is_none() {
                            Err("The local plugin service could not verify this terminal.".into())
                        } else {
                            call_with_origin(
                                key,
                                &h,
                                id,
                                &spec(key).poll,
                                spec(key).poll_args.clone(),
                                meta,
                            )
                            .await
                            .and_then(|v| {
                                if v.iter().any(|r| r["native"] == true) {
                                    Ok(v)
                                } else {
                                    Err("This plugin session needs to reconnect.".into())
                                }
                            })
                        }
                    } else {
                        call_with_origin(key, &h, id, &action.tool, action.args, meta).await
                    };
                    if background {
                        if let Err(error) = result {
                            tracing::warn!("Plugin sync failed: {error}");
                        }
                        return;
                    }
                    tx.send(AppEvent::TerminalPlugin(id, key, Event::Done(result)));
                });
            }
            Event::Done(result) => {
                if let Ok(rows) = &result
                    && let Some(msg) = rows
                        .iter()
                        .map(|v| field(v, &["message", "confirm", "text"]))
                        .find(|v| !v.is_empty())
                {
                    self.add_info_message(msg, None);
                }
                if let Err(error) = result {
                    self.add_error_message(error);
                } else {
                    self.terminal_plugin_event(
                        key,
                        id,
                        Event::Refresh(
                            self.selected_index_for_present_view(spec(key).panel.as_str())
                                .is_some(),
                        ),
                        h,
                    );
                }
            }
        }
    }
}
fn link(key: usize, name: &str, url: String) -> SelectionItem {
    SelectionItem {
        name: name.into(),
        description: Some(format!("Open in {}", spec(key).title)),
        dismiss_on_select: true,
        actions: vec![Box::new(move |tx| {
            tx.send(AppEvent::OpenUrlInBrowser { url: url.clone() })
        })],
        ..Default::default()
    }
}
fn item(
    key: usize,
    id: ThreadId,
    name: String,
    description: String,
    event: impl Fn() -> Event + Send + Sync + 'static,
) -> SelectionItem {
    SelectionItem {
        name,
        description: Some(description),
        dismiss_on_select: false,
        actions: vec![Box::new(move |tx| {
            tx.send(AppEvent::TerminalPlugin(id, key, event()))
        })],
        ..Default::default()
    }
}
fn field(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|key| text(v, key))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}
fn actions(key: usize, id: ThreadId, data: &Value) -> Vec<SelectionItem> {
    data["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let a = serde_json::from_value::<Action>(v.clone()).ok()?;
            if a.label.trim().is_empty() || a.tool.is_empty() {
                return None;
            }
            Some(item(
                key,
                id,
                text(v, "label"),
                a.input.clone().unwrap_or_else(|| "Review".into()),
                move || Event::Confirm(a.clone()),
            ))
        })
        .collect()
}
fn links(key: usize, list: Vec<[String; 2]>) -> impl Iterator<Item = SelectionItem> {
    list.into_iter()
        .filter(|[_, url]| url.starts_with("https://") && !url.chars().any(char::is_control))
        .map(move |[name, url]| link(key, &name, url))
}
impl ChatWidget {
    fn terminal_plugin_panel(&self, key: usize, loading: bool) -> SelectionViewParams {
        let data = &self.terminal_plugin[key].data;
        let mut items = vec![];
        if let Some(id) = self.thread_id() {
            items.push(item(
                key,
                id,
                "Refresh".into(),
                format!("Check {} now", spec(key).title),
                || Event::Refresh(true),
            ));
            items.extend(actions(key, id, data));
            for row in data["rows"].as_array().into_iter().flatten() {
                let row = row.clone();
                items.push(item(
                    key,
                    id,
                    text(&row, "label"),
                    text(&row, "description"),
                    move || Event::Detail(row.clone()),
                ));
            }
        }
        items.extend(links(key, spec(key).links.clone()));
        let mut subtitle = vec![text(data, "subtitle")];
        if loading {
            subtitle.push("Refreshing…".into())
        }
        for error in data["errors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            subtitle.push(error.into())
        }
        SelectionViewParams {
            view_id: Some(spec(key).panel.as_str()),
            title: Some(spec(key).title.clone()),
            subtitle: Some(subtitle.join(" · ")),
            items,
            footer_hint: Some(standard_popup_hint_line()),
            ..SelectionViewParams::picker()
        }
    }
    fn terminal_plugin_detail(&mut self, key: usize, id: ThreadId, row: &Value) {
        let mut items = actions(key, id, row);
        items.extend(links(
            key,
            serde_json::from_value(row["links"].clone()).unwrap_or_default(),
        ));
        items.push(SelectionItem {
            name: "Back".into(),
            dismiss_on_select: true,
            ..Default::default()
        });
        let body = row["body"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .collect::<String>();
        self.show_selection_view(SelectionViewParams {
            view_id: Some(spec(key).detail.as_str()),
            title: Some(text(row, "title")),
            subtitle: Some(body),
            items,
            footer_hint: Some(standard_popup_hint_line()),
            ..SelectionViewParams::picker()
        });
    }
    fn terminal_plugin_confirm(&mut self, key: usize, id: ThreadId, a: Action) {
        if let Some(prompt) = a.input.clone() {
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
                    let Some(path) = a.path.as_deref() else {
                        return;
                    };
                    let Some((parent, field_name)) = path.rsplit_once('/') else {
                        return;
                    };
                    let Some(obj) = a.args.pointer_mut(parent).and_then(Value::as_object_mut)
                    else {
                        return;
                    };
                    obj.insert(field_name.into(), json!(words));
                    a.input = None;
                    tx.send(AppEvent::TerminalPlugin(id, key, Event::Confirm(a)));
                }),
            ));
            return;
        }
        let target = a.tool.clone();
        let words = a.args.to_string();
        let mut yes = item(key, id, a.label.clone(), target.clone(), move || {
            Event::Execute(a.clone())
        });
        yes.dismiss_on_select = true;
        self.show_selection_view(SelectionViewParams {
            title: Some(format!("Confirm in {} · {target}", spec(key).title)),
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
    fn usage_coalesces_repeated_windows_without_hiding_changes() {
        let mut state = State::default();
        let mut note = json!({"windows":[{"usedPercent":42}], "observedAt":123});
        assert!(state.should_send_quota(&note, 60));
        note["observedAt"] = json!(124);
        assert!(!state.should_send_quota(&note, 60));
        note["windows"][0]["usedPercent"] = json!(43);
        assert!(state.should_send_quota(&note, 60));
        state.forget_quota();
        assert!(state.should_send_quota(&note, 60));
    }

    #[test]
    fn usage_is_opt_in_and_scopes_the_account_to_the_plugin_and_workspace() {
        let mut plugin: Extension = serde_json::from_value(json!({"version":1})).unwrap();
        assert!(plugin.usage.is_empty());
        plugin.usage = "native/usage".into();
        let snapshot: RateLimitSnapshot = serde_json::from_value(json!({
            "primary": {"usedPercent":34, "windowDurationMins":300, "resetsAt":12345},
            "secondary":{"usedPercent":102, "windowDurationMins":10080},
            "planType":"plus",
        }))
        .unwrap();
        let note = |plugin: &Extension, email: &str, workspace: &str| {
            let account = StatusAccountDisplay::ChatGpt {
                email: Some(email.into()),
                workspace: Some(workspace.into()),
                plan: None,
            };
            quota_note(
                &snapshot,
                plugin,
                Some(&account),
                Some(PlanType::Pro),
                "model-a",
            )
            .unwrap()
        };
        let first = note(&plugin, "A@EXAMPLE.COM", "Workspace X");
        assert_eq!(first["plan"], "plus");
        assert_eq!(first["model"], "model-a");
        assert_eq!(
            first["windows"],
            json!([
                {"key":"primary","usedPercent":34,"windowMinutes":300,"resetsAt":12345},
                {"key":"secondary","usedPercent":102,"windowMinutes":10080,"resetsAt":null},
            ])
        );
        assert!(first["observedAt"].as_i64().unwrap() > 0);
        assert!(!first.to_string().contains('@'));
        assert!(!first.to_string().contains("Workspace X"));
        assert_eq!(first["account"].as_str().unwrap().len(), 64);
        assert_eq!(
            first["account"],
            note(&plugin, "a@example.com", "Workspace X")["account"]
        );
        assert_ne!(
            first["account"],
            note(&plugin, "a@example.com", "Workspace Y")["account"]
        );
        plugin.server = "another".into();
        assert_ne!(
            first["account"],
            note(&plugin, "a@example.com", "Workspace X")["account"]
        );
    }

    #[test]
    fn usage_skips_empty_reads_and_keeps_sparse_windows_anonymous_without_identity() {
        let mut snapshot: RateLimitSnapshot = serde_json::from_value(json!({})).unwrap();
        assert!(quota_note(&snapshot, spec(0), None, None, "a").is_none());
        snapshot.secondary = Some(serde_json::from_value(json!({"usedPercent":0})).unwrap());
        let args = quota_note(&snapshot, spec(0), None, Some(PlanType::Pro), "a").unwrap();
        assert_eq!(args["account"], Value::Null);
        assert_eq!(args["plan"], "pro");
        assert_eq!(
            args["windows"],
            json!([{"key":"secondary","usedPercent":0,"windowMinutes":null,"resetsAt":null}])
        );
    }

    #[test]
    fn plugin_badge_renders_configured_labels() {
        let mut badge = Badge::default();
        badge.update(&json!({"count":5,"name":"Bridge"}), false);
        assert_eq!(badge.line(100).to_string(), "◆ Bridge · 5 pending");
        badge.update(&json!({"count":6,"name":"Bridge"}), false);
        assert!(badge.line(100).to_string().contains("6↑"));
        badge.update(&json!({"count":6}), true);
        assert!(!badge.line(100).to_string().contains('↑'));
    }

    #[test]
    fn optional_badge_detail_supports_existing_renderers() {
        let mut badge = Badge::default();
        for row in [
            json!({"count":0, "lead":"Build"}),
            json!({"count":0, "detail":"Build", "lead":"Old"}),
        ] {
            badge.update(&row, false);
            assert_eq!(badge.line(100).to_string(), "◆ example · Build");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn native_receipts_bind_turns_and_panel_actions_to_the_configured_field()
    -> anyhow::Result<()> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        // Keep the Unix socket path short even on macOS.
        let dir = tempfile::tempdir_in("/tmp")?;
        let socket = dir.path().join("plugin.sock");
        let listener = tokio::net::UnixListener::bind(&socket)?;
        let id = ThreadId::new();
        let action = Action {
            label: "Archive".into(),
            tool: "archive".into(),
            args: json!({"item": 12}),
            input: None,
            path: None,
        };
        let mut tickets = std::collections::HashSet::new();
        for (panel, accept) in [(None, true), (Some(&action), true), (None, false)] {
            let turn = Uuid::new_v4().to_string();
            let service = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream)
                    .read_line(&mut line)
                    .await
                    .unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["kind"], "codex-enter");
                assert_eq!(request["thread"], id.to_string());
                assert_eq!(request["turn"], turn);
                assert_eq!(
                    request.get("panel").cloned(),
                    panel.map(|_| json!({"tool":"archive","args":{"item":12}}))
                );
                let ticket = request["ticket"].as_str().unwrap().to_owned();
                assert!(tickets.insert(Uuid::parse_str(&ticket).unwrap()));
                let reply = json!({"ok": accept});
                stream
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
                (stream, ticket)
            };
            let ((mut peer, ticket), proof) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(
                    service,
                    witness(&socket, "exampleReceipt", id, &turn, panel)
                )
            })
            .await?;
            if accept {
                let (line, metadata) = proof.expect("accepted receipt");
                assert_eq!(metadata, json!({"exampleReceipt": ticket}));
                assert_eq!(
                    peer.try_read(&mut [0]).unwrap_err().kind(),
                    std::io::ErrorKind::WouldBlock
                );
                drop(line);
            } else {
                assert!(proof.is_none());
            }
            use tokio::io::AsyncReadExt;
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(1), peer.read(&mut [0])).await??,
                0
            );
        }
        Ok(())
    }
}
