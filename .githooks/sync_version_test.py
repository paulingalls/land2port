"""Exercise version synchronization through real commits in offline repositories."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SOURCE = Path(__file__).resolve().parent
MANIFEST = b"""[package]
name = "land2port"
version = "0.1.0"
edition = "2024"

[dependencies.fixture]
version = "1.0.0"
path = "fixture"
"""
CHANGELOG = b"# Changelog\n\n## 0.1.0\n"
STAMP = b"# Changelog\n\n## 0.2.0\n\n## 0.1.0\n"


class SyncVersionTest(unittest.TestCase):
    def run_command(self, *args, succeeds=True):
        result = subprocess.run(
            args, cwd=self.repo, env=self.env, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, timeout=15,
        )
        self.assertEqual(result.returncode == 0, succeeds, (args, result.stdout.decode()))
        return result.stdout

    def baseline(self, manifest=MANIFEST):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        self.env = {key: value for key, value in os.environ.items()
                    if not key.startswith(("GIT_", "LEFTHOOK"))}
        self.env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                        CARGO_NET_OFFLINE="true")
        if shutil.which("cargo", path=self.env.get("PATH")) is None:
            self.env["PATH"] = subprocess.check_output(
                ["sh", "-c", '. ./hook-lib.sh; printf "%s" "$PATH"'],
                cwd=SOURCE, env=self.env, text=True,
            )

        self.run_command("git", "init", "--quiet", "--template=")
        self.run_command("git", "config", "user.name", "Fixture")
        self.run_command("git", "config", "user.email", "fixture@example.invalid")
        shutil.copyfile(SOURCE.parent / "lefthook.yml", self.repo / "lefthook.yml")
        shutil.copytree(SOURCE, self.repo / ".githooks")
        (self.repo / ".githooks/check.sh").write_text(
            '#!/bin/sh\nset -eu\ngit show :Cargo.toml > ".git/seen-$1"\n',
        )
        (self.repo / "Cargo.toml").write_bytes(MANIFEST)
        (self.repo / "CHANGELOG.md").write_bytes(CHANGELOG)
        (self.repo / "src").mkdir()
        (self.repo / "src/main.rs").write_text("fn main() {}\n")
        (self.repo / "fixture/src").mkdir(parents=True)
        (self.repo / "fixture/Cargo.toml").write_text(
            '[package]\nname = "fixture"\nversion = "1.0.0"\nedition = "2024"\n',
        )
        (self.repo / "fixture/src/lib.rs").touch()
        self.run_command("cargo", "generate-lockfile", "--offline")
        (self.repo / "Cargo.toml").write_bytes(manifest)
        self.run_command("git", "add", ".")
        self.run_command("git", "commit", "-qm", "Baseline")
        self.run_command("lefthook", "install")

    def stage_changelog(self, content):
        (self.repo / "CHANGELOG.md").write_bytes(content)
        self.run_command("git", "add", "CHANGELOG.md")

    def test_stamp_commit_contains_matching_cargo_versions(self):
        self.baseline()
        old_lock = (self.repo / "Cargo.lock").read_bytes()
        self.stage_changelog(STAMP)
        self.run_command("git", "commit", "-m", "Stamp")
        expected_manifest = MANIFEST.replace(b'0.1.0', b'0.2.0')
        expected_lock = old_lock.replace(
            b'name = "land2port"\nversion = "0.1.0"',
            b'name = "land2port"\nversion = "0.2.0"',
        )
        self.assertEqual(self.run_command("git", "show", "HEAD:CHANGELOG.md"), STAMP)
        self.assertEqual(self.run_command("git", "show", "HEAD:Cargo.toml"), expected_manifest)
        self.assertEqual(self.run_command("git", "show", "HEAD:Cargo.lock"), expected_lock)
        for tier in ("lint", "test"):
            self.assertEqual((self.repo / f".git/seen-{tier}").read_bytes(), expected_manifest)
        self.run_command("cargo", "metadata", "--locked", "--offline", "--format-version", "1")
        self.assertEqual(self.run_command("git", "status", "--porcelain"), b"")

        self.stage_changelog(STAMP + b"Release details.\n")
        tree = self.run_command("git", "write-tree")
        self.run_command("sh", ".githooks/sync-version.sh")
        self.assertEqual(self.run_command("git", "write-tree"), tree)
        self.assertEqual((self.repo / "Cargo.toml").read_bytes(), expected_manifest)
        self.assertEqual((self.repo / "Cargo.lock").read_bytes(), expected_lock)

    def test_commit_uses_staged_changelog(self):
        self.baseline()
        self.stage_changelog(STAMP)
        unstaged = STAMP.replace(b"0.2.0", b"0.3.0")
        (self.repo / "CHANGELOG.md").write_bytes(unstaged)
        self.run_command("git", "commit", "-m", "Stamp")
        self.assertEqual(self.run_command("git", "show", "HEAD:CHANGELOG.md"), STAMP)
        self.assertEqual(
            self.run_command("git", "show", "HEAD:Cargo.toml"),
            MANIFEST.replace(b"0.1.0", b"0.2.0"),
        )
        self.assertEqual((self.repo / "CHANGELOG.md").read_bytes(), unstaged)

    def cargo_state(self):
        paths = ("Cargo.toml", "Cargo.lock")
        return (
            self.run_command("git", "ls-files", "--stage", "--", *paths),
            [(self.repo / path).read_bytes() for path in paths],
        )

    def test_ordinary_commit_preserves_unstaged_manifest(self):
        self.baseline()
        (self.repo / "Cargo.toml").write_bytes(MANIFEST + b"\n# Unstaged\n")
        before = self.cargo_state()
        (self.repo / "src/main.rs").write_text("fn main() { println!(\"fixture\"); }\n")
        self.run_command("git", "add", "src/main.rs")
        self.run_command("git", "commit", "-m", "Edit source")
        self.assertEqual(self.run_command("git", "diff-tree", "--no-commit-id", "--name-only",
                                          "-r", "HEAD"), b"src/main.rs\n")
        self.assertEqual(self.cargo_state(), before)

    def refused_commit(self):
        head = self.run_command("git", "rev-parse", "HEAD")
        output = self.run_command("git", "commit", "-m", "Stamp", succeeds=False)
        self.assertEqual(self.run_command("git", "rev-parse", "HEAD"), head)
        return output

    def test_invalid_first_heading_blocks_commit(self):
        self.baseline()
        self.stage_changelog(CHANGELOG.replace(b"## 0.1.0", b"## Unreleased\n\n## 0.1.0"))
        before = self.cargo_state()
        self.assertIn(b"'## Unreleased' names no X.Y.Z", self.refused_commit())
        self.assertEqual(self.cargo_state(), before)

    def test_unstaged_cargo_edit_blocks_commit(self):
        for path in ("Cargo.toml", "Cargo.lock"):
            with self.subTest(path=path):
                self.baseline()
                self.stage_changelog(CHANGELOG + b"Release details.\n")
                with (self.repo / path).open("ab") as cargo_file:
                    cargo_file.write(b"\n# Unstaged\n")
                before = self.cargo_state()
                tree = self.run_command("git", "write-tree")
                self.assertIn(f"{path} has unstaged edits".encode(), self.refused_commit())
                self.assertEqual(self.run_command("git", "write-tree"), tree)
                self.assertEqual(self.cargo_state(), before)

    def test_failed_lock_update_blocks_commit(self):
        self.baseline(MANIFEST.replace(b'path = "fixture"', b'path = "missing"'))
        self.stage_changelog(STAMP)
        output = self.refused_commit()
        self.assertIn(b"error:", output)
        self.assertIn(b"`fixture`", output)
        self.assertIn(b"Cargo.lock update failed", output)

    def test_unmatched_package_version_blocks_commit(self):
        self.baseline(MANIFEST.replace(b'version = "0.1.0"', b'version="0.1.0"'))
        self.stage_changelog(STAMP)
        self.assertIn(b"Cargo package version is not 0.2.0", self.refused_commit())


if __name__ == "__main__":
    unittest.main()
