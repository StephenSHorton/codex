"""Exercise real merges and pushes against disposable local repositories."""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import update as u


class WorkerTest(unittest.TestCase):
    def test_worker_can_raise_low_file_limit_without_lowering_existing_limit(self):
        for soft, hard, wanted in [(256, u.resource.RLIM_INFINITY, 4096), (256, 1024, 1024), (10240, 10240, None)]:
            with self.subTest(soft=soft, hard=hard), mock.patch.object(
                u.resource, "getrlimit", return_value=(soft, hard)
            ), mock.patch.object(u.resource, "setrlimit") as change:
                u.prepare_file_limit()
                if wanted is None:
                    change.assert_not_called()
                else:
                    change.assert_called_once_with(u.resource.RLIMIT_NOFILE, (wanted, hard))


class UpdateTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.up = self.root / "source"
        self.fork = self.root / "fork.git"
        u.run("git", "init", "-q", "-b", "main", self.up, cwd=self.root)
        self.commit("base")
        u.git(self.up, "clone", "--bare", ".", self.fork)
        self.base = u.git(self.up, "rev-parse", "HEAD")
        self.commit("upstream")
        self.old = self.build(None, self.root, "old")
        (self.root / "current").symlink_to(self.old)
        self.repo = self.root / "updater-checkout"
        u.run("git", "init", "-q", self.repo, cwd=self.root)
        for repo in [self.up, self.repo]:
            u.git(repo, "config", "user.name", "Test")
            u.git(repo, "config", "user.email", "test@example.org")

    def commit(self, name):
        (self.up / name).write_text(name)
        u.git(self.up, "add", name)
        u.git(
            self.up,
            "-c",
            "user.email=test@example.org",
            "-c",
            "user.name=Test",
            "commit",
            "-m",
            name,
        )

    def build(self, repo, root, sha):
        package = root / sha
        (package / "bin").mkdir(parents=True)
        binary = package / "bin/codex"
        binary.write_text("#!/bin/sh\nexit 0\n")
        binary.chmod(0o755)
        return package

    def run_update(self, builder=None):
        u.update(self.root, self.fork.as_uri(), self.up.as_uri(), builder or self.build)

    def unchanged(self):
        self.assertEqual((self.root / "current").resolve(), self.old)
        self.assertEqual(u.git(self.fork, "rev-parse", "main"), self.base)

    def test_installed_updater_retains_existing_package_directory(self):
        share = self.root / ".local/share"
        old = share / "older-package-name"
        self.assertEqual(u.installation_root(old / "update.py", self.root), old)
        self.assertEqual(
            u.installation_root(self.repo / "fork/update.py", self.root),
            share / "codex-fork",
        )

    def test_first_update_needs_no_prior_installation(self):
        (self.root / "current").unlink()
        with mock.patch.object(shutil, "which", return_value="/bin/sh") as which:
            self.assertEqual(u.packaged_rg(self.root), Path("/bin/sh").resolve())
            which.assert_called_once_with("rg")
        self.run_update()
        self.assertTrue((self.root / "current/bin/codex").is_file())
        self.assertFalse((self.root / "previous").is_symlink())

    def test_extension_failure_keeps_current_package_and_remote(self):
        def candidate(repo, root, sha):
            package = self.build(repo, root, sha)
            with mock.patch.object(
                u,
                "run",
                side_effect=["codex-cli 1.0.0", RuntimeError("extension failed")],
            ) as check:
                try:
                    u.verify(repo, package)
                finally:
                    self.assertIn(
                        "examples/terminal-plugin/smoke.py", check.call_args.args
                    )

        with self.assertRaisesRegex(RuntimeError, "extension failed"):
            self.run_update(candidate)
        self.unchanged()

    def test_publish_after_build_and_skip_when_current(self):
        self.run_update()
        sha = u.git(self.fork, "rev-parse", "main")
        self.assertEqual(u.git(self.fork, "rev-parse", "main^1"), self.base)
        self.assertEqual(
            u.git(self.fork, "rev-parse", "main^2"), u.git(self.up, "rev-parse", "HEAD")
        )
        self.assertEqual((self.root / "current").resolve().name, sha)
        self.assertFalse((self.root / "previous").is_symlink())
        self.assertEqual(
            (self.root / "update-state").read_text().strip(), f"ready {sha}"
        )
        self.run_update(lambda *a: self.fail("unnecessary rebuild"))

    def test_cleanup_only_unused_packages(self):
        def package(letter):
            path = self.build(None, self.root, letter * 40)
            (path / "codex-package.json").write_text('{"entrypoint":"bin/codex"}')
            (path / ".fork-managed").touch()
            return path

        current, live, stale, legacy = map(package, "abcd")
        (legacy / ".fork-managed").unlink()
        (self.root / "current").unlink()
        (self.root / "current").symlink_to(current)
        (self.root / "previous").symlink_to(stale)
        external = self.root / ("f" * 40)
        external.symlink_to(legacy)
        with mock.patch.object(u.subprocess, "run") as listing:
            listing.return_value.stdout = f"n{live}/bin/codex\n"
            u.prune(self.root)
            self.assertFalse(stale.exists())
            self.assertTrue(legacy.exists())
            self.assertFalse((self.root / "previous").is_symlink())
            listing.return_value.stdout = ""
            u.prune(self.root, include_legacy=True)
            self.assertTrue(legacy.exists())
            listing.return_value.stdout = f"n{live}/bin/codex\n"
            u.prune(self.root, include_legacy=True)
            self.assertFalse(legacy.exists())
            self.assertTrue(external.is_symlink())
            self.assertTrue(live.exists())
            self.assertTrue(current.exists())

    def test_upstream_workspace_addition_keeps_fork_version_and_registry_pin(self):
        rust = self.up / "codex-rs"
        rust.mkdir()
        (rust / "Cargo.toml").write_text(
            '[workspace.package]\nversion = "0.179.0-alpha.3.fork.1"\n'
        )
        local = '[[package]]\nname = "new-member"\nversion = "0.0.0"\n'
        registry = '[[package]]\nname = "third-party"\nversion = "0.0.0"\nsource = "registry+example"\n'
        (rust / "Cargo.lock").write_text(local + registry)
        u.git(self.up, "add", "codex-rs")
        self.commit("added")
        self.run_update()
        self.assertEqual(
            (self.repo / "codex-rs/Cargo.lock").read_text(),
            local.replace("0.0.0", "0.179.0-alpha.3.fork.1") + registry,
        )

    def test_tag_after_merge_advances_version_and_main_keeps_moving(self):
        rust = self.up / "codex-rs"
        rust.mkdir()
        (rust / "Cargo.toml").write_text(
            '[workspace.package]\nversion = "0.179.0-alpha.3.fork.1"\n'
        )
        (rust / "Cargo.lock").write_text(
            '[[package]]\nname = "cli"\nversion = "0.0.0"\n'
        )
        u.git(self.up, "add", "codex-rs")
        self.commit("newer-code")
        self.run_update()
        u.git(self.up, "switch", "-c", "release")
        u.git(self.up, "commit", "--allow-empty", "-m", "Release 0.180.0-alpha.10")
        u.git(self.up, "tag", "-a", "rust-v0.180.0-alpha.10", "-m", "release")
        self.commit("unmerged")
        u.git(self.up, "tag", "rust-v0.190.0")
        u.git(self.up, "switch", "main")
        u.git(self.up, "tag", "rust-v0.180.0-alpha.9")
        self.run_update()
        version = "0.180.0-alpha.10.fork.1"
        for name in ("Cargo.toml", "Cargo.lock"):
            self.assertIn(version, (self.repo / "codex-rs" / name).read_text())
        self.assertFalse((self.repo / "unmerged").exists())
        self.commit("post-alpha")
        self.run_update()
        self.assertTrue((self.repo / "post-alpha").exists())
        self.assertIn(version, (self.repo / "codex-rs/Cargo.toml").read_text())
        self.run_update(lambda *args: self.fail("unchanged release rebuilt"))
        u.git(self.up, "tag", "rust-v0.180.0")
        self.run_update()
        self.assertIn("0.180.0+fork.1", (self.repo / "codex-rs/Cargo.toml").read_text())

    def test_tag_lookup_failure_does_not_block_main(self):
        with mock.patch.object(u, "git", side_effect=OSError("offline")):
            self.assertEqual(
                u.next_version(self.repo, "remote", "HEAD", "0.180.0-alpha.1.fork.1"),
                "0.180.0-alpha.1.fork.1",
            )

    def test_offline_launch_defers_without_a_failed_build_notice(self):
        error = subprocess.CalledProcessError(128, ["git", "fetch"])
        with mock.patch.object(u, "prepare", side_effect=error):
            u.update(self.root, background=True)
            self.assertEqual(
                (self.root / "update-state").read_text().strip(), "ready old"
            )
            with self.assertRaises(subprocess.CalledProcessError):
                u.update(self.root)
        self.unchanged()

    def test_failed_check(self):
        with self.assertRaisesRegex(RuntimeError, "failed test"):
            self.run_update(mock.Mock(side_effect=RuntimeError("failed test")))
        self.unchanged()

    def test_parallel_launch(self):
        with (self.root / "update.lock").open("a") as lock:
            u.fcntl.flock(lock, u.fcntl.LOCK_EX)
            self.run_update()
        self.unchanged()

    def test_fork_moves(self):
        def move(*args):
            u.git(self.up, "push", self.fork, "HEAD:main")
            return self.build(*args)

        with self.assertRaisesRegex(RuntimeError, "Fork moved"):
            self.run_update(move)
        self.assertEqual((self.root / "current").resolve(), self.old)
        self.assertEqual(
            u.git(self.fork, "rev-parse", "main"), u.git(self.up, "rev-parse", "HEAD")
        )

    def test_conflict(self):
        u.git(self.up, "switch", "-c", "other", self.base)
        (self.up / "upstream").write_text("different")
        u.git(self.up, "add", "upstream")
        u.git(self.up, "commit", "-m", "fork")
        u.git(self.up, "push", self.fork, "HEAD:main")
        self.base = u.git(self.up, "rev-parse", "HEAD")
        with self.assertRaises(subprocess.CalledProcessError):
            self.run_update()
        self.unchanged()
        self.assertFalse(u.git(self.repo, "status", "--porcelain"))

    def test_dirty_checkout(self):
        (self.repo / "untracked").touch()
        with self.assertRaisesRegex(RuntimeError, "has edits"):
            self.run_update()
        self.unchanged()
        self.assertTrue((self.repo / "untracked").exists())

    def test_launch_resolves_working_build_before_detaching(self):
        with (
            mock.patch.object(u, "ROOT", self.root),
            mock.patch.object(u.sys.stdin, "isatty", return_value=True),
            mock.patch.object(u.subprocess, "Popen") as start,
            mock.patch.object(u.os, "execv") as execute,
        ):
            u.launch(["resume", "--last"])
            self.assertTrue(start.call_args.kwargs["start_new_session"])
            self.assertEqual(start.call_args.args[0][-1], "auto")
            binary = self.old / "bin/codex"
            execute.assert_called_once_with(binary, [str(binary), "resume", "--last"])
            start.reset_mock()
            u.launch(["queue"])
            start.assert_not_called()

    def test_placeholder_version_prevents_activation_and_push(self):
        def candidate(repo, root, sha):
            package = self.build(repo, root, sha)
            (package / "bin/codex").write_text("#!/bin/sh\necho codex-cli 0.0.0\n")
            u.verify(repo, package)
            return package

        with self.assertRaisesRegex(RuntimeError, "Invalid Codex client version"):
            self.run_update(candidate)
        self.assertEqual((self.root / "update-state").read_text().strip(), "failed")
        self.unchanged()

    def test_runtime_turn_failure_prevents_activation_and_push(self):
        def fake_run(*args, **kwargs):
            if "--version" in args:
                return "codex-cli 0.179.0-alpha.3.fork.1"
            if "fork/turn_smoke.py" in args:
                raise RuntimeError("incorrect response")

        def candidate(repo, root, sha):
            package = self.build(repo, root, sha)
            with mock.patch.object(u, "run", side_effect=fake_run):
                u.verify(repo, package)
            return package

        with self.assertRaisesRegex(RuntimeError, "incorrect response"):
            self.run_update(candidate)
        self.unchanged()

    def test_fast_promotion_does_not_change_already_selected_binary(self):
        candidate = self.build(None, self.root, "passing")

        def promote(*args, **kwargs):
            self.assertTrue(kwargs["start_new_session"])
            link = self.root / "current.next"
            link.symlink_to(candidate)
            link.replace(self.root / "current")

        with (
            mock.patch.object(u, "ROOT", self.root),
            mock.patch.object(u.sys.stdin, "isatty", return_value=True),
            mock.patch.object(u.subprocess, "Popen", side_effect=promote),
            mock.patch.object(u.os, "execv") as execute,
        ):
            u.launch(["resume"])
            u.launch(["resume"])
            self.assertEqual(
                [call.args[0] for call in execute.call_args_list],
                [self.old / "bin/codex", candidate / "bin/codex"],
            )
