"""Read startup keys without decoding unrelated native player-profile bytes."""
from __future__ import annotations

from pathlib import Path


def value(raw: bytes, section: str, key: str) -> str | None:
    active = False
    for line in raw.removeprefix(b'\xef\xbb\xbf').split(b'\n'):
        line = line.strip()
        if line.startswith(b'['):
            active = line.partition(b']')[0][1:].strip().lower() == section.lower().encode()
        elif active:
            name, sep, body = line.partition(b'=')
            if sep and name.strip().lower() == key.lower().encode():
                body = body.strip()
                if body.startswith(b'"'):
                    body, quote, _ = body[1:].rpartition(b'"')
                    if not quote:
                        raise ValueError(f'[{section}] {key} has an unterminated quote')
                else:
                    body = body.partition(b';')[0].rstrip()
                return body.decode('utf-8')
    return None


def quote(text: str) -> str:
    if any(char in text for char in '\r\n\0'):
        raise ValueError('invalid INI line break or NUL')
    return f'"{text}"' if ';' in text or text.startswith('"') or text.strip() != text else text


def game_dir(raw: bytes) -> str | None:
    game = value(raw, 'Paths', 'GameDir')
    if game and not Path(game).is_absolute():
        installation = value(raw, 'Paths', 'InstallDir')
        if installation:
            return str(Path(installation) / game)
    return game


def startup_profile(path: Path) -> tuple[Path, bytes]:
    """Read the startup sections used to seed a private checkout. Old installations
    may not have had their first game launch since the upgrade yet."""
    raw = path.read_bytes() if path.is_file() else b''
    redirect = value(raw, 'Paths', 'SettingsDir')
    if redirect:
        path = path.parent / redirect / 'VERA.INI'
        raw = path.read_bytes()
    if game_dir(raw) is not None:
        return path, raw
    old = path.with_name('config.toml.launcher-bak')
    if not old.is_file():
        old = path.with_name('config.toml')
    if not old.is_file():
        return path, raw
    import tomllib
    data = tomllib.loads(old.read_text(encoding='utf-8-sig'))
    game = data.get('paths', {}).get('ra2_dir')
    if not isinstance(game, str) or not game:
        raise ValueError(f'{old} has no game directory')
    # The game owns player migration. Read only the non-personal startup
    # options an isolated tool run may need, without changing either file.
    lines = ['[Paths]', 'GameDir=' + quote(game), '[INI]']
    for key, text in data.get('ini', {}).items():
        if isinstance(text, str):
            lines.append(key.replace('_', '') + '=' + quote(text))
    lines.append('[VERA]')
    for section in ('graphics', 'gameplay'):
        for key, setting in data.get(section, {}).items():
            if isinstance(setting, (bool, int)):
                lines.append(key.replace('_', '') + '=' + str(setting).lower())
    return old, ('\n'.join(lines) + '\n').encode()
