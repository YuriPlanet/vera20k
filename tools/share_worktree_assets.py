"""Share large, unchanged tracked data files when creating a linked checkout on APFS.

Run from a trusted copy, never the branch being checked out. No hard links, source
files, Cargo outputs, or ignored data. This is a one-time checkout optimization,
not a background editor of existing worktrees.
"""
from __future__ import annotations

import argparse
import ctypes
import hashlib
import os
from pathlib import Path
import stat
import struct
import subprocess
import sys
import uuid

# macOS sys/attr.h, sys/clonefile.h, copyfile.h and sys/stdio.h.
CLONE_ID = struct.pack('=HH5I', 5, 0, 0, 0, 0, 0, 0x100)
FSOPT_ATTR_CMN_EXTENDED = 0x20
CLONE_NOFOLLOW_ANY = 8 | 1
COPYFILE_METADATA_NOFOLLOW = 7 | (3 << 18)
RENAME_SWAP_NOFOLLOW_ANY = 2 | 0x10
LIBC = ctypes.CDLL(None, use_errno=True) if sys.platform == 'darwin' else None


def _check(result):
    if result:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def _clone_id(path):
    # The length field is followed by a 4-byte aligned uint64_t.
    buf = ctypes.create_string_buffer(12)
    _check(LIBC.getattrlist(os.fsencode(path), CLONE_ID, buf, len(buf), FSOPT_ATTR_CMN_EXTENDED))
    size, value = struct.unpack('=IQ', buf.raw)
    if size != len(buf) or not value:
        raise ValueError('Missing APFS clone identity')
    return value


def _metadata(info):
    return (info.st_mode, info.st_uid, info.st_gid, info.st_flags, info.st_mtime_ns, info.st_size)


def _identity(info):
    return (info.st_dev, info.st_ino, info.st_nlink, _metadata(info))


def _matches(path, oid):
    data = path.read_bytes()
    digest = hashlib.new('sha1' if len(oid) == 40 else 'sha256', f'blob {len(data)}\0'.encode())
    digest.update(data)
    return digest.hexdigest() == oid


def share_file(source: Path, target: Path, oid: str, size: int, *, apply: bool) -> int:
    """Return logical bytes eligible/shared. An unexpected swap preserves both files."""
    try:
        before = target.lstat()
        donor = source.lstat()
    except FileNotFoundError:
        return 0
    if (before.st_dev != donor.st_dev or any(
            info.st_size != size or info.st_nlink != 1 or info.st_flags or
            info.st_mode != (stat.S_IFREG | 0o644) or info.st_uid != os.getuid()
            for info in (before, donor)) or source.resolve() != source or target.resolve() != target):
        return 0
    if _clone_id(source) == _clone_id(target) or not _matches(target, oid):
        return 0
    if not apply:
        return size if _matches(source, oid) else 0
    stage = target.with_name('.asset-clone-' + uuid.uuid4().hex)
    tmp, old = os.fsencode(stage), os.fsencode(target)
    _check(LIBC.clonefile(os.fsencode(source), tmp, CLONE_NOFOLLOW_ANY))
    swapped = False
    try:
        # Keep the new checkout's timestamps, permissions, ACL and extended attributes.
        if not stat.S_ISREG(stage.lstat().st_mode) or not _matches(stage, oid):
            return 0
        _check(LIBC.copyfile(old, tmp, None, COPYFILE_METADATA_NOFOLLOW))
        current = target.lstat()
        if (_identity(current) != _identity(before) or current.st_ctime_ns != before.st_ctime_ns
                or _metadata(stage.lstat()) != _metadata(before)):
            return 0
        _check(LIBC.renamex_np(tmp, old, RENAME_SWAP_NOFOLLOW_ANY))
        swapped = True
        if _identity(stage.lstat()) != _identity(before) or not _matches(stage, oid):
            raise RuntimeError(f'Concurrent modification of {target}, previous file preserved at {stage}')
        stage.unlink()
        return size
    finally:
        if not swapped:
            stage.unlink(missing_ok=True)


def assets(root: Path):
    tree = subprocess.check_output(['git', '-C', root, 'ls-tree', '-rlz', 'HEAD', '--',
                                    'tools', 'integrations/launcher/public', 'src/render/fonts', 'docs'])
    for item in tree.split(b'\0'):
        if not item:
            continue
        meta, name = item.split(b'\t', 1)
        mode, _, oid, size = meta.split()
        path = Path(os.fsdecode(name))
        if (mode == b'100644' and 65536 <= int(size) <= 64 * 1024**2
                and path.suffix in {'.json', '.sav', '.gz', '.otf', '.ttf', '.png', '.mp3', '.webp'}
                and not path.is_absolute() and '..' not in path.parts):
            yield path, oid.decode(), int(size)


def share(root: Path, *, apply: bool) -> tuple[int, int]:
    if LIBC is None:
        raise ValueError('Requires macOS with APFS')
    git = ['git', '-C', root, '--no-optional-locks']
    primary = Path(subprocess.check_output([*git, 'rev-parse', '--path-format=absolute',
                                            '--git-common-dir'], text=True).strip()).parent
    if root == primary or not (root / '.git').is_file() or primary.stat().st_dev != root.stat().st_dev:
        raise ValueError('Expected a linked checkout on the primary volume')
    if apply and subprocess.check_output([*git, 'status', '--porcelain', '-z']):
        raise ValueError('Checkout is not clean')
    count = total = 0
    for name, oid, size in assets(root):
        shared = share_file(primary / name, root / name, oid, size, apply=apply)
        count += bool(shared)
        total += shared
    return count, total


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--apply', action='store_true', help='Only in a new or confirmed idle checkout')
    parser.add_argument('checkout', nargs='?', default='.')
    args = parser.parse_args()
    count, size = share(Path(args.checkout).resolve(), apply=args.apply)
    if count or not args.apply:
        print(f'APFS: {count} assets ({size / 1e6:.1f} MB) {"shared" if args.apply else "eligible"}')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        sys.exit(f'Worktree sharing skipped: {error}')
