//! Serializable state contains references and classifications only.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default, Serialize, Deserialize, Debug)]
pub(super) struct Stats {
    pub reviews: u64,
    pub omissions: u64,
    pub recoveries: u64,
    pub no_progress: u64,
    pub latency_ms: u64,
    pub input: u64,
    pub output: u64,
    pub unknown: u64,
}
#[derive(Default, Serialize, Deserialize, Clone)]
pub(super) struct Fact {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub key: u64,
    pub job: Option<String>,
    #[serde(skip)]
    pub command: String,
    #[serde(skip)]
    pub excerpt: String,
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Goal {
    pub ids: Vec<String>,
    #[serde(default)]
    pub model: String,
    pub reviews: u8,
    pub retries: u8,
    pub verdict: String,
    pub reasons: Vec<String>,
    pub facts: Vec<Fact>,
    pub last: Option<u64>,
    #[serde(skip)]
    pub detail: String,
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Ledger {
    pub goal: Goal,
    pub inactive: Vec<Goal>,
    pub stats: Stats,
    pub mode: String,
    #[serde(skip)]
    pub messages: BTreeMap<String, String>,
    #[serde(skip)]
    pub active: String,
    #[serde(skip)]
    pub instruction: String,
}
pub(super) fn hash(s: &str) -> u64 {
    // Stable across launches. These hashes are only used for equality.
    s.bytes().fold(14695981039346656037, |h, c| {
        (h ^ u64::from(c)).wrapping_mul(1099511628211)
    })
}
pub(super) fn any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}
fn starts(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.starts_with(w))
}

impl Ledger {
    pub fn requests(&self) -> Vec<&str> {
        self.goal
            .ids
            .iter()
            .filter_map(|i| self.messages.get(i).map(String::as_str))
            .collect()
    }
    pub fn accept(&mut self, id: String, text: String, turn: &str) {
        let same = self.active == turn && !turn.is_empty();
        self.active.clear();
        self.instruction.clear();
        if text.trim_start().starts_with("Automatic ") && text.contains("not a typed request")
            || codex_config::terminal_plugin::active().is_some_and(|p| {
                !p.automatic_prefix.is_empty() && text.trim_start().starts_with(&p.automatic_prefix)
            })
        {
            return;
        }
        let lower = text.trim().to_lowercase();
        let s = lower
            .trim_start_matches("please ")
            .trim_start_matches("ok ");
        if starts(
            s,
            &[
                "pause",
                "stop",
                "cancel",
                "hold off",
                "don't continue",
                "do not continue",
                "forget it",
            ],
        ) {
            self.goal.verdict = if starts(s, &["cancel", "forget"]) {
                "cancelled"
            } else {
                "paused"
            }
            .into();
            return;
        }
        if starts(
            s,
            &[
                "what ",
                "why ",
                "when ",
                "how ",
                "where ",
                "who ",
                "is ",
                "are ",
                "did ",
                "status",
                "done?",
                "any update",
                "progress",
                "explain ",
                "brainstorm",
                "plan ",
                "give me a plan",
                "can you plan",
                "can you tell",
                "show me",
                "tell me",
                "just asking",
                "would you recommend",
                "can we discuss",
                "thoughts on",
                "can you explain",
                "can you give me a plan",
                "what's",
                "how's",
                "any news",
                "what’s",
                "how’s",
                "are we",
                "give me an update",
                "give me a status",
                "could you outline",
                "could you explain",
                "suggest ",
                "outline ",
                "can you brainstorm",
                "do you think",
                "could we",
                "can we brainstorm",
            ],
        ) || any(
            s,
            &[
                "plan only",
                "just a plan",
                "don't implement",
                "do not implement",
                "just brainstorming",
            ],
        ) {
            return;
        }
        let ongoing = !self.goal.ids.is_empty()
            && !matches!(self.goal.verdict.as_str(), "complete" | "cancelled");
        let resume = starts(s, &["resume", "continue", "keep going", "go ahead"]);
        let correction = starts(
            s,
            &[
                "actually",
                "correction",
                "instead",
                "also ",
                "change the scope",
                "only ",
                "skip ",
                "don't ",
                "do not ",
                "i meant",
                "no,",
                "use ",
                "make that",
                "and ",
                "one more thing",
            ],
        );
        let distinct = any(
            s,
            &[
                "new task",
                "additional task",
                "separate task",
                "different task",
                "new objective",
            ],
        );
        let work = any(
            s,
            &[
                "implement",
                "fix ",
                "build ",
                "add ",
                "create ",
                "write ",
                "update ",
                "install ",
                "migrate",
                "migration",
                "parity",
                "coverage",
                "refactor",
                "deploy ",
                "ship ",
                "test ",
                "run ",
                "remove ",
                "delete ",
                "change ",
                "patch ",
                "land ",
                "push ",
                "make ",
                "set up ",
                "port ",
                "integrate ",
                "resolve ",
                "verify ",
                "repair ",
                "replace ",
                "edit ",
                "develop ",
                "ship it",
                "port it",
                "finish it",
                "code this",
                "complete the",
                "roll out",
                "get this working",
                "get it working",
                "rebuild",
                "debug ",
                "wire up",
                "integrate",
                "design and build",
                "support for",
            ],
        );
        if resume && !self.inactive.is_empty() {
            let targets: Vec<_> = self
                .inactive
                .iter()
                .enumerate()
                .filter_map(|(idx, old)| {
                    let original = self.messages.get(old.ids.first()?)?.to_lowercase();
                    s.split_whitespace()
                        .skip(1)
                        .any(|w| {
                            w.len() > 3
                                && !matches!(
                                    w,
                                    "task"
                                        | "work"
                                        | "previous"
                                        | "earlier"
                                        | "objective"
                                        | "with"
                                        | "that"
                                        | "this"
                                        | "please"
                                )
                                && original.split_whitespace().any(|x| x == w)
                        })
                        .then_some(idx)
                })
                .collect();
            if let [idx] = targets[..] {
                let target = self.inactive.remove(idx);
                let prev = std::mem::replace(&mut self.goal, target);
                if ongoing {
                    self.inactive.push(prev)
                }
                self.messages.insert(id.clone(), text);
                self.goal.ids.push(id);
                self.active = turn.to_string();
                self.goal.verdict = "working".into();
                return;
            }
        }
        if resume
            && (!ongoing
                || (!self.inactive.is_empty() && any(s, &["earlier", "previous", "old task"])))
        {
            self.instruction = "Ask which unfinished objective to resume before doing work.".into();
            return;
        }
        if !(work || (ongoing && (correction || resume || same))) {
            return;
        }
        if !ongoing || distinct || !(same || correction || resume) {
            let previous = std::mem::take(&mut self.goal);
            if ongoing {
                self.inactive.push(previous)
            }
        } else if self.goal.verdict == "paused" && !resume {
            return;
        }
        self.messages.insert(id.clone(), text);
        self.goal.ids.push(id);
        self.active = turn.into();
        self.goal.verdict = "working".into();
    }
    pub fn report(&self, limits: (u8, u8)) -> String {
        let g = &self.goal;
        let mut r = format!(
            "Reviewer {} · reviews left {} · continuations left {}\n",
            if g.model.is_empty() {
                "same model as worker"
            } else {
                &g.model
            },
            limits.0.saturating_sub(g.reviews),
            limits.1.saturating_sub(g.retries)
        );
        for (i, t) in self.requests().iter().enumerate() {
            r += &format!(
                "{} · {t}\n",
                if i == 0 { "Objective" } else { "Correction" }
            )
        }
        for p in &self.inactive {
            if let Some(t) = p.ids.first().and_then(|id| self.messages.get(id)) {
                r += &format!("Inactive · {}\n", t.chars().take(160).collect::<String>())
            }
        }
        for f in g.facts.iter().rev().take(24) {
            r += &format!("{} · {} · {}\n", f.kind, f.status, f.id)
        }
        format!(
            "{r}Verdict · {}\n{}\nContinuations · {}\nThread totals · {:?}\nProvider tokens when reported. Price unknown.",
            g.verdict,
            g.detail,
            g.reasons.join(", "),
            self.stats
        )
    }
}
pub(super) fn command(v: &Value) -> String {
    let arg = v["arguments"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or(Value::Null);
    if let Some(name) = v["name"].as_str()
        && consequential(kind(name))
    {
        return format!("{name} {arg}");
    }
    arg["cmd"]
        .as_str()
        .or(arg["command"].as_str())
        .or(v["input"].as_str())
        .or(v["name"].as_str())
        .unwrap_or_default()
        .to_owned()
}
pub(super) fn kind(s: &str) -> &'static str {
    if any(s, &["git push", "gh pr merge"]) {
        "push"
    } else if any(
        s,
        &[
            " deploy",
            "deploy ",
            "publish ",
            "release create",
            "migrations apply",
            "db push",
        ],
    ) {
        "publish"
    } else if any(
        s,
        &[
            "send_message",
            "send_email",
            "delete_",
            "rm -rf ",
            "charge_",
        ],
    ) {
        "external"
    } else if any(s, &[" install ", "install.sh", "install.py"]) {
        "install"
    } else if any(
        s,
        &[
            " test",
            "test ",
            "test.sh",
            "test.py",
            "go test",
            "cargo test",
            "npm test",
            "bun test",
            "pnpm test",
            "cmp ",
            " check",
            "pytest",
            "verify",
            "typecheck",
            "lint",
            " diff --check",
            "assert ",
        ],
    ) {
        "check"
    } else if s.contains("build") {
        "build"
    } else if any(
        s,
        &[
            "apply_patch",
            "*** Begin Patch",
            " >",
            "write_file",
            "sed -i",
        ],
    ) {
        "edit"
    } else {
        "inspect"
    }
}
pub(super) fn consequential(k: &str) -> bool {
    matches!(k, "external" | "push" | "publish" | "install")
}
pub(super) fn key(cmd: &str) -> u64 {
    hash(
        cmd.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .as_str(),
    )
}
fn job(s: &str) -> Option<String> {
    for marker in ["session ID ", "session_id\":", "session_id=", "cell ID "] {
        if let Some((_, n)) = s.split_once(marker) {
            let id: String = n
                .trim_start()
                .trim_start_matches('"')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}
impl Goal {
    pub fn duplicate(&self, cmd: &str, id: &str) -> bool {
        consequential(kind(cmd))
            && self.facts.iter().any(|f| {
                f.id != id
                    && f.key == key(cmd)
                    && !matches!(f.status.as_str(), "failed" | "prevented")
            })
    }
    pub fn observe(&mut self, v: &Value) {
        let Some(id) = v["call_id"].as_str() else {
            return;
        };
        match v["type"].as_str() {
            Some("function_call" | "custom_tool_call") => {
                if self.facts.iter().any(|f| f.id == id) {
                    return;
                }
                let cmd = command(v);
                let mut fact = Fact {
                    id: id.into(),
                    kind: kind(&cmd).into(),
                    key: key(&cmd),
                    command: cmd,
                    status: "attempted".into(),
                    ..Default::default()
                };
                if let Some(j) = job(v["arguments"].as_str().unwrap_or_default())
                    && let Some(old) = self.facts.iter_mut().find(|f| f.job.as_ref() == Some(&j))
                {
                    fact.kind = old.kind.clone();
                    fact.key = old.key;
                    fact.command = old.command.clone();
                    old.job = None;
                    old.status = "superseded".into();
                }
                self.facts.push(fact)
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                let Some(i) = self.facts.iter().rposition(|f| f.id == id) else {
                    return;
                };
                let f = &mut self.facts[i];
                if f.status == "prevented" {
                    return;
                }
                let out = &v["output"];
                let raw = out
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| out.to_string());
                let s = raw.to_lowercase();
                let exit = ["process exited with code ", "exit code: ", "\"exit_code\":"]
                    .iter()
                    .find_map(|m| {
                        s.rsplit_once(m).and_then(|(_, x)| {
                            x.split(|c: char| !c.is_ascii_digit() && c != '-' && !c.is_whitespace())
                                .next()?
                                .split_whitespace()
                                .next()?
                                .parse::<i32>()
                                .ok()
                        })
                    });
                f.job = job(&raw);
                f.status = if f.job.is_some() && exit.is_none() {
                    "running"
                } else if any(
                    &s,
                    &[
                        "timed out",
                        "timeout expired",
                        "connection lost",
                        "interrupted",
                    ],
                ) {
                    "uncertain"
                } else if exit.is_some_and(|x| x != 0)
                    || any(
                        &s,
                        &[
                            "test result: failed",
                            "tests failed:",
                            "permission denied",
                            "approval denied",
                            "\"success\":false",
                        ],
                    )
                {
                    "failed"
                } else if f.kind == "check"
                    && (s.contains("skipped") && !any(&s, &["0 skipped", "skipped: 0"]))
                {
                    "skipped"
                } else if exit == Some(0)
                    || s.contains("\"success\":true")
                    || s.contains("test result: ok")
                {
                    "confirmed"
                } else {
                    "uncertain"
                }
                .into();
                f.excerpt = raw[raw.ceil_char_boundary(raw.len().saturating_sub(1400))..].into();
                let k = f.key;
                for prev in &mut self.facts[..i] {
                    if prev.key == k && !consequential(&prev.kind) {
                        prev.status = "superseded".into()
                    }
                }
            }
            _ => {}
        }
    }
    pub fn evidence(&self) -> Vec<Value> {
        self.facts.iter().rev().take(24).map(|f|json!({"id":f.id,"kind":f.kind,"status":f.status,"command":f.command.chars().take(500).collect::<String>(),"result":f.excerpt})).collect()
    }
    pub fn gap(&self, requests: &[&str], draft: &str) -> Option<(&'static str, String)> {
        let d = draft.to_lowercase();
        let req = requests.join("\n").to_lowercase();
        if any(
            &d,
            &[
                "blocked",
                "quota",
                "need your",
                "cannot access",
                "unable to access",
                "permission denied",
                "which option",
                "requires your",
                "please confirm",
            ],
        ) {
            return None;
        }
        let correction = requests.last().unwrap_or(&"").to_lowercase();
        let mut inspected = false;
        for f in self.facts.iter().rev() {
            inspected |= f.kind == "inspect" && f.status == "confirmed";
            if !inspected
                && consequential(&f.kind)
                && matches!(f.status.as_str(), "attempted" | "uncertain" | "running")
            {
                return Some((
                    "external outcome",
                    format!(
                        "Requested delivery: {} ({}) is {}. Inspect the external state read-only, never repeat the action. Ask if still uncertain.",
                        f.kind, f.id, f.status
                    ),
                ));
            }
            if requests.len() > 1
                && any(
                    &correction,
                    &["skip ", "don't ", "do not ", "only ", "instead "],
                )
            {
                continue;
            }
            if matches!(f.kind.as_str(), "check" | "build")
                && matches!(f.status.as_str(), "failed" | "running" | "skipped")
                && (req.contains(&f.kind) || any(&req, &["test", "verify", "parity", "coverage"]))
                && !any(&f.command, &["unrelated", "background server"])
            {
                return Some((
                    "required check",
                    format!(
                        "Requested verification: {} {} is {}. Inspect relevance and current state, resolve and verify if in scope. Do not restart a running job.",
                        f.kind, f.id, f.status
                    ),
                ));
            }
        }
        for (k, words) in [
            (
                "push",
                &["push to", "git push", "push it", "land on", "land it"][..],
            ),
            ("publish", &["publish it", "deploy to", "ship it"][..]),
            ("install", &["install the", "install it"][..]),
            ("build", &["build and", "build the"][..]),
            ("check", &["run the tests", "run tests", "test it"][..]),
        ] {
            if any(&req, words)
                && !any(
                    requests.last().unwrap_or(&"").to_lowercase().as_str(),
                    &["skip ", "don't ", "do not ", "only ", "instead "],
                )
                && !self.facts.iter().any(|f| f.kind == k)
                && !d.contains(k)
            {
                return Some((
                    "delivery",
                    format!(
                        "Request includes {k}, omitted in proposed answer and tool records. Inspect actual state first. Complete only if outstanding and authorized."
                    ),
                ));
            }
        }
        if any(
            &d,
            &[
                "still missing",
                "haven't implemented",
                "didn't run",
                "not yet implemented",
                "tests still fail",
                "left to do",
                "not tested",
                "haven’t run",
            ],
        ) {
            return Some((
                "acknowledged gap",
                format!(
                    "Proposed answer acknowledges outstanding work: {}. Check against the request and resolve material gaps.",
                    draft.chars().take(500).collect::<String>()
                ),
            ));
        }
        if self
            .facts
            .iter()
            .rev()
            .find(|f| matches!(f.kind.as_str(), "edit" | "check"))
            .is_some_and(|f| f.kind == "edit")
            && !any(&d, &["verified", "tested", "checked"])
            && !any(
                &req,
                &["skip test", "no tests", "do not run tests", "don't test"],
            )
        {
            return Some(("verification","Implementation edit recorded without verification in evidence or answer. Inspect the changed behavior and verify within scope.".into()));
        }
        None
    }
    pub fn progress(&self) -> u64 {
        hash(
            &self
                .facts
                .iter()
                .filter(|f| f.status != "superseded")
                .map(|f| {
                    let result = f
                        .excerpt
                        .lines()
                        .filter(|l| {
                            !starts(
                                l,
                                &[
                                    "Chunk ID:",
                                    "Wall time:",
                                    "Process exited",
                                    "Original token count:",
                                    "Process running with session ID",
                                ],
                            )
                        })
                        .collect::<String>();
                    format!("{}{}{}", f.key, f.status, result)
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<String>(),
        )
    }
}
