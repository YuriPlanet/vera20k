"""Build or check the desktop Trade Center mod using only its own files."""

import argparse
from hashlib import sha256
from pathlib import Path
import zipfile


SOURCE = Path(__file__).resolve().parents[2] / "data" / "Mods" / "BullionVault"
# Keep the archive independent of working copies, local game INIs and SDK output.
FILES = frozenset("""
mod.ini strings.ini tc-art.ini tc-rules.ini vault-art.ini vault-rules.ini
rules.wasm ui.wasm
VTRDC.png VTRDC.mask.png VTRDCMK.png VTRDCMK.mask.png VTLIFT.png VTLIFT.mask.png
T5A.png T5N.png T8A.png T8N.png TCICON.png TCHINT.png TCHINT2.png TXART.png
TCBACKA.png TCBACKN.png TCBOXA.png TCBOXN.png TCDKEY.png TCDRATE.png TCDTIME.png
TCHOLD.png TCHOT.png TCINFO.png TCINVEST.png TCLITA.png TCLITN.png
TCPKEY.png TCPRATE.png TCPTIME.png TCROW.png TCSHORTA.png TCSHORTN.png TCVIEWA.png TCVIEWN.png
TXBACKA.png TXBACKN.png TXBOXA.png TXBOXN.png TXDKEY.png TXDRATE.png TXDTIME.png
TXHOLD.png TXHOT.png TXINVEST.png TXLITA.png TXLITN.png
TXPKEY.png TXPRATE.png TXPTIME.png TXROW.png TXSHORTA.png TXSHORTN.png TXVIEWA.png TXVIEWN.png
""".split())


def contents(source=SOURCE):
    files = {}
    for name in sorted(FILES):
        path = source / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Missing or linked Trade Center file: {name}")
        files[name] = path.read_bytes()
    # Match the game's Make File List action for this flat, fixed set of
    # files. It skips the display metadata, strings and the list itself.
    lines = ["VERA20K mod files 1"]
    for name in sorted(files, key=str.upper):
        if name not in {"mod.ini", "strings.ini"}:
            data = files[name]
            lines.append(f"{sha256(data).hexdigest()} {len(data)} {name}")
    files["mod-files.txt"] = ("\n".join(lines) + "\n").encode("ascii")
    return files


def build(archive, source=SOURCE):
    files = contents(source)
    archive.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(archive, "w") as output:
        for name, data in files.items():
            # Fixed timestamp and permissions, independent of checkout and OS.
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            output.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)


def check(archive, source=SOURCE):
    files = contents(source)
    with zipfile.ZipFile(archive) as package:
        if sorted(package.namelist()) != sorted(files):
            raise ValueError("Unexpected contents in the Trade Center archive")
        for name, expected in files.items():
            if package.read(name) != expected:
                raise ValueError(f"Trade Center content mismatch: {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--check", action="store_true", help="verify an installed archive")
    args = parser.parse_args()
    if not args.check:
        build(args.archive)
    check(args.archive)
