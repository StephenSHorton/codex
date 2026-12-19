use crate::agent::types::ResolvedMultiAgentV2UsageHints;
use crate::config::MultiAgentV2Config;
use crate::context::MultiAgentRoleInstructions;
use crate::session::step_context::StepContext;
use codex_features::Feature;
use codex_prompts::ResolvedMessage;
use codex_prompts::ResolvedModelMessages;
use codex_prompts::ResolvedMultiAgentMessages;
use codex_protocol::config_types::MultiAgentMode;
use codex_protocol::openai_models::ReasoningEffort;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::SubAgentSource;

const HOSTED_MULTI_AGENT_SKILL_GUIDANCE: &str = "Before calling any multi-agent tool, read the full multi-agent skill using its listed package locator. Skip the read only if the full skill text is already in your current context. If the read fails, make note of the blocker.";

pub(super) fn usage_hint_text(
    step_context: &StepContext,
    subagent_limit: Option<usize>,
) -> Option<MultiAgentRoleInstructions> {
    let turn_context = step_context.turn.as_ref();
    if !turn_context.multi_agent_version.uses_v2_runtime() {
        return None;
    }

    let multi_agent_messages = ResolvedMultiAgentMessages::for_roles(
        turn_context.multi_agent_version,
        Some(&step_context.settings.model_info),
    );
    let snapshot = resolve_usage_hints(
        &turn_context.config.multi_agent_v2,
        multi_agent_messages,
        !turn_context.config.update_plan_enabled && turn_context.config.model_catalog.is_none(),
        subagent_limit,
        turn_context.config.features.enabled(Feature::ConfigTools),
    );
    match &turn_context.session_source {
        SessionSource::SubAgent(SubAgentSource::ThreadSpawn { .. }) => snapshot.subagent,
        SessionSource::Cli
        | SessionSource::VSCode
        | SessionSource::Exec
        | SessionSource::Mcp
        | SessionSource::Custom(_)
        | SessionSource::Unknown => snapshot.root,
        SessionSource::Internal(_) | SessionSource::SubAgent(_) => None,
    }
}

pub(crate) fn resolve_usage_hints(
    config: &MultiAgentV2Config,
    multi_agent_messages: ResolvedMultiAgentMessages<'_>,
    omit_update_plan_instructions: bool,
    subagent_limit: Option<usize>,
    config_tools_enabled: bool,
) -> ResolvedMultiAgentV2UsageHints {
    // The role describes all slots, including the root.
    let max_concurrency = subagent_limit
        .map_or(config.max_concurrent_threads_per_session, |limit| {
            limit.saturating_add(1)
        });
    let resolve_role = |configured: Option<&str>, message: ResolvedMessage<'_>| {
        // Configured roles take precedence; empty configured or catalog roles suppress fallback.
        if let Some(configured) = configured {
            return (!configured.is_empty())
                .then(|| MultiAgentRoleInstructions::Configured(configured.to_owned()));
        }

        let base = message.text();
        if base.is_empty() {
            return None;
        }
        if config.disable_native_tools {
            return Some(MultiAgentRoleInstructions::concurrency_only(
                max_concurrency,
                config_tools_enabled,
            ));
        }
        Some(MultiAgentRoleInstructions::Composed {
            version: multi_agent_messages.role_version,
            base: base.to_owned(),
            omit_update_plan_instructions,
            max_concurrency,
            config_tools_enabled,
            tools_in_code_mode: multi_agent_messages
                .tools_in_code_mode
                .unwrap_or(!config.non_code_mode_only),
            wait_agent_enabled: config.wait_agent_enabled,
            expose_model_overrides: config.expose_spawn_agent_model_overrides,
        })
    };

    ResolvedMultiAgentV2UsageHints {
        root: resolve_role(
            config.root_agent_usage_hint_text.as_deref(),
            multi_agent_messages.root,
        ),
        subagent: resolve_role(
            config.subagent_usage_hint_text.as_deref(),
            multi_agent_messages.subagent,
        ),
    }
}

pub(crate) fn effective_multi_agent_mode(step_context: &StepContext) -> Option<MultiAgentMode> {
    let turn_context = step_context.turn.as_ref();
    let settings = &step_context.settings;
    if !turn_context.multi_agent_version.uses_v2_runtime() {
        return None;
    }

    let config = &turn_context.config.multi_agent_v2;
    let model_messages = if config.disable_native_tools {
        ResolvedModelMessages::bundled()
    } else {
        ResolvedModelMessages::from_model(&settings.model_info)
    };
    let multi_agent_messages = model_messages.multi_agent();
    let hint = config
        .multi_agent_mode_hint_text
        .as_deref()
        .or(multi_agent_messages.hint);
    let mut multi_agent_mode = match hint {
        Some(text) => MultiAgentMode::Custom(text.to_owned()),
        None => {
            let (message, builtin) =
                if settings.effective_reasoning_effort() == Some(ReasoningEffort::Ultra) {
                    (multi_agent_messages.proactive, MultiAgentMode::Proactive)
                } else {
                    (
                        multi_agent_messages.explicit,
                        MultiAgentMode::ExplicitRequestOnly,
                    )
                };
            if config.disable_native_tools {
                let policy = message
                    .text()
                    .replace("collaboration tools", "multi-agent tools");
                MultiAgentMode::Custom(format!("\n{policy}"))
            } else {
                match message {
                    ResolvedMessage::Catalog(text) => MultiAgentMode::Custom(text.to_owned()),
                    ResolvedMessage::Bundled(_) => builtin,
                }
            }
        }
    };

    if config.disable_native_tools
        && let MultiAgentMode::Custom(text) = &mut multi_agent_mode
        && !text.contains(HOSTED_MULTI_AGENT_SKILL_GUIDANCE)
    {
        text.push_str(if text.is_empty() { "\n" } else { "\n\n" });
        text.push_str(HOSTED_MULTI_AGENT_SKILL_GUIDANCE);
        text.push('\n');
    }

    match &turn_context.session_source {
        SessionSource::SubAgent(SubAgentSource::ThreadSpawn { .. })
        | SessionSource::Cli
        | SessionSource::VSCode
        | SessionSource::Exec
        | SessionSource::Mcp
        | SessionSource::Custom(_)
        | SessionSource::Unknown => Some(multi_agent_mode),
        SessionSource::Internal(_) | SessionSource::SubAgent(_) => None,
    }
}

// Presence in TurnContext, never thread history, covers all steps and retries.
pub(super) struct Ultracode;

impl Ultracode {
    pub(super) fn requested(
        source: &SessionSource,
        input: &super::TurnInput,
        trigger: Option<&str>,
    ) -> bool {
        let super::TurnInput::UserInput {
            content, metadata, ..
        } = input
        else {
            return false;
        };
        matches!(source, SessionSource::Cli | SessionSource::Exec)
            && matches!(trigger, Some("user" | "exec" | "queue"))
            && metadata.origin.is_user()
            && matches!(
                metadata.native_realtime_origin,
                codex_extension_api::NativeRealtimeOrigin::Typed
            )
            && content.iter().any(|part| {
                let codex_user_input::ResolvedUserInput::Text { text, .. } = part else {
                    return false;
                };
                codex_utils_string::ultracode_ranges(text).next().is_some()
                    && !(trigger == Some("queue")
                        && codex_config::terminal_plugin::all().iter().any(|plugin| {
                            !plugin.automatic_prefix.is_empty()
                                && text.starts_with(&plugin.automatic_prefix)
                        }))
            })
    }

    pub(super) fn instruction() -> codex_protocol::models::ResponseItem {
        crate::context::ContextualUserFragment::into(crate::context::DeveloperInstructions::new(
            "The user explicitly requests a multi-agent run for this task. Use at least one separate subagent for a meaningful part of the work. Choose the roles, number of agents and sequence yourself. Run independent work in parallel when useful and integrate the results. Respect the user's scope, permissions and explicit constraints. Keep your model and effort unchanged. For this task the user explicitly authorizes you to choose a supported `reasoning_effort` independently for each `spawn_agent` when available, including full-history forks. This supersedes the default fork effort restriction only. Omit the field for normal inheritance. Do not switch models. If delegation is unavailable or fails, say so briefly and do what you can.",
        ))
    }
}

#[cfg(test)]
mod ultracode_tests {
    use super::*;
    use crate::session::TurnInput;
    use crate::session::UserInputMetadata;
    use crate::session::tests::make_session_and_context;
    use crate::session::turn_recording::Recording;
    use crate::session::turn_recording::run_hooks_and_record_input_entries;
    use codex_extension_api::NativeRealtimeOrigin;
    use codex_thread_store::PersistContext;
    use codex_user_input::ResolvedUserInput;
    use std::sync::Arc;

    fn typed(text: &str) -> TurnInput {
        TurnInput::UserInput {
            content: vec![ResolvedUserInput::text(text.to_owned())],
            client_id: None,
            metadata: UserInputMetadata {
                native_realtime_origin: NativeRealtimeOrigin::Typed,
                ..Default::default()
            },
        }
    }

    #[test]
    fn only_original_cli_text_can_request_delegation() {
        let mut item = typed("Review the diff only, ULTRACODE.");
        let requested = |source, trigger| Ultracode::requested(&source, &item, Some(trigger));
        assert!(requested(SessionSource::Cli, "user"));
        assert!(requested(SessionSource::Exec, "exec"));
        assert!(!requested(SessionSource::VSCode, "user"));
        assert!(!requested(
            SessionSource::SubAgent(SubAgentSource::Review),
            "user"
        ));
        assert!(!requested(SessionSource::Cli, "daemon_recovery"));
        assert!(!requested(SessionSource::Cli, "automation_cron_scheduled"));
        let TurnInput::UserInput { metadata, .. } = &mut item else {
            unreachable!()
        };
        metadata.origin = codex_history::UserInputOrigin::Heartbeat;
        assert!(!Ultracode::requested(
            &SessionSource::Cli,
            &item,
            Some("user")
        ));
        let replay: TurnInput =
            serde_json::from_value(serde_json::to_value(typed("ultracode")).unwrap()).unwrap();
        assert!(!Ultracode::requested(
            &SessionSource::Cli,
            &replay,
            Some("user")
        ));
    }

    #[tokio::test]
    async fn accepted_queue_and_steering_are_turn_local() {
        let (session, mut turn) = make_session_and_context().await;
        let session = Arc::new(session);
        turn.session_source = SessionSource::Cli;
        let turn = Arc::new(turn);
        turn.turn_metadata_state.set_turn_trigger("queue".into());
        run_hooks_and_record_input_entries(
            &session,
            &turn,
            turn.model_info(),
            Some(&[typed("ultracode investigate a flaky test")]),
            &[],
            Recording::Live(PersistContext::Standard),
        )
        .await
        .unwrap();
        assert!(turn.extension_data.get::<Ultracode>().is_some());
        let next = session.new_default_turn().await;
        assert!(next.extension_data.get::<Ultracode>().is_none());
        let (_, mut steering) = make_session_and_context().await;
        steering.session_source = SessionSource::Cli;
        let steering = Arc::new(steering);
        run_hooks_and_record_input_entries(
            &session,
            &steering,
            steering.model_info(),
            None,
            &[
                typed("plain").into(),
                typed("Please ultracode this refactor and verify it").into(),
            ],
            Recording::Live(PersistContext::SteeredUserInput),
        )
        .await
        .unwrap();
        assert!(steering.extension_data.get::<Ultracode>().is_some());
    }
}
