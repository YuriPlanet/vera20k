"""Original RA2 rules.ini as the producers' input data.

VERA20K_RA2_RULES_INI names an extracted copy; otherwise the asset binary
extracts rules.ini from the RA2_DIR installation's archives (the file RA2
Mode reads: ra2.mix, as the Rust tests' retail_archive_bytes("rules.ini")).
The reader below only looks values up; the producers hand the native code
the values the original readers store, as each producer declares.
"""
from __future__ import annotations

from fractions import Fraction
from functools import lru_cache
import math
import os
from pathlib import Path
import re
import tempfile

from tools.native_oracle import OracleError


@lru_cache(maxsize=1)
def rules_bytes() -> bytes:
    explicit = os.environ.get('VERA20K_RA2_RULES_INI')
    if explicit:
        return Path(explicit).expanduser().read_bytes()
    retail_dir = os.environ.get('RA2_DIR')
    if not retail_dir:
        raise OracleError('Set VERA20K_RA2_RULES_INI, or RA2_DIR for the asset binary to extract rules.ini')
    from tools import ra2_compat
    with tempfile.TemporaryDirectory() as work:
        data, _ = ra2_compat.extract_bytes(ra2_compat.find_asset(os.environ.get('VERA20K_ASSET_BIN')),
                                           'rules.ini', Path(retail_dir), Path(work))
    return data


class Ini:
    """Sections and keys in file order; a repeated key keeps the later value."""

    def __init__(self, data: bytes | None = None):
        self.sections: dict[str, dict[str, str]] = {}
        self.order: dict[str, list[str]] = {}
        current = None
        for line in (rules_bytes() if data is None else data).decode('latin-1').splitlines():
            line = line.split(';', 1)[0].strip()
            if not line:
                continue
            header = re.match(r'^\[([^\]]+)\]', line)
            if header:
                current = header.group(1).strip()
                self.sections.setdefault(current, {})
                self.order.setdefault(current, [])
                continue
            if current is None or '=' not in line:
                continue
            key, value = (part.strip() for part in line.split('=', 1))
            if key not in self.sections[current]:
                self.order[current].append(key)
            self.sections[current][key] = value

    def get(self, section, key, default=None):
        return self.sections.get(section, {}).get(key, default)

    def values(self, section):
        return [self.sections[section][key] for key in self.order.get(section, [])]

    def type_list(self, section):
        names = []
        for name in self.values(section):
            if name not in names:
                names.append(name)
        return names


def read_bool(value, default):
    return default if not value else value[0].upper() in 'YT1'


def read_int(value, default):
    if not value:
        return default
    match = re.match(r'^\s*([-+]?\d+)', value)
    return int(match.group(1)) if match else 0


def chop(value: Fraction) -> float:
    """The double nearest value toward zero: x87 arithmetic under the game's
    control word 0x0E7F (53-bit precision, round toward zero)."""
    nearest = float(value)
    if Fraction(nearest) == value or abs(Fraction(nearest)) < abs(value):
        return nearest
    return math.nextafter(nearest, 0.0)


def verses(text: str | None) -> list[float]:
    """The eleven doubles Warhead Read_INI (0x007204E0) stores: a token with
    '%' as atoi(token) * 0.01 under the game's chop, else atof; missing
    entries keep 1.0."""
    out = []
    for token in (text or '').split(',')[:11]:
        token = token.strip()
        if not token:
            continue
        out.append(chop(Fraction(read_int(token, 0)) * Fraction(0.01)) if '%' in token else float(token))
    return out + [1.0] * (11 - len(out))


def weapon(ini: Ini, name: str) -> dict:
    """A weapon's inputs to the base defense values: Damage=, ROF=, its
    Projectile's AA= (default no) and AG= (default yes), its Warhead's
    Verses=."""
    section = ini.sections.get(name, {})
    projectile = ini.sections.get(section.get('Projectile'), {})
    return dict(damage=read_int(section.get('Damage'), 0), rof=read_int(section.get('ROF'), 0),
                aa=read_bool(projectile.get('AA'), False), ag=read_bool(projectile.get('AG'), True),
                verses=verses(ini.get(section.get('Warhead'), 'Verses')))
