# SPDX-License-Identifier: GPL-3.0-or-later
"""Exercise the production launcher and per-profile preparation through run-mlbb.sh."""
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class PrivateStateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        subprocess.run(["cargo", "build", "--manifest-path", str(ROOT/"launcher/Cargo.toml"),
                        "--offline", "--locked"], cwd=ROOT, check=True, capture_output=True)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name)
        self.runtime = base/"runtime"
        self.state = base/"profile"
        for name in ("bin", "prefix/bin", "prefix/share/libnb-qemu-guest", "distribution"):
            (self.runtime/name).mkdir(parents=True, exist_ok=True)
        for name in ("run-mlbb.sh", "env.sh"):
            shutil.copyfile(ROOT/name, self.runtime/name)
        shutil.copyfile(ROOT/"distribution/native_libs.py", self.runtime/"distribution/native_libs.py")
        (self.runtime/"bin/clbb-launcher").symlink_to(ROOT/"launcher/target/debug/clbb-launcher")
        (self.runtime/"prefix/share/libnb-qemu-guest/libc.so").touch()
        probe = self.runtime/"prefix/bin/android-translation-layer"
        probe.write_text('#!/bin/sh\nprintf %s "$CLBB_ANDROID_ID" > "$CLBB_STATE_ROOT/seen"\n')
        probe.chmod(0o755)
        fonts = base/"fonts"
        fonts.mkdir()
        rows = []
        for name in ("DejaVuSans.ttf", "DejaVuSerif.ttf", "DejaVuSansMono.ttf", "NotoA&B.ttf"):
            path = fonts/name
            path.touch()
            rows.append(f"{path}\tFixture\tRegular\t0\n")
        listing = base/"listing"
        listing.write_text("".join(rows))
        (base/"fc-list").write_text('#!/bin/sh\ncat "$CLBB_TEST_FONT_LIST"\n')
        (base/"fc-list").chmod(0o755)
        self.env = dict(os.environ, PATH=str(base)+":"+os.environ["PATH"], CLBB_TEST_FONT_LIST=str(listing),
                        CLBB_ROOT=str(self.runtime), CLBB_STATE_ROOT=str(self.state), CLBB_ANDROID_ID="inherited")

    def launch(self, state=None):
        env = dict(self.env, CLBB_STATE_ROOT=str(state or self.state))
        return subprocess.run(["bash", self.runtime/"run-mlbb.sh"], env=env, capture_output=True, timeout=10)

    def test_namespace_configuration_and_private_identity(self):
        ids = []
        for state in (self.state, self.state.with_name("secondary")):
            result = self.launch(state)
            self.assertEqual(result.returncode, 0, result.stderr)
            key = state/"device/android-id"
            value = key.read_text().strip()
            self.assertRegex(value, r"^[0-9a-f]{16}$")
            self.assertEqual(stat.S_IMODE(key.stat().st_mode), 0o600)
            self.assertEqual((state/"seen").read_text(), value)
            self.assertNotIn(value.encode(), result.stdout + result.stderr)
            ids.append(value)
            self.assertEqual((state/"guest-root/libc.so").resolve(), self.runtime/"prefix/share/libnb-qemu-guest/libc.so")
            font = state/"guest-root/system/etc/fonts.xml"
            self.assertEqual(font.resolve(), state/"system/etc/fonts.xml")
            self.assertIn("NotoA&amp;B.ttf", font.read_text())
            mtime = font.stat().st_mtime_ns
            self.assertEqual(self.launch(state).returncode, 0)
            self.assertEqual(font.stat().st_mtime_ns, mtime)
            self.assertEqual(key.read_text().strip(), value)
        self.assertNotEqual(*ids)
        self.assertFalse(any(self.runtime.rglob("*.pyc")))

    def test_invalid_identity_stops_before_game_launch(self):
        directory = self.state/"device"
        directory.mkdir(parents=True)
        (directory/"android-id").write_text("invalid")
        result = self.launch()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"Invalid local Android identity", result.stderr)
        self.assertFalse((self.state/"seen").exists())
