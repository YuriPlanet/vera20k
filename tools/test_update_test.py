"""tools/update_test.py's run, with stand-ins for publishing, serving and installing."""
import contextlib
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

from tools import update_test


def publish(work, key, version, release):
    objects = work / "publish/objects"
    objects.mkdir(parents=True)
    (objects / "latest.json").write_text("{}\n")
    return objects


def install(work, release, program, game_folder, quarantine):
    # The Mac copy is made in the run's folder before it is signed.
    (work / "VERA20K.app").mkdir()
    raise subprocess.CalledProcessError(1, ["codesign"])


class UpdateTestRunTests(unittest.TestCase):
    def test_linux_stop_waits_for_the_replacement_and_ignores_zombies(self):
        game = update_test.Game(Path("AppRun"), Path("."), ["AppRun"], None)
        process = mock.Mock(pid=9876)
        with (mock.patch.object(subprocess, "Popen", return_value=process) as launch,
              mock.patch.object(subprocess, "run", side_effect=[
                  subprocess.CompletedProcess([], 0),
                  subprocess.CompletedProcess([], 0, "Ss\nZ\n"),
                  subprocess.CompletedProcess([], 0, "Z\n"),
              ]) as run, mock.patch.object(time, "sleep") as sleep):
            game.launch()
            self.assertTrue(launch.call_args.kwargs["start_new_session"])
            game.stop_copy()
            game.stop_copy()  # The run's final cleanup is safe after a successful scenario.
        self.assertEqual([c.args[0] for c in run.call_args_list], [
            ["pkill", "-s", "9876"],
            ["ps", "--sid", "9876", "-o", "stat="],
            ["ps", "--sid", "9876", "-o", "stat="],
        ])
        process.wait.assert_called_once()
        sleep.assert_called_once()

    @unittest.skipUnless(sys.platform == "linux", "the Linux AppImage uses procps session selection")
    def test_linux_apprun_and_its_restarted_group_release_the_lock_without_stopping_a_sibling(self):
        import fcntl

        # The AppImage entry is a symlink. The updater's helper changes
        # process group before the old game exits and a replacement starts.
        script = """
import fcntl, os, sys, time
from pathlib import Path
if sys.argv[1] == "restart":
    if os.fork():
        os._exit(0)
    os.setpgrp()
with open("ra2.lock", "w") as lock:
    fcntl.flock(lock, fcntl.LOCK_EX)
    Path("ready.tmp").write_text(str(os.getpgrp()))
    Path("ready.tmp").rename("ready")
    time.sleep(30)
"""
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            other = base / "vera20k"
            other.symlink_to(sys.executable)
            entry = base / "AppRun"
            entry.symlink_to(other)
            sibling = subprocess.Popen([str(other), "-c", "import time; time.sleep(30)"])
            try:
                for mode in ("launch", "restart"):
                    with self.subTest(mode=mode):
                        work = base / mode
                        work.mkdir()
                        game = update_test.Game(entry, work, [str(entry), "-c", script, mode], None, cwd=work)
                        game.launch()
                        try:
                            deadline = time.monotonic() + 10
                            while not (work / "ready").exists() and time.monotonic() < deadline:
                                time.sleep(0.02)
                            group = int((work / "ready").read_text())
                            self.assertEqual(group == game.session.pid, mode == "launch")
                            if mode == "restart":
                                game.session.wait(timeout=5)
                            with (work / "ra2.lock").open() as lock:
                                with self.assertRaises(BlockingIOError):
                                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                                game.stop_copy()
                                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                            self.assertIsNone(sibling.poll())
                        finally:
                            game.stop_copy()
            finally:
                sibling.terminate()
                sibling.wait(timeout=5)

    def test_require_menu_waits_for_the_updated_versions_menu_after_log_rotation(self):
        with tempfile.TemporaryDirectory() as base:
            base = Path(base)
            game = update_test.Game(base / "program", base, ["start"], ["stop"])
            game.program.write_bytes(b"old")
            game.log.parent.mkdir()
            game.log.write_text("previous run\nVERA20k 0.5.2 main menu ready\n")

            def start(*args, **kwargs):
                game.program.write_bytes(b"new")
                game.log.write_text("VERA20k 0.5.1 main menu ready\nVERA20k 0.5.2 starting\n"
                                    "Updater: no newer release\n")

            def show_menu(seconds):
                if seconds == 0.5:
                    game.log.write_text("VERA20k 0.5.2 main menu ready\n")

            with (mock.patch.object(game, "files", return_value={}),
                  mock.patch.object(subprocess, "Popen", side_effect=start),
                  mock.patch.object(subprocess, "run"),
                  mock.patch.object(update_test.time, "monotonic", side_effect=range(400)),
                  mock.patch.object(update_test.time, "sleep", side_effect=show_menu) as sleep,
                  contextlib.redirect_stdout(io.StringIO()) as output):
                update_test.play(game, "update", "0.5.2", attended=False, require_menu=True)
            sleep.assert_any_call(0.5)
            self.assertIn("VERA20k 0.5.2 main menu ready", output.getvalue())

    def test_timeout_identifies_a_started_game_that_never_reached_the_menu(self):
        with tempfile.TemporaryDirectory() as base:
            game = update_test.Game(Path(base) / "program", Path(base), [], [])
            game.log.parent.mkdir()
            game.log.write_text("VERA20k 0.5.2 starting\nWindow deactivated\n" + "x" * 4500)
            with (mock.patch.object(update_test.time, "monotonic", side_effect=[0, 0, 2]),
                  mock.patch.object(update_test.time, "sleep"),
                  self.assertRaises(SystemExit) as error):
                update_test.wait_for(game, (b"", 0), {"updated": "VERA20k 0.5.2 main menu ready"}, 1)
            self.assertIn("VERA20k 0.5.2 starting", str(error.exception))
            self.assertIn("Window deactivated", str(error.exception))

    def test_require_menu_rejects_the_stand_in_before_installing(self):
        with contextlib.redirect_stderr(io.StringIO()) as errors, self.assertRaises(SystemExit):
            update_test.main(["run", "--key", "key", "--release", "new", "--version", "0.5.2",
                              "--program", "old", "--require-menu"])
        self.assertIn("--require-menu needs --game", errors.getvalue())

    def test_mac_reopen_failure_is_visible_without_raw_system_log_messages(self):
        lines = """2026-12-20 12:00:00.011 Df open[123:abc] private path
2026-12-20 12:00:00.012 Df open[123:abc] unrelated
2026-12-20 12:00:00.013 E  CoreServicesUIAgent[45:def] NSOSStatusErrorDomain Code=-1 other app
2026-12-20 12:00:00.048 E  CoreServicesUIAgent[45:def] NSOSStatusErrorDomain Code=-600 'aevt'/'rapp' VERA20K path"""
        self.assertEqual(update_test.mac_launch_events(lines), [
            "2026-12-20 12:00:00.011 open pid=123",
            "2026-12-20 12:00:00.048 VERA20K reopen NSOSStatusErrorDomain Code=-600",
        ])

    def test_mac_handoff_reports_replacement_and_only_this_runs_restart_stages(self):
        with tempfile.TemporaryDirectory() as base:
            base = Path(base)
            game = update_test.Game(base / "program", base, [], [], staging=base)
            game.program.write_bytes(b"old")
            game.original_hash = update_test.sha256(game.program)
            game.program.write_bytes(b"new")
            game.log.parent.mkdir()
            trace = game.log.with_name("update-restart.log")
            trace.write_text("restart: parent pipe closed\nprivate path\nrestart: open status=1\n")
            game.started_ns = trace.stat().st_mtime_ns
            with (mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "")),
                  contextlib.redirect_stdout(io.StringIO()) as output):
                update_test.mac_handoff(game)
                text = output.getvalue()
                self.assertIn("program replaced, staging present=True", text)
                self.assertIn("restart: parent pipe closed\nrestart: open status=1", text)
                self.assertNotIn("private path", text)
                game.started_ns += 1
                update_test.mac_handoff(game)
                self.assertIn("No restart trace", output.getvalue()[len(text):])
                self.assertNotIn("open status", output.getvalue()[len(text):])

    def test_mac_report_samples_live_process_before_system_log_and_survives_sample_timeout(self):
        with tempfile.TemporaryDirectory() as base:
            work = Path(base)
            game = update_test.Game(update_test.MAC_APP / "Contents/MacOS/VERA20K", work, [], [])
            game.started_ns = 1
            listing = f"PID PPID PGID STAT ELAPSED COMMAND\n12 1 12 S 00:05 {game.program}\n"
            for timeout in ("sample", "/usr/bin/log"):
                def run(command, **kwargs):
                    if command[0] == timeout:
                        raise subprocess.TimeoutExpired(command[0], 120)
                    return subprocess.CompletedProcess(command, 0, listing if command[0] == "ps" else "", "")

                with (self.subTest(timeout=timeout), mock.patch.object(update_test, "platform", return_value="macos"),
                      mock.patch.object(subprocess, "run", side_effect=run) as calls,
                      contextlib.redirect_stdout(io.StringIO())):
                    update_test.report(work, game)
                    self.assertEqual([call.args[0][0] for call in calls.call_args_list],
                                     ["ps", "sample", "/usr/bin/log"])

    def test_a_failed_run_removes_its_folder_but_not_the_game_folder(self):
        with tempfile.TemporaryDirectory() as base:
            base = Path(base)
            temp, game = base / "temp", base / "game"
            temp.mkdir()
            game.mkdir()
            (game / "ra2.mix").write_bytes(b"")
            argv = ["run", "--key", str(base / "signing-key.pem"), "--release", str(base / "release.dmg"),
                    "--version", "0.2.4", "--program", str(base / "vera20k"), "--game", str(game),
                    "--scenario", "update"]
            with (mock.patch.object(tempfile, "tempdir", str(temp)),
                  mock.patch.multiple(update_test, publish=publish, install=install, serve=mock.DEFAULT,
                                      remove_installed=mock.DEFAULT),
                  contextlib.redirect_stdout(io.StringIO()),
                  self.assertRaises(subprocess.CalledProcessError)):
                update_test.main(argv)
            self.assertEqual(list(temp.iterdir()), [])
            self.assertTrue((game / "ra2.mix").exists())

    def test_the_older_build_is_installed_from_its_own_release_and_updated_to_the_new(self):
        used = {}

        def publish_new(work, key, version, release):
            used["published"] = release
            return publish(work, key, version, release)

        def install_old(work, release, program, game_folder, quarantine):
            used["installed"] = release
            raise subprocess.CalledProcessError(1, ["setup"])

        with tempfile.TemporaryDirectory() as base:
            base = Path(base).resolve()
            new, old = base / "vera20k-0.2.5-macos-arm64.dmg", base / "vera20k-0.2.4-macos-arm64.dmg"
            argv = ["run", "--key", str(base / "signing-key.pem"), "--release", str(new), "--installed", str(old),
                    "--version", "0.2.5", "--program", str(base / "vera20k"), "--game", str(base),
                    "--scenario", "update"]
            with (mock.patch.multiple(update_test, publish=publish_new, install=install_old, serve=mock.DEFAULT,
                                      remove_installed=mock.DEFAULT),
                  contextlib.redirect_stdout(io.StringIO()),
                  self.assertRaises(subprocess.CalledProcessError)):
                update_test.main(argv)
        self.assertEqual(used, {"published": new, "installed": old})

    @unittest.skipUnless(sys.platform == "darwin", "only a macOS run lists the processes naming the app")
    def test_a_failed_run_lists_the_restart_helper_still_waiting_for_the_game(self):
        # Like the helper an update starts, it waits for the end of its
        # standard input before it would open the app.
        helper = subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.read()", "vera20k-restart",
                                   "", "/usr/bin/open", str(update_test.MAC_APP)], stdin=subprocess.PIPE)
        try:
            with tempfile.TemporaryDirectory() as work, contextlib.redirect_stdout(io.StringIO()) as output:
                update_test.report(Path(work), None)
        finally:
            helper.stdin.close()
            helper.wait(timeout=30)
        listing = output.getvalue().split("--- processes naming the app:\n", 1)[1].split("\n---")[0]
        self.assertIn(str(helper.pid), [row.split()[0] for row in listing.splitlines()[1:] if row])


class InstallerTests(unittest.TestCase):
    def test_linux_repack_keeps_resources_but_skips_old_bundled_mods(self):
        for bundled in (False, True):
            with self.subTest(bundled=bundled), tempfile.TemporaryDirectory() as base:
                work = Path(base)
                release = work / "game.AppImage"
                release.touch()
                program = work / "older"
                program.write_bytes(b"test program")
                image = work / "Applications/Test.AppImage"
                archive = Path("BundledMods/VERA20kExtended.zip")

                def run(*command, **options):
                    if command == (release, "--appimage-extract"):
                        share = options["cwd"] / "squashfs-root/usr/share"
                        docs = share / "doc/vera20k"
                        docs.mkdir(parents=True)
                        for name in ("README.txt", "LICENSE-GPL", "THIRD_PARTY_LICENSES.html"):
                            (docs / name).touch()
                        maps = share / "vera20k/Maps"
                        maps.mkdir(parents=True)
                        (maps / "Example.map").write_bytes(b"map")
                        if bundled:
                            mod = share / "vera20k" / archive
                            mod.parent.mkdir(parents=True)
                            mod.write_bytes(b"bundled mod")

                with (mock.patch.object(update_test, "platform", return_value="linux"),
                      mock.patch.object(update_test, "LINUX_IMAGE", image),
                      mock.patch.object(update_test, "run", side_effect=run) as commands):
                    installed = update_test.install(work, release, program, work / "game", quarantine=False)
                    self.assertIsNone(installed.stop)

                package = work / "old-package"
                commands.assert_called_with("bash", update_test.ROOT / ".github/release/linux/appimage.sh",
                                            package, image)
                self.assertEqual((package / "vera20k").read_bytes(), b"test program")
                for name in ("Maps", "Terrain", "languages"):
                    self.assertTrue((package / name).is_dir(), name)
                self.assertEqual((package / "Maps/Example.map").read_bytes(), b"map")
                self.assertFalse((package / "BundledMods").exists())

    def test_each_machine_takes_its_own_installer_from_the_manifest(self):
        cases = [("win32", None, "windows"), ("darwin", "arm64", "macos"), ("darwin", "x86_64", "macos-x64"),
                 ("linux", "x86_64", "linux"), ("linux", "aarch64", "linux-arm64")]
        for system, machine, expected in cases:
            # Windows has no os.uname, so it must not be asked there.
            uname = (mock.Mock(side_effect=AssertionError("os.uname on Windows")) if machine is None
                     else mock.Mock(return_value=mock.Mock(machine=machine)))
            with self.subTest(system=system, machine=machine), mock.patch.object(sys, "platform", system), \
                    mock.patch.object(update_test.os, "uname", uname, create=True):
                self.assertEqual(update_test.installer(), expected)
            self.assertIn(expected, update_test.SUFFIXES)


if __name__ == "__main__":
    unittest.main()
