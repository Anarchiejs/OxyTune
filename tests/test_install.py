"""Tests for the Soloist renewal in install.py. They use fake programs and no network."""

import json
import os
import sys
import tarfile
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import install  # noqa: E402

DAY = 24 * 60 * 60
BUILD = 1_700_000_000


def version_line(build: int) -> str:
    return f"soloist 1.2.3.4 build {build} (20231114) (gabc123) (linux/x86_64)"


class SoloistExpiryTests(unittest.TestCase):
    def test_a_build_expires_after_90_days(self):
        self.assertFalse(install.soloist_expired(version_line(BUILD), BUILD + 90 * DAY - 1))
        self.assertTrue(install.soloist_expired(version_line(BUILD), BUILD + 90 * DAY))

    def test_an_unknown_version_format_is_not_rejected(self):
        self.assertFalse(install.soloist_expired("soloist 9.0", BUILD))


@unittest.skipIf(install.IS_WINDOWS, "the fake Soloist is a shell script")
class RenewSoloistTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.config = self.root / "config"
        self.config.mkdir()
        self.installed = self.root / "custom" / "soloist"
        self.installed.parent.mkdir()
        self.installed.write_text("old build")
        environment = {
            "OXYTUNE_CONFIG_DIR": str(self.config),
            "XDG_DATA_HOME": str(self.root / "data"),
            "HOME": str(self.root),
        }
        for patch in (
            mock.patch.dict(os.environ, environment),
            mock.patch.object(install, "soloist_asset", return_value="soloist.tar.gz"),
            mock.patch("builtins.print"),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def use_settings(self, soloist: Path) -> None:
        settings = {"clientId": "client", "soloistBin": str(soloist)}
        (self.config / "settings.json").write_text(json.dumps(settings))

    def renew(self, script: str) -> None:
        def fake_download(url, destination, same_origin=False):
            self.assertTrue(url.startswith("https://soloist-builds.spotifycdn.com/"))
            self.assertTrue(same_origin)
            program = self.root / "downloaded"
            program.write_text(f"#!/bin/sh\n{script}\n")
            with tarfile.open(destination, "w:gz") as bundle:
                bundle.add(program, "soloist")

        with mock.patch.object(install, "download_file", fake_download):
            install.renew_soloist()

    def assert_old_build_kept(self) -> None:
        self.assertEqual(self.installed.read_text(), "old build")
        self.assertEqual(list(self.installed.parent.iterdir()), [self.installed])

    def test_renewal_replaces_the_configured_soloist_and_keeps_settings(self):
        self.use_settings(self.installed)
        settings = (self.config / "settings.json").read_bytes()
        self.renew(f"echo '{version_line(int(time.time()))}'")
        self.assertIn("soloist 1.2.3.4", self.installed.read_text())
        self.assertTrue(os.access(self.installed, os.X_OK))
        self.assertEqual((self.config / "settings.json").read_bytes(), settings)

    def test_renewal_without_settings_uses_the_default_location(self):
        self.renew(f"echo '{version_line(int(time.time()))}'")
        self.assertTrue(install.soloist_install_dir().joinpath("soloist").is_file())
        self.assert_old_build_kept()

    def test_a_build_that_does_not_start_never_replaces_the_old_one(self):
        self.use_settings(self.installed)
        with self.assertRaisesRegex(install.InstallerError, "could not be started: broken"):
            self.renew("echo broken >&2; exit 1")
        self.assert_old_build_kept()

    def test_an_expired_download_never_replaces_the_old_one(self):
        self.use_settings(self.installed)
        with self.assertRaisesRegex(install.InstallerError, "already expired"):
            self.renew(f"echo '{version_line(BUILD)}'")
        self.assert_old_build_kept()

    def test_a_file_that_cannot_be_replaced_is_reported(self):
        self.use_settings(self.installed)
        with mock.patch.object(install.os, "replace", side_effect=PermissionError("in use")):
            with self.assertRaisesRegex(install.InstallerError, "Quit OxyTune"):
                self.renew(f"echo '{version_line(int(time.time()))}'")
        self.assert_old_build_kept()


if __name__ == "__main__":
    unittest.main()
