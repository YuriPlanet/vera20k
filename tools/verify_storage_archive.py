"""Read-only verification of reviewed experiment archives and restored copies.

Use a trusted local manifest, never the USB's copy alone. This command does
not migrate data, follow links inside archives or inspect build outputs.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import plistlib
import stat
import subprocess
import sys


def _plain_directory(root: Path):
    if (not root.is_absolute() or root.resolve(strict=True) != root
            or not root.is_dir() or 'multiplayer-deploy' in root.parts):
        raise ValueError(f'Expected a physical archive directory: {root}')


@contextmanager
def _open(path: Path):
    # Also refuse a renamed parent on systems with O_NOFOLLOW_ANY.
    flags = os.O_RDONLY | getattr(os, 'O_NOFOLLOW_ANY', os.O_NOFOLLOW) | os.O_NONBLOCK
    with os.fdopen(os.open(path, flags), 'rb') as handle:
        info = os.fstat(handle.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise ValueError(f'Expected a private regular file: {path}')
        yield handle, info


def _manifest(path: Path) -> bytes:
    with _open(path) as (handle, info):
        if info.st_size > 64 * 1024**2:
            raise ValueError('Oversized archive manifest')
        return handle.read()


def verify_tree(root: Path, record: dict) -> tuple[int, int, int]:
    """Compare every name, type, link text, directory mode and file fingerprint."""
    _plain_directory(root)
    device = root.stat().st_dev
    entries = record['entries']
    if not isinstance(entries, dict) or not entries:
        raise ValueError('Empty or invalid inventory')
    seen = set()
    count = size = links = 0
    pending = [root]
    while pending:
        path = pending.pop()
        name = str(path.relative_to(root))
        info = path.lstat()
        if (info.st_dev != device or name not in entries or name in seen
                or path.name in ('.git', 'multiplayer-deploy')):
            raise ValueError(f'Unexpected archive entry: {name}')
        seen.add(name)
        mode = stat.S_IMODE(info.st_mode)
        if stat.S_ISDIR(info.st_mode):
            actual = ['directory', mode]
            pending.extend(path.iterdir())
        elif stat.S_ISLNK(info.st_mode):
            actual = ['link', os.readlink(path)]
            links += 1
        elif stat.S_ISREG(info.st_mode):
            with _open(path) as (handle, opened):
                if not os.path.samestat(info, opened):
                    raise ValueError(f'Changed archive entry: {name}')
                digest = hashlib.file_digest(handle, 'sha256').hexdigest()
            actual = ['file', info.st_size, digest, info.st_mtime_ns, mode]
            count += 1
            size += info.st_size
        else:
            raise ValueError(f'Unsupported archive entry: {name}')
        after = path.lstat()
        if (actual != entries[name] or not os.path.samestat(info, after)
                or info.st_ctime_ns != after.st_ctime_ns):
            raise ValueError(f'Changed archive entry: {name}')
    if len(seen) != len(entries) or size != record['bytes']:
        raise ValueError(f'Incomplete archive: {root.name}')
    return count, size, links


def _volume(index: Path, local: Path) -> tuple[Path, str]:
    if sys.platform != 'darwin' or not index.is_relative_to('/Volumes') or len(index.parts) < 4:
        raise ValueError('Supply an index under a mounted macOS volume')
    mount = Path(*index.parts[:3])
    data = plistlib.loads(subprocess.check_output(['/usr/sbin/diskutil', 'info', '-plist', mount]))
    if (not os.path.ismount(mount) or data['MountPoint'] != str(mount)
            or not data['VolumeUUID'] or mount.stat().st_dev != index.stat().st_dev):
        raise ValueError('Archive volume is not mounted at its expected location')
    if local.stat().st_dev == mount.stat().st_dev:
        raise ValueError('Keep an independent local copy of the archive index')
    return mount, data['VolumeUUID']


def verify_index(local: Path, archive: Path) -> tuple[int, int, int, int]:
    """Check independent manifest copies, the volume and every original shortcut."""
    _plain_directory(local)
    _plain_directory(archive)
    mount, uuid = _volume(archive, local)
    device = mount.stat().st_dev
    names = {path.name for path in local.glob('*.json')}
    if (not names or names != {path.name for path in archive.glob('*.json')}
            or _manifest(local / 'README.md') != _manifest(archive / 'README.md')):
        raise ValueError('Expected independent matching local and external indexes')
    records = []
    destinations = set()
    for name in sorted(names):
        data = _manifest(local / name)
        if data != _manifest(archive / name):
            raise ValueError(f'Changed archive manifest: {name}')
        record = json.loads(data)
        root = Path(record['destination'])
        source = Path(record['source'])
        if (record['volume'] != uuid or not root.is_relative_to(mount) or root == mount
                or '..' in root.parts or root in destinations or not source.is_absolute()
                or not source.is_symlink() or os.readlink(source) != str(root)
                or root.lstat().st_dev != device):
            raise ValueError(f'Wrong volume, destination or original link: {name}')
        destinations.add(root)
        records.append((root, record))
    files = size = links = 0
    for root, record in records:
        n, total, symlinks = verify_tree(root, record)
        files += n
        size += total
        links += symlinks
    if _volume(archive, local) != (mount, uuid):
        raise ValueError('Archive volume changed during verification')
    return len(records), files, size, links


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('local', type=Path, help='Trusted local index directory or one JSON manifest')
    parser.add_argument('copy', type=Path, help='External index directory or one restored directory')
    args = parser.parse_args()
    local, copy = args.local.absolute(), args.copy.absolute()
    if local.is_file():
        _plain_directory(local.parent)
        files, size, links = verify_tree(copy, json.loads(_manifest(local)))
        folders = 1
    else:
        folders, files, size, links = verify_index(local, copy)
    scope = 'one directory' if folders == 1 else f'{folders} directories'
    print(f'Verified {scope}, {files} files, {size} bytes and {links} symbolic links.')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError) as error:
        sys.exit(f'Archive verification failed: {error}')
