//! Archive notifications freeze cached threads; external unarchive resumes the displayed thread.
//! Archive metadata is separate from attachment; archived channels only replay cached events.

use super::*;
use crate::chatwidget::ReadOnlyThread;

pub(super) fn read_only_reason(
    error: &color_eyre::Report,
    thread_id: ThreadId,
) -> Option<ReadOnlyThread> {
    if crate::session_start::is_archived_session_error(error, thread_id) {
        Some(ReadOnlyThread::Archived)
    } else if crate::app_server_session::is_active_writer_error(error) {
        Some(ReadOnlyThread::ExternalWriter)
    } else {
        None
    }
}

pub(super) fn show_read_only_thread(app: &mut App, thread_id: ThreadId, reason: ReadOnlyThread) {
    let channel = app.ensure_thread_channel(thread_id);
    match reason {
        ReadOnlyThread::Archived | ReadOnlyThread::Unarchived => {
            channel.archived = reason == ReadOnlyThread::Archived;
            channel.mark_replay_only();
        }
        ReadOnlyThread::ExternalWriter => channel.mark_external_writer(),
    }
    app.chat_widget.show_read_only_thread(reason);
}

pub(super) fn update_archived_thread(
    app: &mut App,
    thread_id: ThreadId,
    notification: &ServerNotification,
) {
    let Some(channel) = app.threads.thread_event_channels.get_mut(&thread_id) else {
        return;
    };
    match notification {
        ServerNotification::ThreadArchived(_) => {
            channel.archived = true;
            channel.mark_replay_only();
        }
        ServerNotification::ThreadUnarchived(_) if channel.archived => {
            channel.archived = false;
        }
        _ => return,
    }
    let resume = !channel.archived;
    if app.current_displayed_thread_id() == Some(thread_id) {
        show_cached_read_only_thread(app, thread_id);
        if resume {
            app.app_event_tx
                .send(AppEvent::ResumeUnarchivedThread(thread_id));
        }
    }
}

pub(super) async fn resume_after_unarchive(
    app: &mut App,
    tui: &mut tui::Tui,
    app_server: &mut AppServerSession,
    thread_id: ThreadId,
) {
    // Consume the transition before resuming so a queued notification cannot retry it.
    show_read_only_thread(app, thread_id, ReadOnlyThread::Unarchived);
    Box::pin(resume_displayed_thread(app, tui, app_server, thread_id)).await;
}

pub(super) async fn resume_displayed_thread(
    app: &mut App,
    tui: &mut tui::Tui,
    app_server: &mut AppServerSession,
    thread_id: ThreadId,
) {
    if app.root_thread_id() != Some(thread_id) {
        if let Some(channel) = app.threads.thread_event_channels.get_mut(&thread_id) {
            channel.archived = false;
        }
        if let Err(error) = app.select_agent_thread(tui, app_server, thread_id).await {
            app.chat_widget
                .add_error_message(format!("Failed to reopen agent: {error}"));
        }
        return;
    }
    let target = SessionTarget {
        backend_id: app_server.backend_id(),
        path: app
            .root_session()
            .await
            .and_then(|session| session.rollout_path),
        thread_id,
        cwd: None,
        history_mode: None,
    };
    if let Ok(AppRunControl::Exit(_)) = app.resume_target_session(tui, app_server, target).await {
        app.app_event_tx.send(AppEvent::Exit(ExitMode::Immediate));
    }
    // A writer conflict does not establish that the thread was unarchived.
    // Keep the archive flag if resume could not replace the archived view.
    if app.current_displayed_thread_id() == Some(thread_id)
        && !app.chat_widget.is_archived_view()
        && let Some(channel) = app.threads.thread_event_channels.get_mut(&thread_id)
    {
        channel.archived = false;
    }
}

pub(super) fn show_cached_read_only_thread(app: &mut App, thread_id: ThreadId) {
    let Some(channel) = app.threads.thread_event_channels.get(&thread_id) else {
        return;
    };
    let reason = if channel.archived {
        ReadOnlyThread::Archived
    } else if channel.attachment() == ThreadEventAttachment::ExternalWriter {
        ReadOnlyThread::ExternalWriter
    } else {
        return;
    };
    app.chat_widget.show_read_only_thread(reason);
}

pub(super) fn can_wait(app: &App, server: &AppServerSession, id: ThreadId) -> bool {
    server.uses_embedded_app_server()
        && app.current_displayed_thread_id() == Some(id)
        && app.root_thread_id() == Some(id)
        && app.chat_widget.is_external_writer_view()
        && !app.chat_widget.fork_in_progress
}

/// Stock servers normally keep an idle thread for sixty seconds after the last
/// client disconnects. Continue while the same locked view is displayed, even
/// when the original turn or the server's cleanup takes longer than that.
pub(super) fn check_writer(app: &App, id: ThreadId, token: uuid::Uuid) {
    let path = app
        .config
        .codex_home
        .join("thread-writer-locks")
        .join(format!("{id}.lock"));
    let tx = app.app_event_tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let available = tokio::task::spawn_blocking(move || writer_released(path.as_path()))
            .await
            .ok()
            .flatten();
        tx.send(AppEvent::WriterChecked(id, token, available));
    });
}

/// Advisory only. Normal resume must still acquire the exclusive writer lock.
/// Never remove a lock or interrupt another client to take ownership.
pub(super) fn writer_released(path: &std::path::Path) -> Option<bool> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Some(true),
        Err(_) => return None,
    };
    match file.try_lock_shared() {
        Ok(()) => Some(true),
        Err(std::fs::TryLockError::WouldBlock) => Some(false),
        Err(_) => None,
    }
}
