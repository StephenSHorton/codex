//! Re-enter the interactive CLI only after the old runtime and its thread writer are gone.
use crate::TuiCli;
use anyhow::Context;
use clap::ValueEnum;
use codex_protocol::ThreadId;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

pub(super) struct Restart {
    pub flags: Vec<OsString>,
    pub thread: Option<ThreadId>,
}

// Carry launch settings, never a prompt, images, picker, fork or worktree creation.
pub(super) fn flags(cli: &TuiCli) -> Vec<OsString> {
    let mut args = Vec::new();
    for (enabled, flag) in [
        (cli.no_alt_screen, "--no-alt-screen"),
        (cli.no_daemon, "--no-daemon"),
        (cli.strict_config, "--strict-config"),
        (cli.oss, "--oss"),
        (cli.web_search, "--search"),
        (cli.auto_review, "--approve-for-me"),
    ] {
        if enabled {
            args.push(OsString::from(flag));
        }
    }
    if let Some(profile) = &cli.config_profile_v2 {
        args.push(format!("--profile={}", profile.as_str()).into());
    }
    if let Some(provider) = &cli.oss_provider {
        args.push(format!("--local-provider={provider}").into());
    }
    if let Some(mode) = cli.sandbox_mode.and_then(|mode| mode.to_possible_value()) {
        args.push(format!("--sandbox={}", mode.get_name()).into());
    }
    if let Some(policy) = cli
        .approval_policy
        .and_then(|policy| policy.to_possible_value())
    {
        args.push(format!("--ask-for-approval={}", policy.get_name()).into());
    }
    if let Some(cwd) = &cli.cwd {
        args.extend(["--cd".into(), cwd.as_os_str().to_owned()]);
    }
    for path in &cli.add_dir {
        args.extend(["--add-dir".into(), path.as_os_str().to_owned()]);
    }
    for entry in &cli.config_overrides.raw_overrides {
        args.push(format!("--config={entry}").into());
    }
    args
}

// The fork launcher resolves current before exec. Resolve it again on restart,
// but never redirect a development binary or look up a command on PATH.
fn executable(running: &Path, home: Option<&Path>) -> PathBuf {
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && let Ok(root) = PathBuf::from(local)
            .join("Programs/CodexFork")
            .canonicalize()
        && let Ok(exe) = running.canonicalize()
        && exe.ancestors().nth(3) == Some(root.as_path())
        && let Ok(active) = root.join("bin/codex.exe").canonicalize()
        && active.ancestors().nth(3) == Some(root.as_path())
        && active.is_file()
    {
        return active;
    }
    let Some(home) = home else {
        return running.to_owned();
    };
    // Keep existing installs in place. A fork package lives under one
    // installation directory directly beneath the user's local share.
    let Some(root) = running.ancestors().nth(3) else {
        return running.to_owned();
    };
    if root.parent() != Some(home.join(".local/share").as_path()) {
        return running.to_owned();
    }
    let is_package = |path: &Path| {
        let Ok(relative) = path.strip_prefix(&root) else {
            return false;
        };
        let Some((sha, rest)) = relative
            .as_os_str()
            .to_str()
            .and_then(|s| s.split_once('/'))
        else {
            return false;
        };
        sha.len() == 40 && sha.bytes().all(|c| c.is_ascii_hexdigit()) && rest == "bin/codex"
    };
    if is_package(running)
        && let Ok(active) = root.join("current/bin/codex").canonicalize()
        && is_package(&active)
        && active.is_file()
    {
        return active;
    }
    running.to_owned()
}

impl Restart {
    pub fn run(
        &self,
        original_path: Option<OsString>,
        remote_control_disabled: bool,
    ) -> anyhow::Result<()> {
        let running = std::env::current_exe()?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let target = executable(&running, home.as_deref());
        let mut cmd = Command::new(target);
        cmd.args(&self.flags);
        if let Some(id) = self.thread {
            cmd.arg("resume").arg(id.to_string());
        }
        // arg0 prepends temporary helper paths which no longer exist at this point.
        if let Some(path) = original_path {
            cmd.env("PATH", path);
        } else {
            cmd.env_remove("PATH");
        }
        if remote_control_disabled {
            cmd.env("CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED", "1");
        }
        let recovery = || match self.thread {
            Some(id) => format!("Restart failed. Reopen this conversation with codex resume {id}"),
            None => "Restart failed. Run codex to start again.".to_string(),
        };
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            Err(cmd.exec()).with_context(recovery)
        }
        #[cfg(not(unix))]
        {
            let status = cmd.status().with_context(recovery)?;
            std::process::exit(status.code().unwrap_or(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn restart_keeps_launch_options_without_replaying_inputs() {
        let cli = TuiCli::try_parse_from([
            "codex",
            "first message",
            "-C",
            "/tmp/a b",
            "--no-alt-screen",
            "--no-daemon",
            "-s",
            "read-only",
            "-a",
            "on-request",
            "--profile",
            "work",
            "--image",
            "test.png",
        ])
        .unwrap();
        let args = flags(&cli);
        let next =
            TuiCli::try_parse_from(std::iter::once(OsString::from("codex")).chain(args.clone()))
                .unwrap();
        assert!(next.prompt.is_none() && next.images.is_empty());
        assert_eq!(next.cwd, cli.cwd);
        assert!(next.no_alt_screen && next.no_daemon);
        assert_eq!(flags(&next), args);
        assert!(args.contains(&OsString::from("--sandbox=read-only")));
        assert!(args.contains(&OsString::from("--ask-for-approval=on-request")));
        assert!(args.contains(&OsString::from("--profile=work")));
    }

    #[test]
    fn restart_only_follows_an_installed_fork_package() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let root = home.join(".local/share/codex-fork");
        let running = root.join("a".repeat(40)).join("bin/codex");
        let dev = home.join("target/dev-small/codex");
        assert_eq!(executable(&running, Some(&home)), running);
        #[cfg(unix)]
        {
            let active = root.join("b".repeat(40)).join("bin/codex");
            std::fs::create_dir_all(active.parent().unwrap()).unwrap();
            std::fs::write(&active, b"test").unwrap();
            std::os::unix::fs::symlink(active.ancestors().nth(2).unwrap(), root.join("current"))
                .unwrap();
            assert_eq!(executable(&running, Some(&home)), active);
        }
        assert_eq!(executable(&dev, Some(&home)), dev);
    }
}
