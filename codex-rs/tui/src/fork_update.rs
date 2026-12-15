//! Only installed fork packages participate. Never run an updater from the cwd.
use crate::tui::FrameRequester;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

static STATE: AtomicU8 = AtomicU8::new(0);

fn installation() -> Option<(PathBuf, String)> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let package = exe.parent()?.parent()?;
    let id = package.file_name()?.to_str()?;
    if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let root = package.parent()?;
    #[cfg(windows)]
    if root
        != PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Programs/CodexFork")
            .canonicalize()
            .ok()?
    {
        return None;
    }
    #[cfg(not(windows))]
    if !cfg!(target_os = "macos")
        || root.parent()?
            != PathBuf::from(std::env::var_os("HOME")?)
                .join(".local/share")
                .canonicalize()
                .ok()?
    {
        return None;
    }
    Some((root.to_owned(), id.to_owned()))
}

fn state(text: &str, running: &str) -> u8 {
    let mut fields = text.split_whitespace();
    match (fields.next(), fields.next()) {
        (Some("ready"), Some(id)) if id != running => 1,
        (Some("building"), _) => 2,
        (Some("failed"), _) => 3,
        _ => 0,
    }
}

pub(crate) fn start(requester: FrameRequester) {
    let Some((root, running)) = installation() else {
        return;
    };
    // macOS has a launcher, Windows runs the native binary directly.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let Some(python) = option_env!("CODEX_FORK_PYTHON") else {
            return;
        };
        if Command::new(python)
            .args(["-I", "-B"])
            .arg(root.join("update_windows.py"))
            .arg("auto")
            .current_dir(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000200) // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
            .spawn()
            .is_err()
        {
            STATE.store(3, Ordering::Relaxed);
            return;
        }
    }
    tokio::spawn(async move {
        let path = root.join("update-state");
        loop {
            if let Ok(text) = tokio::fs::read_to_string(&path).await {
                let next = state(&text, &running);
                if STATE.swap(next, Ordering::Relaxed) != next {
                    requester.schedule_frame();
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    });
}

pub(crate) fn label(width: u16) -> Option<&'static str> {
    label_for(STATE.load(Ordering::Relaxed), width)
}

fn label_for(status: u8, width: u16) -> Option<&'static str> {
    let (long, short) = match status {
        1 => ("Fork updated · /restart", "Update ready"),
        2 => ("Building fork update", "Updating"),
        3 => ("Fork update failed", "Update failed"),
        _ => return None,
    };
    if width >= 44 {
        Some(long)
    } else if width >= 16 {
        Some(short)
    } else {
        None
    }
}

#[test]
fn footer_tracks_build_and_running_package() {
    assert_eq!(state("ready abc", "abc"), 0);
    assert_eq!(state("ready def", "abc"), 1);
    assert_eq!(state("failed", "abc"), 3);
    assert_eq!(state("building def", "abc"), 2);
    assert_eq!(state("", "abc"), 0);
    assert_eq!(label_for(1, 12), None);
    assert_eq!(label_for(1, 20), Some("Update ready"));
    assert!(label_for(1, 80).unwrap().contains("/restart"));
}
