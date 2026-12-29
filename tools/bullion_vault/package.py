"""Build or check the portable VERA20k Extended mod."""

import argparse
from hashlib import sha256
from pathlib import Path
import zipfile


SOURCE = Path(__file__).resolve().parents[2] / "data" / "Mods" / "BullionVault"
# Keep the archive independent of working copies, local game INIs and SDK output.
FILES = frozenset("""
mod.ini strings.ini tc-art.ini tc-rules.ini vault-art.ini vault-rules.ini
rules.wasm ui.wasm
flight.ini fuel.ini fuel-art.ini VFUEL.png vfuel.vxl vfuel.hva
VFOIL.png VFOIL.mask.png VFOILMK.png VFOILMK.mask.png OILICON.png
VFBUNK.png VFBUNK.mask.png VFBUNKMK.png VFBUNKMK.mask.png BUNKICON.png
VTRDC.png VTRDC.mask.png VTRDCMK.png VTRDCMK.mask.png VTLIFT.png VTLIFT.mask.png
TCICON.png
vehicle.ini graphics.ini DXSGNL.png Skywarden.glb Skywarden.mask.png
""".split()) | frozenset(
    f"Q{index}.png" for index in range(122)
) | frozenset(
    f"Q{index}.{state}.png"
    for index in range(35, 44)
    for state in ("hover", "pressed", "disabled")
)


def contents(source=SOURCE):
    files = {}
    for name in sorted(FILES):
        path = source / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Missing or linked VERA20k Extended file: {name}")
        files[name] = path.read_bytes()
    # The mod's file list (docs/en/modding.md, "A mod's file list") for this
    # flat, fixed set of files. It skips the display metadata, strings and the
    # list itself.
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
            raise ValueError("Unexpected contents in the VERA20k Extended archive")
        for name, expected in files.items():
            if package.read(name) != expected:
                raise ValueError(f"VERA20k Extended content mismatch: {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--check", action="store_true", help="verify an installed archive")
    args = parser.parse_args()
    if not args.check:
        build(args.archive)
    check(args.archive)
