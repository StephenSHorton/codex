"""A disposable package tree, with real NTFS launcher replacement and locking."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import update_windows as u


@unittest.skipUnless(sys.platform == "win32", "Windows file sharing and locking")
class WindowsUpdateTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        (self.root / "bin").mkdir()
        self.old = self.package("a" * 40)
        (self.root / u.LINK).symlink_to(self.old / u.LINK)
        self.sha = "b" * 40
        for name in ["latest", "checkout", "compile_fork", "run", "package_build"]:
            patch = mock.patch.object(u, name)
            setattr(self, name, patch.start())
            self.addCleanup(patch.stop)
        self.latest.return_value = self.sha
        self.run.side_effect = [self.sha, ""]
        self.package_build.side_effect = lambda root, repo, sha: self.package(sha)

    def package(self, sha):
        folder = self.root / sha
        (folder / "bin").mkdir(parents=True)
        (folder / u.LINK).write_bytes(b"test")
        (folder / ".fork-managed").touch()
        return folder

    def test_offline_launch_is_quiet_manual_check_reports_error(self):
        self.latest.side_effect = subprocess.TimeoutExpired("git", 45)
        self.assertFalse(u.update(self.root, background=True))
        self.assertEqual(
            (self.root / "update-state").read_text().strip(), "ready " + self.old.name
        )
        with self.assertRaises(subprocess.TimeoutExpired):
            u.update(self.root)
        self.compile_fork.assert_not_called()
        self.assertEqual(u.active(self.root), self.old)

    def test_transient_lock_retries_without_replacing_an_existing_package(self):
        stage = mock.Mock()
        stage.rename.side_effect = [PermissionError(), None]
        with mock.patch.object(u.time, "sleep"):
            u.promote(stage, self.root / self.sha)
        self.assertEqual(stage.rename.call_count, 2)
        stage.rename.side_effect = PermissionError()
        with self.assertRaises(PermissionError):
            u.promote(stage, self.old)
        self.assertEqual(stage.rename.call_count, 3)

    def test_success_no_history_or_second_build(self):
        other = self.package("c" * 40)
        (other / ".fork-managed").unlink()
        u.update(self.root)
        self.assertEqual(u.active(self.root).name, self.sha)
        self.assertFalse(self.old.exists())
        self.assertTrue(other.exists())
        self.assertFalse((self.root / "previous").exists())
        u.update(self.root)
        self.compile_fork.assert_called_once()

    def test_failed_verification_and_parallel_launch(self):
        def failure(*args):
            u.update(self.root)
            self.assertEqual(
                (self.root / "update-state").read_text().strip(), "building " + self.sha
            )
            raise RuntimeError("verification")

        self.package_build.side_effect = failure
        with self.assertRaisesRegex(RuntimeError, "verification"):
            u.update(self.root)
        self.compile_fork.assert_called_once()
        self.assertEqual(u.active(self.root), self.old)
        self.assertEqual((self.root / "update-state").read_text().strip(), "failed")

    def test_running_executable_survives_switch(self):
        shutil.copyfile(
            Path(os.environ["SystemRoot"]) / "System32/cmd.exe", self.old / u.LINK
        )
        with subprocess.Popen(
            [self.root / u.LINK, "/d", "/q"],
            stdin=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            creationflags=subprocess.CREATE_NO_WINDOW,
        ) as proc:
            try:
                u.update(self.root)
                self.assertIsNone(proc.poll())
                self.assertTrue((self.old / u.LINK).is_file())
                self.assertEqual(u.active(self.root).name, self.sha)
            finally:
                proc.communicate(b"exit\r\n", timeout=10)
        u.update(self.root)
        self.assertFalse(self.old.exists())
