"""Sign, notarize, or verify a Release-workflow disk image.

The protected macos-signing environment supplies an encrypted, dedicated
keychain and its password. Passwords never enter subprocess arguments or logs.
Apple supports transferring file-based keychains between Macs:
https://support.apple.com/guide/keychain-access/kyca1121/mac
"""
from __future__ import annotations

import argparse
import base64
from contextlib import contextmanager
import ctypes
import json
import os
from pathlib import Path
import plistlib
import shlex
import shutil
import subprocess
import tempfile
import time


class CommandFailed(RuntimeError):
    def __init__(self, message: str, status: int):
        super().__init__(message)
        self.status = status


def command(args: list[str], expect: int = 0) -> str:
    result = subprocess.run(args, capture_output=True, text=True)
    if result.returncode != expect:
        # stapler reports on stdout and leaves stderr empty.
        detail = result.stderr.strip() or result.stdout.strip()[-2000:]
        raise CommandFailed(f"{args[0]} failed ({result.returncode}): {detail}", result.returncode)
    return result.stdout


# stapler's status when it cannot reach Apple's ticket server (sysexits
# EX_NOHOST). GitHub's macOS 15 runners got it now and then in Release run
# 41904984092, for images Apple had accepted and whose tickets validated on
# another Mac.
STAPLER_NO_HOST = 68


def stapler(action: str, image: Path, *, attempts: int = 5, wait: float = 30) -> None:
    """`xcrun stapler <action> <image>`, tried again while Apple is unreachable."""
    for attempt in range(1, attempts + 1):
        try:
            command(["xcrun", "stapler", action, str(image)])
            return
        except CommandFailed as error:
            if error.status != STAPLER_NO_HOST or attempt == attempts:
                raise
        print(f"stapler {action} could not reach Apple (attempt {attempt} of {attempts}); "
              f"trying again in {wait:.0f} s.", flush=True)
        time.sleep(wait)


# The game's app. The launcher's disk image passes its own (release.yml).
GAME_APP = "VERA20K.app"


def bundle_program(app: Path) -> Path:
    """The executable a regular app bundle names in its Info.plist."""
    plist = app / "Contents/Info.plist"
    if app.is_symlink() or not app.is_dir() or plist.is_symlink() or not plist.is_file():
        raise RuntimeError(f"The disk image does not contain the expected {app.name}.")
    with plist.open("rb") as stream:
        name = plistlib.load(stream).get("CFBundleExecutable")
    program = app / "Contents/MacOS" / name if isinstance(name, str) and name else None
    if program is None or "/" in name or program.is_symlink() or not program.is_file():
        raise RuntimeError(f"{app.name} lacks the program its Info.plist names.")
    return program


@contextmanager
def signing_keychain(directory: Path):
    names = ("MACOS_SIGNING_KEYCHAIN", "MACOS_SIGNING_KEYCHAIN_PASSWORD")
    if any(not os.environ.get(name) for name in names):
        raise RuntimeError("The protected macos-signing environment is missing signing credentials.")
    # Child processes do not inherit the encrypted keychain or its password.
    data = base64.b64decode(os.environ.pop(names[0]), validate=True)
    password = os.environ.pop(names[1]).encode()
    path = directory / "signing.keychain-db"
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(descriptor, "wb") as stream:
        stream.write(data)
    del data
    security = ctypes.CDLL("/System/Library/Frameworks/Security.framework/Security")
    security.SecKeychainOpen.argtypes = [ctypes.c_char_p, ctypes.POINTER(ctypes.c_void_p)]
    security.SecKeychainOpen.restype = ctypes.c_int32
    security.SecKeychainUnlock.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_bool]
    security.SecKeychainUnlock.restype = ctypes.c_int32
    security.SecKeychainLock.argtypes = [ctypes.c_void_p]
    security.SecKeychainLock.restype = ctypes.c_int32
    core = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    core.CFRelease.argtypes = [ctypes.c_void_p]
    reference = ctypes.c_void_p()
    original = None
    try:
        status = security.SecKeychainOpen(os.fsencode(path), ctypes.byref(reference))
        if status:
            raise RuntimeError(f"Cannot open signing keychain: OSStatus {status}")
        status = security.SecKeychainUnlock(reference, len(password), password, True)
        if status:
            raise RuntimeError(f"Cannot unlock signing keychain: OSStatus {status}")
        # Re-authorize Apple's signing tools on this host. Without -k, security
        # reads its password from stdin; no secret enters argv or its output.
        result = subprocess.run(["security", "set-key-partition-list", "-S", "apple-tool:,apple:",
                                 "-s", "-t", "private", str(path)], input=password + b"\n",
                                capture_output=True, start_new_session=True, timeout=60)
        if result.returncode:
            raise RuntimeError(f"Cannot authorize the CI signing key (exit {result.returncode}).")
        del password
        # The copied keychain may normally lock after five minutes. Keep only
        # this disposable CI copy unlocked beyond the bounded notary wait.
        command(["security", "set-keychain-settings", "-lut", "3600", str(path)])
        original = shlex.split(command(["security", "list-keychains", "-d", "user"]))
        command(["security", "list-keychains", "-d", "user", "-s", *original, str(path)])
        yield path
    finally:
        if reference:
            security.SecKeychainLock(reference)
            core.CFRelease(reference)
        if original is not None:
            command(["security", "list-keychains", "-d", "user", "-s", *original])
        path.unlink(missing_ok=True)


def submit_and_wait(image: Path, keychain: Path, records: Path, timeout: str) -> str:
    auth = ["--keychain-profile", "VERA20k-notary", "--keychain", str(keychain)]
    receipt = json.loads(command(["xcrun", "notarytool", "submit", str(image), *auth,
                                  "--output-format", "json", "--no-progress"]))
    submission = receipt["id"]
    (records / "submission.json").write_text(json.dumps(receipt, indent=2) + "\n")
    print(f"Apple notarization submission: {submission}", flush=True)
    # Preserve the ID immediately. A first submission can outlast this job;
    # a timeout must never silently publish or resubmit the image.
    result = subprocess.run(["xcrun", "notarytool", "wait", submission, *auth,
                             "--timeout", timeout, "--output-format", "json"],
                            capture_output=True, text=True)
    raw = result.stdout.strip() or result.stderr.strip()
    try:
        status = json.loads(raw)
    except json.JSONDecodeError:
        status = {"id": submission, "message": "No structured notarization result returned."}
    (records / "status.json").write_text(json.dumps(status, indent=2) + "\n")
    if result.returncode or status.get("status") != "Accepted":
        if status.get("status") in {"Invalid", "Rejected"}:
            subprocess.run(["xcrun", "notarytool", "log", submission, *auth,
                            str(records / "log.json")], capture_output=True, text=True)
        raise RuntimeError(f"Notarization {submission} was not accepted; see the notarization artifact. "
                           "Resume that submission rather than uploading it again.")
    command(["xcrun", "notarytool", "log", submission, *auth, str(records / "log.json")])
    return submission


def notarize(image: Path, output: Path, records: Path, identity: str, team: str, timeout: str,
             app_name: str = GAME_APP):
    if not image.is_file() or output.exists():
        raise RuntimeError("Expected an input image and a new output path.")
    output.parent.mkdir(parents=True, exist_ok=True)
    records.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="vera20k-signing-") as temporary:
        work = Path(temporary)
        with signing_keychain(work) as keychain:
            identities = command(["security", "find-identity", "-v", "-p", "codesigning", str(keychain)])
            if identity not in identities:
                raise RuntimeError("The expected Developer ID identity is not valid in the signing keychain.")
            probe = work / "signing-check"
            shutil.copyfile("/usr/bin/true", probe)
            command(["codesign", "--force", "--timestamp", "--sign", identity,
                     "--keychain", str(keychain), str(probe)])
            command(["codesign", "--verify", "--strict", str(probe)])
            print("Signing key access verified on this Mac.", flush=True)
            writable = work / "image.dmg"
            mount = work / "mount"
            mount.mkdir()
            command(["hdiutil", "convert", str(image), "-format", "UDRW", "-o", str(writable)])
            command(["hdiutil", "attach", "-nobrowse", "-readwrite", "-mountpoint", str(mount), str(writable)])
            try:
                image_app = mount / app_name
                bundle_program(image_app)
                # Sign on the runner's native filesystem, then package the sealed
                # bundle. Updating a Mach-O signature on the mounted image can
                # fail in the Code Signing subsystem even when the key works.
                app = work / app_name
                command(["ditto", str(image_app), str(app)])
                command(["codesign", "--force", "--options", "runtime", "--timestamp", "--sign", identity,
                         "--keychain", str(keychain), str(app)])
                command(["codesign", "--verify", "--strict", "--verbose=2", str(app)])
                details = subprocess.run(["codesign", "-dv", "--verbose=4", str(app)],
                                         capture_output=True, text=True, check=True).stderr
                if f"TeamIdentifier={team}" not in details or "(runtime)" not in details or "Timestamp=" not in details:
                    raise RuntimeError("The app lacks the expected team, hardened runtime or secure timestamp.")
                shutil.rmtree(image_app)
                command(["ditto", str(app), str(image_app)])
                command(["codesign", "--verify", "--strict", str(image_app)])
            finally:
                command(["hdiutil", "detach", str(mount)])
            command(["hdiutil", "convert", str(writable), "-format", "UDZO", "-o", str(output)])
            command(["codesign", "--force", "--timestamp", "--sign", identity,
                     "--keychain", str(keychain), str(output)])
            command(["codesign", "--verify", "--strict", str(output)])
            submit_and_wait(output, keychain, records, timeout)
        # No signing credentials remain when the distribution checks run.
        stapler("staple", output)
        verify_distribution(output, app_name=app_name)
    print("Developer ID signing, notarization and ticket validation succeeded.", flush=True)


def verify_distribution(image: Path, *, smoke_test: bool = False, app_name: str = GAME_APP):
    """Require valid signatures and Apple's ticket without changing the image.

    Promotion and signing never execute the payload. Only the separate updater
    test opts into the help-command smoke test after all validation succeeds.
    """
    if image.is_symlink() or not image.is_file():
        raise RuntimeError("Expected a regular macOS disk image.")
    command(["codesign", "--verify", "--strict", str(image)])
    stapler("validate", image)
    command(["spctl", "--assess", "--type", "open", "--context", "context:primary-signature",
             "--verbose=4", str(image)])
    command(["hdiutil", "verify", str(image)])
    with tempfile.TemporaryDirectory(prefix="vera20k-verify-") as temporary:
        mount = Path(temporary)
        command(["hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", str(mount), str(image)])
        try:
            app = mount / app_name
            program = bundle_program(app)
            command(["codesign", "--verify", "--strict", "--verbose=2", str(app)])
            command(["spctl", "--assess", "--type", "execute", "--verbose=4", str(app)])
            if smoke_test:
                # The usage switch leaves through gamemd's WinMain shutdown,
                # which returns 1 (0x006BE161).
                command([str(program), "-h"], expect=1)
        finally:
            command(["hdiutil", "detach", str(mount)])
    print("Mac installer and app signatures and Apple notarization verified.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    operations = parser.add_subparsers(dest="operation", required=True)
    signing = operations.add_parser("sign", help="Sign, notarize and staple a new image")
    signing.add_argument("image", type=Path)
    signing.add_argument("output", type=Path)
    signing.add_argument("--records", type=Path, required=True)
    signing.add_argument("--identity", required=True)
    signing.add_argument("--team", required=True)
    signing.add_argument("--timeout", default="2h")
    verify = operations.add_parser("verify", help="Verify an existing image without signing credentials")
    verify.add_argument("image", type=Path)
    verify.add_argument("--smoke-test", action="store_true", help="Run the verified app's help command")
    for operation in (signing, verify):
        operation.add_argument("--app", default=GAME_APP, help="The app on the image (default: %(default)s)")
    args = parser.parse_args()
    if not args.app.endswith(".app") or "/" in args.app or args.app.startswith("."):
        parser.error("--app takes the name of an app at the top of the image")
    if args.operation == "verify":
        if args.smoke_test and args.app != GAME_APP:
            parser.error("--smoke-test runs only the game's help command")
        verify_distribution(args.image.absolute(), smoke_test=args.smoke_test, app_name=args.app)
    else:
        notarize(args.image.resolve(), args.output.resolve(), args.records.resolve(),
                 args.identity, args.team, args.timeout, app_name=args.app)


if __name__ == "__main__":
    main()
