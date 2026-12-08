"""Regression checks for the version and certificate accepted at APK promotion."""

import base64
import importlib.util
import io
import os
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import zipfile


SOURCE = Path(__file__).resolve().parents[1] / ".github/release/android/apk.py"
SPEC = importlib.util.spec_from_file_location("release_apk", SOURCE)
apk = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(apk)


def make_elf64_so(*, machine=183, align=16384, vaddr=0x4000, offset=0x4000):
    header = bytearray(64)
    header[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<HH", header, 16, 3, machine)
    struct.pack_into("<Q", header, 32, 64)
    struct.pack_into("<HH", header, 54, 56, 1)
    phdr = struct.pack("<IIQQQQQQ", 1, 5, offset, vaddr, vaddr, 0x1000, 0x1000, align)
    return bytes(header) + phdr


def make_zip_with_so(payload, *, compress_type=zipfile.ZIP_STORED):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as archive:
        info = zipfile.ZipInfo("lib/arm64-v8a/libvera20k_android.so")
        info.compress_type = compress_type
        archive.writestr(info, payload)
    buf.seek(0)
    return zipfile.ZipFile(buf, "r")


class AndroidReleaseTests(unittest.TestCase):
    def test_version_code_is_the_same_at_promotion_and_increases_across_midnight(self):
        self.assertEqual(apk.version_code("20261128-000000"), 217_987_200)
        self.assertEqual(apk.version_code("20261127-235959"), 217_987_199)
        self.assertEqual(apk.version_code("20860718-132000"), 2_100_000_000)
        for stamp in ("20200101-000000", "20860718-132001", "20261128-00000"):
            with self.subTest(stamp=stamp), self.assertRaises(ValueError):
                apk.version_code(stamp)

    def test_the_trusted_certificate_must_be_the_only_signer(self):
        trusted, other = "a1" * 32, "b2" * 32
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            pin = directory / "certificate.sha256"
            pin.write_text(trusted + "\n", encoding="ascii")
            with patch.object(apk, "CERTIFICATE", pin), patch.object(apk.subprocess, "check_output") as verify:
                verify.return_value = f"Number of signers: 1\nSigner #1 certificate SHA-256 digest: {trusted}\n"
                apk.check_signer(directory, Path("release.apk"))
                for certificates in ([other], [trusted, other]):
                    verify.return_value = f"Number of signers: {len(certificates)}\n" + "".join(
                        f"Signer #{i} certificate SHA-256 digest: {value}\n"
                        for i, value in enumerate(certificates, 1))
                    with self.subTest(certificates=certificates), self.assertRaisesRegex(ValueError, "one signer"):
                        apk.check_signer(directory, Path("release.apk"))

    def test_native_library_requires_stored_aarch64_elf_with_16kb_load_alignment(self):
        with make_zip_with_so(make_elf64_so()) as archive:
            apk.check_native_library(archive, archive.infolist()[0])
        with make_zip_with_so(make_elf64_so(), compress_type=zipfile.ZIP_DEFLATED) as archive:
            with self.assertRaisesRegex(ValueError, "Compressed native library"):
                apk.check_native_library(archive, archive.infolist()[0])
        with make_zip_with_so(make_elf64_so(machine=62)) as archive:
            with self.assertRaisesRegex(ValueError, "AArch64 ELF"):
                apk.check_native_library(archive, archive.infolist()[0])
        for kwargs in ({"align": 4096}, {"vaddr": 0x5000, "offset": 0x4000}):
            with self.subTest(**kwargs), make_zip_with_so(make_elf64_so(**kwargs)) as archive:
                with self.assertRaisesRegex(ValueError, "16 KB LOAD alignment"):
                    apk.check_native_library(archive, archive.infolist()[0])

    def test_sign_rejects_empty_credentials_and_decodes_wrapped_base64(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            unsigned = root / "unsigned.apk"
            unsigned.write_bytes(b"placeholder")
            for keystore, password in (("", "secret"), ("  \n\t ", "secret"), ("dGVzdA==", "")):
                with self.subTest(keystore=keystore, password=password), patch.dict(
                    os.environ,
                    {"ANDROID_SIGNING_KEYSTORE": keystore, "ANDROID_SIGNING_PASSWORD": password},
                    clear=False,
                ):
                    with self.assertRaisesRegex(ValueError, "Missing Android signing credentials"):
                        apk.sign(root, unsigned, root / "out.apk", "0.4.3", 217_987_200)

            raw_p12 = b"pkcs12-keystore-bytes"
            wrapped = base64.b64encode(raw_p12).decode("ascii")
            wrapped = wrapped[:8] + "\n  " + wrapped[8:] + "\r\n"
            captured = {}

            def fake_run(cmd, *, check, env):
                ks_path = Path(cmd[cmd.index("--ks") + 1])
                out_path = Path(cmd[cmd.index("--out") + 1])
                captured["keystore"] = ks_path.read_bytes()
                captured["password"] = env.get("ANDROID_SIGNING_PASSWORD")
                out_path.write_bytes(b"signed-apk-bytes")

            with patch.dict(
                os.environ,
                {"ANDROID_SIGNING_KEYSTORE": wrapped, "ANDROID_SIGNING_PASSWORD": "secret"},
                clear=False,
            ), patch.object(apk, "check_package"), patch.object(apk, "check_signer"), patch.object(
                apk.subprocess, "run", side_effect=fake_run
            ):
                output = root / "signed" / "vera20k.apk"
                apk.sign(root, unsigned, output, "0.4.3", 217_987_200)
                self.assertEqual(captured, {"keystore": raw_p12, "password": "secret"})
                self.assertEqual(output.read_bytes(), b"signed-apk-bytes")
                self.assertNotIn("ANDROID_SIGNING_KEYSTORE", os.environ)
                self.assertNotIn("ANDROID_SIGNING_PASSWORD", os.environ)
