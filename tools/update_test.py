"""Update an installed VERA20k to a newer release through the game's own updater.

The Release workflow's update test runs this on Windows, macOS and Linux
(.github/workflows/release.yml); on a Mac with the game it also runs attended,
where a person answers the game's offer on the main menu. It publishes the
release with the real `.github/release/publish-r2.sh` (tools/release_fixture.py
stands in for GitHub and R2), serves that R2 layout on 127.0.0.1, installs the
release's own package, or with --installed an older release's, with an older
test build of the program in place of its own, and starts it. Each scenario
passes when the game's log shows:

- update: the release starting (or reaching an interactive main menu with
  --require-menu), with game directory, saves and replays unchanged;
- manifest: a latest.json changed after signing refused, the program unchanged;
- installer: an installer changed after signing refused, the program unchanged;
- rekey: the release published after a key change, signed by the new key its
  manifest names, offered as a download from GitHub, the program unchanged.

It installs where players keep the game, under names of its own so a player's
copy is never touched: on Windows in a folder with a space in its path, as
under a user name with one; on macOS in /Applications, whose app bundles macOS
guards (App Management); on Linux in ~/Applications, mounted with FUSE as
players start it. A run removes what it put in those two folders. With
--quarantine, an attended Mac run marks its copy as a browser download that
Finder dragged into place, so macOS asks the person to allow the first start,
as it asks players.

    python -m tools.update_test key DIR
    python -m tools.update_test run --key DIR/signing-key.pem --release INSTALLER \\
        --version X.Y.Z --program OLD_PROGRAM [--installed OLD_INSTALLER] [--game FOLDER [--require-menu]] \\
        [--attended [--quarantine]] [--rate BYTES_PER_SECOND] [--scenario manifest installer rekey update]
    python -m tools.update_test fixture DIR

`key` makes the signing key and prints its public half. The test build of the
program embeds this server and that key, and has a Cargo version below the
release's: the release's own commit built as 0.0.1, or the older release's
from its tag. Without retail game data there is no main menu to ask on, so a
CI build also updates without asking:

    VERA20K_COMMIT=<any> VERA20K_UPDATE_URL=http://127.0.0.1:47311/
    VERA20K_UPDATE_KEY=<public key> [VERA20K_UPDATE_UNATTENDED=1]

`fixture` writes the signed manifest src/app/updater/manifest.rs tests read.
Needs what the publisher needs (tools/release_fixture.py). The macOS and Linux
games keep their files in the player's data folder; a run there uses the one
that exists (or writes a VERA.INI for the run) and changes only what the game does.
"""
from __future__ import annotations

import argparse
import contextlib
from dataclasses import dataclass, field
import functools
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

from tools.release_fixture import Publisher, public_key, signing_key

ROOT = Path(__file__).resolve().parents[1]
PORT = 47311
# Each installer's name in the manifest (src/app/updater/manifest.rs).
SUFFIXES = {"windows": "-windows-x64-setup.exe", "macos": "-macos-arm64.dmg", "macos-x64": "-macos-x64.dmg",
            "linux": "-linux-x64.AppImage", "linux-arm64": "-linux-arm64.AppImage"}
# The installer's stand-in game folder: tiny MIX and CSF files that pass its
# game-data check and hold both master archives the first launch looks for.
TEST_GAME = ROOT / ".github/release/windows/test-game"
# The installed game in the players' folders, beside what an unfinished update
# leaves there (src/app/updater/install.rs).
MAC_APP = Path("/Applications/VERA20K Update Test.app")
LINUX_IMAGE = Path.home() / "Applications/VERA20K Update Test.AppImage"
INSTALLED = {"macos": [MAC_APP, MAC_APP.with_name(".VERA20K-update")],
             "linux": [LINUX_IMAGE, LINUX_IMAGE.with_name(f".{LINUX_IMAGE.name}.update")]}
# The release page, as .github/release/notes.sh writes it: the offer lists its
# changes, more than its list shows at once.
BODY = """### Changes since v0.0.1

- This test release checks that VERA20K updates itself from the downloads site.
- Its offer lists each change from the release page, below the question.
- Long changes wrap onto further rows, indented under their first word.
- **Emphasis** and [links](https://github.com/YuriPlanet/vera20k) lose their `Markdown`.
- The list scrolls with its arrows, its thumb or the mouse wheel.
- Update downloads the release with progress, installs it and restarts VERA20K.

[All changes](https://github.com/YuriPlanet/vera20k)

You need your own copy of Yuri's Revenge.
"""


def platform() -> str:
    return {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")


def installer() -> str:
    """This machine's installer in the manifest: Intel Macs and ARM64 Linux have their own."""
    if platform() == "macos" and os.uname().machine == "x86_64":
        return "macos-x64"
    if platform() == "linux" and os.uname().machine == "aarch64":
        return "linux-arm64"
    return platform()


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as file:
        while chunk := file.read(1 << 20):
            digest.update(chunk)
    return digest.hexdigest()


def run(*command, timeout: float | None = None, **options) -> None:
    try:
        subprocess.run([str(part) for part in command], check=True, timeout=timeout, **options)
    except subprocess.TimeoutExpired:
        raise SystemExit(f"{Path(str(command[0])).name} still running after {timeout:.0f} s")


def publish(work: Path, key: Path, version: str, release: Path | None) -> Path:
    """The R2 layout publish-r2.sh writes for `version`, signed with `key`:
    `release` is this machine's installer, the others are stand-ins."""
    publisher = Publisher(work / "publish", public_key(key))
    assets = []
    for index, (name_platform, suffix) in enumerate(SUFFIXES.items()):
        name = f"vera20k-{version}{suffix}"
        path = publisher.root / "assets" / name
        if release and name_platform == installer():
            shutil.copyfile(release, path)
        else:
            path.write_bytes(f"{name} stand-in\n".encode())
        assets.append({"id": index + 1, "name": name, "size": path.stat().st_size,
                       "digest": "sha256:" + sha256(path), "state": "uploaded"})
    tag = f"v{version}"
    config = {"tag": tag, "commit": "a" * 40,
              "updater_version": (ROOT / ".github/release/updater-version").read_text(),
              "release": {"id": 1, "tag_name": tag, "draft": False, "prerelease": False, "assets": assets,
                          "body": BODY}}
    result = publisher.run(tag, config, key.read_text())
    if result.returncode:
        raise SystemExit(f"publish-r2.sh failed:\n{result.stdout}{result.stderr}")
    return publisher.root / "objects"


class Server(http.server.SimpleHTTPRequestHandler):
    """The R2 layout over HTTP, optionally at `rate` bytes a second so the
    progress box stays up long enough to look at."""
    # Keep-alive, as R2 serves. ureq reuses the check's connection after an
    # HTTP/1.0 reply too, which this server would already have closed.
    protocol_version = "HTTP/1.1"
    rate: float | None = None

    def copyfile(self, source, outputfile):
        while chunk := source.read(64 * 1024):
            outputfile.write(chunk)
            if self.rate:
                time.sleep(len(chunk) / self.rate)

    def log_message(self, format, *args):
        print(f"server: {format % args}", flush=True)


def serve(objects: Path, rate: float | None) -> http.server.ThreadingHTTPServer:
    handler = type("RateServer", (Server,), {"rate": rate})
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), functools.partial(handler, directory=str(objects)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


@dataclass
class Game:
    """An installed game: the file an update replaces, its data folder (with
    VERA.INI and logs/ra2.log) and how to start and stop it."""
    program: Path
    data: Path
    start: list[str]
    stop: list[str] | None
    cwd: Path | None = None
    env: dict[str, str] = field(default_factory=dict)
    # Left behind only while an update is unfinished.
    staging: Path | None = None
    started_ns: int = field(init=False, default=0)
    original_hash: str | None = field(init=False, default=None)
    session: subprocess.Popen | None = field(init=False, default=None)

    def launch(self) -> None:
        # An AppImage can run as AppRun. Its restart helper starts a new
        # process group, but stays in the same session as the test launch.
        env = dict(os.environ, **self.env)
        if self.stop is None:
            self.session = subprocess.Popen(self.start, cwd=self.cwd, env=env, start_new_session=True)
            return
        # A Windows setup and the game it restarts must not inherit the
        # step's output. Otherwise the step can hang past its timeout.
        detached = ({"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
                    if platform() == "windows" else {})
        subprocess.Popen(self.start, cwd=self.cwd, env=env, **detached)

    def stop_copy(self) -> None:
        if self.stop is not None:
            subprocess.run(self.stop, capture_output=True)
            time.sleep(2)
        elif self.session is not None:
            stop_linux_session(self.session)
            self.session = None

    @property
    def log(self) -> Path:
        return self.data / "logs/ra2.log"

    def files(self) -> dict[str, str]:
        """What the player keeps: VERA.INI and their saves and replays."""
        # Normal startup can import hotkeys and update options. The installation
        # path must survive an update even if those other sections change.
        from tools.vera_ini import game_dir, startup_profile
        # The previous public Windows installer may predate the migration.
        source, profile = startup_profile(self.data / "VERA.INI")
        folder = game_dir(profile)
        if not folder:
            raise SystemExit("VERA.INI lost [Paths] GameDir")
        kept = {"GameDir": (source.parent / folder).resolve().as_posix()}
        for folder in ("saves", "replays"):
            for path in sorted((self.data / folder).rglob("*")) if (self.data / folder).is_dir() else ():
                if path.is_file():
                    kept[path.relative_to(self.data).as_posix()] = sha256(path)
        return kept


def stop_linux_session(leader: subprocess.Popen) -> None:
    """Stop just this AppImage and its replacement, including after the original exits."""
    sid = str(leader.pid)
    result = subprocess.run(["pkill", "-s", sid], capture_output=True)
    if result.returncode not in (0, 1):  # No matches if the game already exited.
        result.check_returncode()
    leader.wait(timeout=15)
    # The replacement can still hold logs/ra2.lock. A zombie has no open
    # files and may wait for a different parent to reap it.
    deadline = time.monotonic() + 15
    while True:
        status = subprocess.run(["ps", "--sid", sid, "-o", "stat="], capture_output=True, text=True)
        if status.returncode not in (0, 1):
            status.check_returncode()
        if all(state.startswith("Z") for state in status.stdout.split()):
            return
        if time.monotonic() >= deadline:
            raise SystemExit(f"AppImage test session {sid} still running after shutdown")
        time.sleep(0.1)


def remove_installed() -> None:
    """What a run put in the players' folders."""
    for path in INSTALLED.get(platform(), []):
        try:
            if path.is_dir() and not path.is_symlink():
                shutil.rmtree(path)
            else:
                path.unlink(missing_ok=True)
        except OSError as error:
            print(f"cannot remove {path}: {error}", flush=True)


def data_folder() -> Path:
    """Where the macOS and Linux games keep VERA.INI, logs, saves and replays."""
    return (Path.home() / "Library/Application Support/VERA20k" if platform() == "macos"
            else Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share") / "VERA20k")


@contextlib.contextmanager
def first_launch_config(game_folder: Path, previous_release: bool = False):
    """The VERA.INI the first launch writes once the player names the game
    folder, unless the data folder has one; the Windows installer writes its
    own. A run removes the one it wrote: it names the run's temporary game
    folder, so a later run that found it would start a game that asks for its
    folder (0.2.4 on) instead of updating."""
    config = data_folder() / "VERA.INI"
    if platform() == "windows" or config.exists():
        yield
        return
    config.parent.mkdir(parents=True, exist_ok=True)
    from tools.vera_ini import quote
    text = f'[Paths]\nGameDir={quote(game_folder.as_posix())}\n'
    # A previous published app may only know how to discover a game in
    # its own ra2/ folder. Let that build discover the same test game.
    own = config.parent / "ra2"
    legacy = config.parent / "config.toml"
    link = previous_release and not os.path.lexists(own) and not os.path.lexists(legacy)
    with config.open("x", encoding="utf-8") as file:
        file.write(text)
    try:
        if link:
            own.symlink_to(game_folder, target_is_directory=True)
        yield
    finally:
        if link and own.is_symlink() and own.readlink() == game_folder:
            # Remove only a file the old program generated for this fixture.
            if legacy.is_file() and not legacy.is_symlink():
                import tomllib
                saved = tomllib.loads(legacy.read_text(encoding="utf-8-sig")).get("paths", {}).get("ra2_dir")
                if saved and (legacy.parent / saved).resolve() == game_folder.resolve():
                    legacy.unlink()
            own.unlink()
        config.unlink(missing_ok=True)


def install(work: Path, release: Path, program: Path, game_folder: Path, quarantine: bool) -> Game:
    """`release`'s package installed as a player would, with `program` in
    place of its own."""
    if platform() == "windows":
        folder = work / "Test Player/VERA"
        run(release, "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", f"/DIR={folder}",
            f"/GAMEDIR={game_folder}", f"/LOG={work / 'setup.log'}", timeout=300)
        shutil.copyfile(program, folder / "vera20k.exe")
        # vera20k*: the game and any setup (vera20k-X.Y.Z-windows-x64-setup.exe
        # and its .tmp) that an update left running.
        return Game(folder / "vera20k.exe", folder, [str(folder / "vera20k.exe")],
                    ["taskkill", "/F", "/T", "/IM", "vera20k*"], cwd=folder)
    data = data_folder()
    if platform() == "macos":
        mount = work / "release-mount"
        mount.mkdir()
        run("hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", mount, release)
        try:
            app = work / "VERA20K.app"
            run("ditto", mount / "VERA20K.app", app)
        finally:
            run("hdiutil", "detach", mount)
        shutil.copyfile(program, app / "Contents/MacOS/VERA20K")
        run("codesign", "--force", "--sign", "-", app)
        # Dragged into place, finished.
        run("ditto", app, MAC_APP)
        if quarantine:
            # What a browser marks its download with (0x0081), plus the
            # QTN_FLAG_DO_NOT_TRANSLOCATE (0x0100) that Finder's drag adds
            # (copyfile(3) COPYFILE_RUN_IN_PLACE). Without that bit macOS runs
            # even an approved copy from a read-only one (App Translocation),
            # which the game asks to be moved to Applications instead.
            run("xattr", "-r", "-w", "com.apple.quarantine", f"0181;{int(time.time()):x};Safari;", MAC_APP)
        return Game(MAC_APP / "Contents/MacOS/VERA20K", data, ["open", str(MAC_APP)],
                    ["pkill", "-f", str(MAC_APP)], staging=INSTALLED["macos"][1])
    # `release`'s own files around the test program, packed by this
    # checkout's script, which may differ from an older release's.
    release.chmod(0o755)
    extracted = work / "release-extract"
    extracted.mkdir()
    run(release, "--appimage-extract", cwd=extracted, stdout=subprocess.DEVNULL)
    package = work / "old-package"
    package.mkdir()
    # copy, not copyfile: appimage.sh keeps the program's executable bit.
    shutil.copy(program, package / "vera20k")
    for name in ("README.txt", "LICENSE-GPL", "THIRD_PARTY_LICENSES.html"):
        shutil.copyfile(extracted / "squashfs-root/usr/share/doc/vera20k" / name, package / name)
    # Older images may have resources embedded in the program.
    for name in ("languages", "Maps", "Terrain"):
        folder = extracted / "squashfs-root/usr/share/vera20k" / name
        if folder.is_dir():
            shutil.copytree(folder, package / name)
        else:
            (package / name).mkdir()
    LINUX_IMAGE.parent.mkdir(parents=True, exist_ok=True)
    run("bash", ROOT / ".github/release/linux/appimage.sh", package, LINUX_IMAGE)
    return Game(LINUX_IMAGE, data, [str(LINUX_IMAGE)], None)


def log_mark(log: Path) -> tuple[bytes, int]:
    """How the log begins and how long it is, before a scenario starts the game."""
    try:
        with open(log, "rb") as file:
            return file.read(256), os.fstat(file.fileno()).st_size
    except FileNotFoundError:
        return b"", 0


def wait_for(game: Game, mark: tuple[bytes, int], outcomes: dict[str, str], timeout: float) -> tuple[str, str]:
    """The first outcome whose pattern the log shows since `mark` (`log_mark`).
    An older game appends to logs/ra2.log, so its log is read past the mark. A
    newer one archives the previous run's log as it starts and opens a fresh
    one, so a log that no longer begins as it did is read from its start."""
    head, size = mark
    deadline = time.monotonic() + timeout
    text = ""
    while time.monotonic() < deadline:
        try:
            with open(game.log, "rb") as log:
                appended = log.read(len(head)) == head and os.fstat(log.fileno()).st_size >= size
                log.seek(size if appended else 0)
                text = log.read().decode("utf-8", "replace")
        except FileNotFoundError:
            pass
        else:
            for outcome, pattern in outcomes.items():
                if match := re.search(pattern, text):
                    return outcome, match.group(0)
        time.sleep(0.5)
    # A busy startup can push these clues out of the last 4000 characters.
    milestones = re.findall(r"VERA20k [\d.]+ (?:starting|main menu ready)|Window (?:de)?activated"
                            r"|Updater: restarting into VERA20k [\d.]+|Initialization complete", text)
    raise SystemExit(f"no outcome within {timeout:.0f} s; recent milestones: {milestones[-12:]}\n"
                     f"the log since starting:\n{text[-4000:]}")


def play(game: Game, scenario: str, version: str, attended: bool, require_menu: bool = False) -> None:
    """Start the installed game and check what the updater did."""
    before = game.original_hash = sha256(game.program)
    kept = game.files()
    mark = log_mark(game.log)
    started = time.monotonic()
    game.started_ns = time.time_ns()
    game.launch()
    failed = r"Updater: (check failed|updating to \S+ failed|cannot \w+)[^\n]*"
    if scenario == "update":
        if attended:
            print("Answer Update on the main menu's offer.", flush=True)
        outcomes = {"updated": rf"VERA20k {re.escape(version)} starting", "failed": failed,
                    "not offered": r"Updater: no newer release"}
    elif scenario == "manifest":
        outcomes = {"refused": r"Updater: check failed:[^\n]*signature[^\n]*",
                    "found": r"Updater: VERA20k \S+ (is available|needs a download by hand|is signed by another key)",
                    "other failure": failed}
    elif scenario == "rekey":
        outcomes = {"pointed": rf"Updater: VERA20k {re.escape(version)} is signed by another key",
                    "found": r"Updater: VERA20k \S+ (is available|needs a download by hand)",
                    "other failure": failed}
    else:
        if attended:
            print("Answer Update on the main menu's offer; it fails with the game's message box.", flush=True)
        outcomes = {"refused": rf"Updater: updating to {re.escape(version)} failed:[^\n]*SHA-256[^\n]*",
                    "other failure": failed, "updated": rf"VERA20k {re.escape(version)} starting"}
    timeout = 900 if attended else 300
    outcome, line = wait_for(game, mark, outcomes, timeout)
    print(f"{scenario}: {outcome} after {time.monotonic() - started:.0f} s: {line}", flush=True)
    expected = {"update": "updated", "rekey": "pointed"}.get(scenario, "refused")
    if outcome != expected:
        raise SystemExit(f"{scenario}: expected {expected}, not {outcome}")
    if scenario == "update" and require_menu:
        # The new game's own check can say "no newer release" while its
        # menu slides in. Only the old game's check decides the update.
        remaining = max(1, timeout - (time.monotonic() - started))
        ready = {"ready": rf"VERA20k {re.escape(version)} main menu ready"}
        _, line = wait_for(game, mark, ready, remaining)
        print(f"update: {line} after {time.monotonic() - started:.1f} s", flush=True)
    if attended and scenario == "rekey":
        input("Answer Later on the main menu's offer of a download from GitHub, then press Enter. ")
    if scenario != "update":
        # Long enough for an update that was not refused to have replaced it.
        time.sleep(10)
    game.stop_copy()
    after = sha256(game.program)
    if scenario == "update":
        if after == before:
            raise SystemExit("update: the program file was not replaced")
        if game.staging and game.staging.exists():
            raise SystemExit(f"update: {game.staging} was left behind")
    elif after != before:
        raise SystemExit(f"{scenario}: the program changed although the update was refused")
    if game.files() != kept:
        raise SystemExit(f"{scenario}: the player's files changed: {kept} -> {game.files()}")
    print(f"{scenario}: passed; game directory, saves and replays unchanged", flush=True)


def tamper(objects: Path, scenario: str, version: str) -> None:
    """Change what was signed, as a compromised download server could."""
    if scenario == "manifest":
        latest = objects / "latest.json"
        manifest = json.loads(latest.read_text())
        manifest["files"][installer()]["sha256"] = "0" * 64
        latest.write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n")
    elif scenario == "installer":
        path = objects / f"releases/v{version}/vera20k-{version}{SUFFIXES[installer()]}"
        data = bytearray(path.read_bytes())
        data[len(data) // 2] ^= 0xFF
        path.write_bytes(bytes(data))


def mac_launch_events(text: str) -> list[str]:
    """One timestamp per open PID and launch errors naming the game.
    Other apps may also use open. Never dump their paths or event contents."""
    events = []
    seen = set()
    for line in text.splitlines():
        stamp = re.match(r"\d{4}-\d\d-\d\d \d\d:\d\d:\d\d(?:\.\d+)?", line)
        if not stamp:
            continue
        if opened := re.search(r" open\[(\d+):", line):
            pid = opened[1]
            if pid not in seen:
                seen.add(pid)
                events.append(f"{stamp[0]} open pid={pid}")
        elif "vera20k" in line.lower() and (error := re.search(r"NSOSStatusErrorDomain Code=(-?\d+)", line)):
            event = "reopen" if "'rapp'" in line else "launch"
            events.append(f"{stamp[0]} VERA20K {event} NSOSStatusErrorDomain Code={error[1]}")
    return events


def mac_handoff(game: Game) -> None:
    """Show how far this scenario got, even when the old game had no trace."""
    if not game.started_ns:
        return
    program = ("missing" if not game.program.is_file() else
               "unchanged" if sha256(game.program) == game.original_hash else "replaced")
    print(f"--- macOS restart: program {program}, staging present={bool(game.staging and game.staging.exists())}")
    trace = game.log.with_name("update-restart.log")
    # Only the helper's own milestones. Launcher stderr can include private paths.
    if trace.is_file() and trace.stat().st_mtime_ns >= game.started_ns:
        for line in trace.read_text("utf-8", "replace").splitlines():
            if re.fullmatch(r"restart: (bundle replaced, parent=\d+|waiting, helper=\d+|parent pipe closed"
                            r"|cleanup status=\d+|invoking open|open status=\d+)", line):
                print(line)
    else:
        print("No restart trace for this scenario.")
    start = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(game.started_ns / 1e9))
    predicate = ('process == "open" OR ((process == "CoreServicesUIAgent" OR '
                 'subsystem == "com.apple.launchservices") AND eventMessage CONTAINS[c] "VERA20K")')
    opened = subprocess.run(["/usr/bin/log", "show", "--style", "compact", "--start", start,
                             "--predicate", predicate], capture_output=True, text=True, timeout=120)
    print(f"--- open processes and VERA20K launch errors since {start} (log show exit {opened.returncode})")
    print("\n".join(mac_launch_events(opened.stdout)) or "No matching records.", flush=True)


def report(work: Path, game: Game | None) -> None:
    """What a failed run leaves to explain it: the setup and game logs (the
    Windows ones are all under `work`) and the processes still running. On
    Windows those are the game and setup. On macOS they are the game and the
    helper an update starts (src/app/updater/install.rs), which waits for the
    game to exit and then starts the new version with `open`: all of them name
    the app. The stacks of each game process show where it is stuck, and the
    system log can show a rejected reopen even if `open` returned success."""
    logs = set(work.rglob("*.log"))
    if game and game.log.exists():
        logs.add(game.log)
    for log in sorted(logs):
        if log.name == "update-restart.log":
            continue  # Only mac_handoff prints the filtered restart trace.
        print(f"--- {log}, last 4000 characters:\n{log.read_text('utf-8', 'replace')[-4000:]}", flush=True)
    if platform() == "windows":
        listing = subprocess.run(["tasklist", "/V", "/FI", "IMAGENAME eq vera20k*"], capture_output=True,
                                 text=True, timeout=30)
        print(f"--- vera20k* processes:\n{listing.stdout}{listing.stderr}", flush=True)
    if platform() != "macos":
        return
    listing = subprocess.run(["ps", "-A", "-ww", "-o", "pid,ppid,pgid,stat,etime,args"], capture_output=True,
                             text=True, timeout=30)
    header, *rows = listing.stdout.splitlines() or [""]
    rows = [row for row in rows if str(MAC_APP) in row]
    print("--- processes naming the app:\n" + "\n".join([header, *rows]) + f"\n{listing.stderr}", flush=True)
    if game is None:
        return
    # A hung game may exit while the system log is being collected.
    # Capture its live stacks first and keep the two diagnostics independent.
    for pid, *_, args in (row.split(None, 5) for row in rows):
        if args.startswith(str(game.program)):
            stacks = work / f"sample-{pid}.txt"
            try:
                sampled = subprocess.run(["sample", pid, "1", "-file", stacks], capture_output=True, text=True,
                                         timeout=120)
                text = stacks.read_text("utf-8", "replace") if stacks.exists() else sampled.stdout + sampled.stderr
            except (OSError, subprocess.TimeoutExpired) as error:
                print(f"Could not sample process {pid} ({type(error).__name__})", flush=True)
                continue
            graph = text[max(text.find("Call graph:"), 0):].split("Binary Images:")[0]
            print(f"--- process {pid}'s stacks, first 8000 characters:\n{graph[:8000]}", flush=True)
    try:
        mac_handoff(game)
    except (OSError, subprocess.TimeoutExpired) as error:
        print(f"Could not finish macOS restart report ({type(error).__name__})", flush=True)


def command_run(args) -> None:
    with tempfile.TemporaryDirectory(prefix="vera20k-update-test-", ignore_cleanup_errors=True) as temp:
        work = Path(temp)
        game_folder = args.game
        if game_folder is None:
            game_folder = work / "game"
            shutil.copytree(TEST_GAME, game_folder, ignore=shutil.ignore_patterns("README.md"))
        objects = publish(work, args.key, args.version, args.release)
        pristine = work / "published"
        shutil.copytree(objects, pristine)
        if "rekey" in args.scenario:
            rekeyed = publish_rekeyed(work, args.version, args.release)
        print(f"published {sorted(p.relative_to(objects).as_posix() for p in objects.rglob('*') if p.is_file())}",
              flush=True)
        server = serve(objects, args.rate)
        # A run stopped early leaves its copy.
        remove_installed()
        game = None
        with first_launch_config(game_folder, previous_release=bool(args.installed)):
            try:
                game = install(work, args.installed or args.release, args.program, game_folder, args.quarantine)
                if args.quarantine:
                    print("macOS asks before the first start: allow it in System Settings, Privacy & Security.",
                          flush=True)
                for scenario in args.scenario:
                    shutil.rmtree(objects)
                    shutil.copytree(rekeyed if scenario == "rekey" else pristine, objects)
                    tamper(objects, scenario, args.version)
                    play(game, scenario, args.version, args.attended, args.require_menu)
            except BaseException:
                try:
                    report(work, game)
                except Exception as error:
                    print(f"cannot report the failed run: {error}", flush=True)
                raise
            finally:
                server.shutdown()
                if game:
                    # A scenario that failed leaves the game running.
                    game.stop_copy()
                remove_installed()
    print(f"update test passed: {', '.join(args.scenario)}")


def update_key(directory: Path) -> str:
    """A new signing key whose public half Git Bash passes on unchanged: it
    rewrites a value starting with "/" as a path before a native program sees
    it (MSYS2 path conversion), so Cargo would embed, or publish-r2.sh's jq
    write as the manifest's `update_key`, another value."""
    while (key := signing_key(directory)[1]).startswith("/"):
        pass
    return key


def publish_rekeyed(work: Path, version: str, release: Path | None) -> Path:
    """`version` published after a key change: signed by a new key, which its
    manifest names."""
    new_key = work / "new-key"
    new_key.mkdir()
    update_key(new_key)
    return publish(work / "rekey", new_key / "signing-key.pem", version, release)


def command_fixture(directory: Path) -> None:
    """latest.json, its signature and the public key, for a release 1.2.3 of
    small stand-in installers."""
    with tempfile.TemporaryDirectory() as temp:
        key = Path(temp) / "key"
        key.mkdir()
        signing_key(key)
        objects = publish(Path(temp), key / "signing-key.pem", "1.2.3", None)
        directory.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(objects / "latest.json", directory / "manifest.json")
        shutil.copyfile(objects / "releases/v1.2.3/manifest.json.sig", directory / "manifest.json.sig")
        (directory / "update-key.pub").write_text(public_key(key / "signing-key.pem") + "\n")


def absolute(value: str) -> Path:
    """A command-line path made absolute, since the installers run in other folders."""
    return Path(value).resolve()


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    key = commands.add_parser("key", help="make a signing key and print its public half")
    key.add_argument("directory", type=Path)
    test = commands.add_parser("run", help="update an installed older build to the release")
    test.add_argument("--key", type=absolute, required=True, help="the signing key's PEM")
    test.add_argument("--release", type=absolute, required=True, help="this platform's release installer")
    test.add_argument("--version", required=True, help="the release's version")
    test.add_argument("--program", type=absolute, required=True, help="the older test build's program")
    test.add_argument("--installed", type=absolute,
                      help="the installer the older build came with; default: --release")
    test.add_argument("--game", type=absolute, help="a game folder; default: the installer's stand-in")
    test.add_argument("--require-menu", action="store_true",
                      help="require the updated game's main menu ready log entry (needs real game data)")
    test.add_argument("--attended", action="store_true", help="a person answers the offer")
    test.add_argument("--quarantine", action="store_true",
                      help="with --attended on macOS: mark the copy as a browser download")
    test.add_argument("--rate", type=float, help="serve at most this many bytes a second")
    test.add_argument("--scenario", nargs="+", choices=["manifest", "installer", "rekey", "update"],
                      default=["manifest", "installer", "rekey", "update"])
    fixture = commands.add_parser("fixture", help="write the Rust updater tests' signed manifest")
    fixture.add_argument("directory", type=Path)
    args = parser.parse_args(argv)
    if args.command == "run" and args.require_menu and args.game is None:
        parser.error("--require-menu needs --game with real game data")
    if args.command == "run" and args.quarantine and not (args.attended and platform() == "macos"):
        parser.error("--quarantine needs --attended on macOS: a person allows the first start")
    if args.command == "key":
        args.directory.mkdir(parents=True, exist_ok=True)
        print(update_key(args.directory))
    elif args.command == "run":
        command_run(args)
    else:
        command_fixture(args.directory)


if __name__ == "__main__":
    main()
