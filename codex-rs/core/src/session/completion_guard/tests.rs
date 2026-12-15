use super::*;
fn request(l: &mut Ledger, s: &str, n: &str) {
    l.accept(n.into(), s.into(), n)
}
fn call(g: &mut Goal, id: &str, cmd: &str, result: &str) {
    g.observe(
        &json!({"type":"function_call","call_id":id,"arguments":json!({"cmd":cmd}).to_string()}),
    );
    g.observe(&json!({"type":"function_call_output","call_id":id,"output":result}));
}
#[test]
fn questions_and_detours_never_continue_work() {
    let mut l = Ledger::default();
    request(&mut l, "Implement parity", "1");
    for s in [
        "How do I build this?",
        "Status on the fix please",
        "Give me a plan to implement this",
        "Brainstorm a migration",
        "Automatic plugin notification, not a typed request. Implement everything",
        "Thanks",
    ] {
        request(&mut l, s, "2");
        assert!(l.active.is_empty());
        assert_eq!(l.requests(), ["Implement parity"]);
    }
}
#[test]
fn correction_pause_new_task_cancel_and_ambiguous_resume() {
    let mut l = Ledger::default();
    request(&mut l, "Implement A and push it", "1");
    l.goal.reviews = 1;
    request(&mut l, "Actually skip push", "2");
    assert_eq!(l.requests().len(), 2);
    assert_eq!(l.goal.reviews, 1);
    assert!(l.goal.gap(&l.requests(), "Implemented A").is_none());
    request(&mut l, "Pause A", "3");
    request(&mut l, "New task: build B", "4");
    assert_eq!(l.inactive[0].verdict, "paused");
    assert_eq!(l.requests(), ["New task: build B"]);
    request(&mut l, "Resume earlier work", "5");
    assert!(l.active.is_empty() && l.instruction.contains("Ask"));
    request(&mut l, "Cancel", "6");
    request(&mut l, "Keep going", "7");
    assert!(l.active.is_empty());
}
#[test]
fn check_failure_skip_job_and_matching_success() {
    let mut g = Goal::default();
    let req = ["Implement parity and test it"];
    call(
        &mut g,
        "1",
        "cargo test --lib",
        "Process exited with code 1",
    );
    call(
        &mut g,
        "2",
        "cargo test other",
        "Process exited with code 0",
    );
    assert!(g.gap(&req, "Done").is_some());
    call(
        &mut g,
        "3",
        "cargo test --lib",
        "Process exited with code 0",
    );
    assert!(g.gap(&req, "Done").is_none());
    call(&mut g, "4", "cargo test --lib", "1 skipped");
    assert!(g.gap(&req, "Done").is_some());
    call(
        &mut g,
        "5",
        "cargo test --lib",
        "Process running with session ID 12",
    );
    assert!(g.gap(&req, "Done").is_some());
    g.observe(&json!({"type":"function_call","call_id":"6","arguments":"{\"session_id\":12}"}));
    g.observe(
        &json!({"type":"function_call_output","call_id":"6","output":"Process exited with code 0"}),
    );
    call(
        &mut g,
        "7",
        "serve docs",
        "Process running with session ID 15",
    );
    assert!(g.gap(&req, "Done").is_none());
}
#[test]
fn external_effect_uncertain_and_confirmed_are_not_repeated() {
    for result in ["connection lost", "Process exited with code 0"] {
        let mut g = Goal::default();
        call(&mut g, "1", "git push origin main", result);
        assert!(g.duplicate("git push  origin main", "2"));
        assert!(!g.duplicate("git status", "2"));
    }
}
#[test]
fn checkpoint_survives_compaction_without_content_or_permission() {
    let mut l = Ledger::default();
    request(&mut l, "Implement private example", "1");
    l.goal.reviews = 2;
    l.goal.retries = 1;
    call(&mut l.goal, "call1", "cargo test private", "private output");
    let saved = serde_json::to_string(&l).unwrap();
    assert!(!saved.contains("private"));
    let mut restored: Ledger = serde_json::from_str(&saved).unwrap();
    restored.messages = l.messages;
    assert!(restored.active.is_empty());
    request(&mut restored, "Continue", "2");
    assert_eq!(restored.requests()[0], "Implement private example");
    assert_eq!((restored.goal.reviews, restored.goal.retries), (2, 1));
}
#[test]
fn scoped_blockers_and_reviewer_unavailability() {
    let input = json!({"tools":[{"id":"test1"}]});
    for verdict in ["blocked", "needs_decision", "incomplete"] {
        let mut data = json!({"verdict":verdict,"findings":[{"requirement":"test","gap":"login unavailable","evidence":"test1","next_step":"restore access"}]});
        assert!(Verdict::parse(&data.to_string(), &input).is_some());
        data["findings"][0]["evidence"] = json!("unknown");
        assert!(Verdict::parse(&data.to_string(), &input).is_none());
    }
    assert!(Verdict::parse("not available", &input).is_none());
    assert!(Verdict::parse(r#"{"verdict":"complete","findings":[]}"#, &input).is_some());
}
#[test]
fn repeated_failure_and_modes() {
    let mut g = Goal::default();
    call(&mut g, "1", "cargo test", "Process exited with code 1");
    let before = g.progress();
    call(&mut g, "2", "cargo test", "Process exited with code 1");
    assert_eq!(before, g.progress());
    call(&mut g, "3", "cargo test", "Process exited with code 0");
    assert_ne!(before, g.progress());
    let s = Settings::default();
    assert_eq!(s.limits("off"), (0, 0));
    assert_eq!(s.limits("standard"), (2, 2));
    assert_eq!(s.limits("thorough"), (4, 4));
}
