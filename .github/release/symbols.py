"""Collect and verify release debug symbols outside the game installers.

Called at the end of `.github/release/pgo.py`: the shipping build carries line
tables (`-Cdebuginfo=1`), so Windows leaves a PDB beside the executable, macOS
leaves a dSYM bundle, and Linux embeds debug data that `objcopy` copies into a
separate `.debug` file before the shipped executable is stripped. Linux ARM64
has function names only (`has_line_tables`). The symbol files are uploaded as
separate workflow artifacts and never enter an installer.
"""

import argparse
import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
from pathlib import Path, PurePosixPath, PureWindowsPath


README_TEMPLATE = """VERA20K release symbols
=======================

This archive matches the pre-signing release build binary whose SHA-256 is:

  {program_sha256}

Platform code-signing steps can change the executable bytes after this file is
collected. Match symbols by their debug identifiers (PDB GUID/age, Mach-O UUID,
or ELF build-id), which signing preserves.

Build metadata
--------------
target: {target}
version: {version}
build: {build}
commit: {commit}
debug format: {debug_format}

Do not attach these files to public releases or issues: debug symbols can
contain source paths and internal names.

{symbolication}

Files
-----
{symbol_files}
"""


def debug_format(target):
    if 'windows' in target:
        return 'pdb'
    if 'apple-darwin' in target:
        return 'dsym'
    if 'linux' in target:
        return 'elf-dwarf'
    raise ValueError(f'no release symbol format for target {target}')


def has_line_tables(target):
    """Whether the final pass builds *target* with line tables.

    Linux ARM64 goes without: with them its 16 GB runner most likely ran out of
    memory (exit code 137, runs 53041918112 and 53120086894).
    """
    return target != 'aarch64-unknown-linux-gnu'


def sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest()


def _u32(data, offset, endian='<'):
    if offset < 0 or offset + 4 > len(data):
        raise ValueError('truncated 32-bit field')
    return struct.unpack_from(f'{endian}I', data, offset)[0]


def _u64(data, offset, endian='<'):
    if offset < 0 or offset + 8 > len(data):
        raise ValueError('truncated 64-bit field')
    return struct.unpack_from(f'{endian}Q', data, offset)[0]


def _read_at(handle, file_size, offset, length, label):
    if offset < 0 or length < 0 or offset + length > file_size:
        raise ValueError(f'{label} is truncated')
    handle.seek(offset)
    data = handle.read(length)
    if len(data) != length:
        raise ValueError(f'{label} is truncated')
    return data


def _pe_codeview(path):
    """Return the PE CodeView RSDS `(guid, age)` identity, if present."""
    path = Path(path)
    with path.open('rb') as handle:
        file_size = os.fstat(handle.fileno()).st_size
        if file_size < 0x40:
            raise ValueError(f'{path} is not a PE image')
        dos = _read_at(handle, file_size, 0, 0x40, f'{path} PE header')
        if dos[:2] != b'MZ':
            raise ValueError(f'{path} is not a PE image')
        pe_offset = _u32(dos, 0x3c)
        if pe_offset + 24 > file_size:
            raise ValueError(f'{path} has no PE header')
        pe = _read_at(handle, file_size, pe_offset, 24, f'{path} PE header')
        if pe[:4] != b'PE\0\0':
            raise ValueError(f'{path} has no PE header')
        number_sections = struct.unpack_from('<H', pe, 6)[0]
        optional_size = struct.unpack_from('<H', pe, 20)[0]
        optional = pe_offset + 24
        if optional + optional_size > file_size or optional_size < 96:
            raise ValueError(f'{path} has a truncated PE optional header')
        optional_data = _read_at(
            handle, file_size, optional, optional_size, f'{path} PE optional header'
        )
        magic = _u32(optional_data, 0) & 0xffff
        if magic == 0x10b:
            directory = 96
        elif magic == 0x20b:
            directory = 112
        else:
            raise ValueError(f'{path} has an unknown PE optional-header magic')
        debug_entry = directory + 6 * 8
        if debug_entry + 8 > optional_size:
            raise ValueError(f'{path} has no PE debug directory')
        debug_rva = _u32(optional_data, debug_entry)
        debug_size = _u32(optional_data, debug_entry + 4)

        section_table = optional + optional_size
        section_count = 0
        if section_table < file_size:
            section_count = min(number_sections, (file_size - section_table) // 40)
        section_data = _read_at(
            handle,
            file_size,
            section_table,
            section_count * 40,
            f'{path} PE section table',
        )

        def rva_to_file(rva):
            for index in range(section_count):
                section = index * 40
                virtual_size = _u32(section_data, section + 8)
                virtual_address = _u32(section_data, section + 12)
                raw_size = _u32(section_data, section + 16)
                raw_address = _u32(section_data, section + 20)
                span = max(virtual_size, raw_size)
                if virtual_address <= rva < virtual_address + span:
                    return raw_address + (rva - virtual_address)
            return None

        debug_offset = rva_to_file(debug_rva)
        if debug_offset is None:
            raise ValueError(f'{path} has an unmapped PE debug directory')
        end = min(debug_offset + debug_size, file_size)
        offset = debug_offset
        while offset + 28 <= end:
            entry = _read_at(handle, file_size, offset, 28, f'{path} PE debug entry')
            entry_type = _u32(entry, 12)
            payload_size = _u32(entry, 16)
            payload_offset = _u32(entry, 24)
            offset += 28
            if (
                entry_type != 2
                or payload_size < 24
                or payload_size > 64 * 1024
                or payload_offset + payload_size > file_size
            ):
                continue
            payload = _read_at(
                handle, file_size, payload_offset, payload_size, f'{path} PE CodeView record'
            )
            if payload[:4] == b'RSDS':
                return payload[4:20], _u32(payload, 20)
        raise ValueError(f'{path} has no CodeView RSDS record')


PDB_SIGNATURE = b'Microsoft C/C++ MSF 7.00\r\n\x1ADS\0\0\0'
MAX_PDB_FILE_BYTES = 512 * 1024 * 1024
MAX_PDB_DIRECTORY_BYTES = 64 * 1024 * 1024
MAX_PDB_DIRECTORY_PAGES = MAX_PDB_DIRECTORY_BYTES // 0x100
MAX_PDB_INFO_STREAM_BYTES = 64 * 1024
MAX_PDB_STREAMS = 1_000_000


def _pdb_stream(path, stream_number):
    path = Path(path)
    with path.open('rb') as handle:
        file_size = os.fstat(handle.fileno()).st_size
        if file_size > MAX_PDB_FILE_BYTES:
            raise ValueError(f'{path} exceeds the PDB size limit')
        if file_size < 56:
            raise ValueError(f'{path} is not an MSF 7.00 PDB')
        header = _read_at(handle, file_size, 0, 56, f'{path} PDB header')
        if not header.startswith(PDB_SIGNATURE):
            raise ValueError(f'{path} is not an MSF 7.00 PDB')
        page_size = _u32(header, 32)
        page_count = _u32(header, 40)
        directory_size = _u32(header, 44)
        block_map_page = _u32(header, 52)
        if page_size < 0x100 or page_size > 0x10000 or page_count == 0:
            raise ValueError(f'{path} has an invalid PDB page size')
        if directory_size > MAX_PDB_DIRECTORY_BYTES:
            raise ValueError(f'{path} PDB directory exceeds the size limit')
        if block_map_page >= page_count:
            raise ValueError(f'{path} has an invalid PDB block map')
        directory_pages = (directory_size + page_size - 1) // page_size
        if directory_pages > MAX_PDB_DIRECTORY_PAGES:
            raise ValueError(f'{path} PDB directory has too many pages')
        block_map_offset = block_map_page * page_size
        block_map_end = block_map_offset + directory_pages * 4
        if block_map_end > file_size:
            raise ValueError(f'{path} has a truncated PDB block map')
        block_map = _read_at(
            handle, file_size, block_map_offset, directory_pages * 4, f'{path} PDB block map'
        )
        directory = bytearray()
        for index in range(directory_pages):
            page = _u32(block_map, index * 4)
            if page >= page_count or (page + 1) * page_size > file_size:
                raise ValueError(f'{path} has an invalid PDB directory page')
            directory.extend(
                _read_at(
                    handle,
                    file_size,
                    page * page_size,
                    page_size,
                    f'{path} PDB directory page',
                )
            )
        directory = directory[:directory_size]
        if len(directory) < 4:
            raise ValueError(f'{path} has an empty PDB stream directory')
        stream_count = _u32(directory, 0)
        if stream_count > MAX_PDB_STREAMS:
            raise ValueError(f'{path} has too many PDB streams')
        sizes_offset = 4
        sizes_end = sizes_offset + stream_count * 4
        if sizes_end > len(directory) or stream_number < 0 or stream_number >= stream_count:
            raise ValueError(f'{path} has no requested PDB stream')
        cursor = sizes_end
        target_pages = None
        target_size = None
        for index in range(stream_count):
            size = _u32(directory, sizes_offset + index * 4)
            if size == 0xFFFFFFFF:
                continue
            if index == stream_number and size > MAX_PDB_INFO_STREAM_BYTES:
                raise ValueError(f'{path} requested PDB stream exceeds the size limit')
            count = (size + page_size - 1) // page_size
            end = cursor + count * 4
            if end > len(directory):
                raise ValueError(f'{path} has truncated PDB stream pages')
            if index == stream_number:
                pages = [_u32(directory, cursor + page * 4) for page in range(count)]
                if any(
                    page >= page_count or (page + 1) * page_size > file_size for page in pages
                ):
                    raise ValueError(f'{path} has an invalid PDB stream page')
                target_pages = pages
                target_size = size
            else:
                for page in range(count):
                    value = _u32(directory, cursor + page * 4)
                    if value >= page_count or (value + 1) * page_size > file_size:
                        raise ValueError(f'{path} has an invalid PDB stream page')
            cursor = end
        if target_pages is None or target_size is None:
            raise ValueError(f'{path} has an absent PDB stream')
        output = bytearray()
        for page in target_pages:
            output.extend(
                _read_at(
                    handle,
                    file_size,
                    page * page_size,
                    page_size,
                    f'{path} PDB stream page',
                )
            )
        return bytes(output[:target_size])


def _pdb_identity(path):
    stream = _pdb_stream(path, 1)
    if len(stream) < 28:
        raise ValueError(f'{path} has a truncated PDB info stream')
    return stream[12:28], _u32(stream, 8)


def _macho_uuids_in_slice(handle, file_size, base, size, depth=0):
    if depth > 2 or size < 4 or base < 0 or base + size > file_size:
        return set()
    magic = int.from_bytes(_read_at(handle, file_size, base, 4, 'Mach-O header'), 'big')
    if magic in (0xcafebabe, 0xcafebabf, 0xbebafeca, 0xbfbafeca):
        if size < 8:
            return set()
        endian = '>' if magic in (0xcafebabe, 0xcafebabf) else '<'
        is_64 = magic in (0xcafebabf, 0xbfbafeca)
        stride = 32 if is_64 else 20
        count = struct.unpack_from(f'{endian}I', _read_at(handle, file_size, base, 8, 'Mach-O fat header'), 4)[0]
        count = min(count, (size - 8) // stride)
        result = set()
        for index in range(count):
            arch = _read_at(
                handle, file_size, base + 8 + index * stride, stride, 'Mach-O fat arch'
            )
            offset_format = f'{endian}Q' if is_64 else f'{endian}I'
            slice_offset = struct.unpack_from(offset_format, arch, 8)[0]
            slice_size = struct.unpack_from(offset_format, arch, 16 if is_64 else 12)[0]
            if slice_offset + slice_size <= size:
                result.update(
                    _macho_uuids_in_slice(
                        handle, file_size, base + slice_offset, slice_size, depth + 1
                    )
                )
        return result
    if magic in (0xfeedface, 0xfeedfacf, 0xcefaedfe, 0xcffaedfe):
        endian = '>' if magic in (0xfeedface, 0xfeedfacf) else '<'
        is_64 = magic in (0xfeedfacf, 0xcffaedfe)
        header_size = 32 if is_64 else 28
        if size < header_size:
            return set()
        header = _read_at(handle, file_size, base, header_size, 'Mach-O header')
        commands = struct.unpack_from(f'{endian}I', header, 16)[0]
        commands_size = struct.unpack_from(f'{endian}I', header, 20)[0]
        region_size = min(commands_size, size - header_size)
        cursor = 0
        result = set()
        for _ in range(min(commands, 4096)):
            if cursor + 8 > region_size:
                break
            command_header = _read_at(
                handle, file_size, base + header_size + cursor, 8, 'Mach-O load command'
            )
            command, command_size = struct.unpack(f'{endian}II', command_header)
            if command_size < 8 or cursor + command_size > region_size:
                break
            if command == 0x1b and command_size >= 24:
                load_command = _read_at(
                    handle,
                    file_size,
                    base + header_size + cursor,
                    24,
                    'Mach-O LC_UUID command',
                )
                result.add(load_command[8:24])
            cursor += command_size
        return result
    return set()


def _macho_identity(path):
    path = Path(path)
    with path.open('rb') as handle:
        file_size = os.fstat(handle.fileno()).st_size
        uuids = _macho_uuids_in_slice(handle, file_size, 0, file_size)
    if not uuids:
        raise ValueError(f'{path} has no Mach-O LC_UUID')
    return uuids


def _elf_build_id(path):
    path = Path(path)
    with path.open('rb') as handle:
        file_size = os.fstat(handle.fileno()).st_size
        if file_size < 64:
            raise ValueError(f'{path} is not an ELF image')
        header = _read_at(handle, file_size, 0, 64, f'{path} ELF header')
        if header[:4] != b'\x7fELF':
            raise ValueError(f'{path} is not an ELF image')
        elf_class = header[4]
        endian = '<' if header[5] == 1 else '>' if header[5] == 2 else None
        if elf_class not in (1, 2) or endian is None:
            raise ValueError(f'{path} has an unsupported ELF header')
        if elf_class == 1:
            phoff, phentsize, phnum = _u32(header, 28, endian), struct.unpack_from(f'{endian}H', header, 42)[0], struct.unpack_from(f'{endian}H', header, 44)[0]
            ph_format = f'{endian}IIIIIIII'
        else:
            phoff, phentsize, phnum = _u64(header, 32, endian), struct.unpack_from(f'{endian}H', header, 54)[0], struct.unpack_from(f'{endian}H', header, 56)[0]
            ph_format = f'{endian}IIQQQQQQ'
        for index in range(phnum):
            offset = phoff + index * phentsize
            if offset + phentsize > file_size or struct.calcsize(ph_format) > phentsize:
                break
            entry = _read_at(handle, file_size, offset, phentsize, f'{path} ELF program header')
            values = struct.unpack_from(ph_format, entry, 0)
            if elf_class == 1:
                segment_type, segment_offset, _, _, segment_size, _, _, _ = values
            else:
                segment_type, _, segment_offset, _, _, segment_size, _, _ = values
            if (
                segment_type != 4
                or segment_size > 64 * 1024 * 1024
                or segment_offset + segment_size > file_size
            ):
                continue
            note = _read_at(
                handle, file_size, segment_offset, segment_size, f'{path} ELF note segment'
            )
            cursor = 0
            while cursor + 12 <= len(note):
                namesz, descsz, note_type = struct.unpack_from(f'{endian}III', note, cursor)
                cursor += 12
                name_end = cursor + namesz
                name_padded = (namesz + 3) & ~3
                desc_start = cursor + name_padded
                desc_end = desc_start + descsz
                desc_padded_end = desc_start + ((descsz + 3) & ~3)
                if desc_padded_end > len(note):
                    break
                name = note[cursor:name_end].rstrip(b'\0')
                if note_type == 3 and name == b'GNU':
                    return note[desc_start:desc_end]
                cursor = desc_padded_end
    raise ValueError(f'{path} has no GNU ELF build-id')


def _elf_section(path, name):
    """Return the contents of a section in a 64-bit little-endian ELF file.

    A section that is absent, or that `objcopy` left without contents, is empty.
    """
    path = Path(path)
    with path.open('rb') as handle:
        file_size = os.fstat(handle.fileno()).st_size
        header = _read_at(handle, file_size, 0, 64, f'{path} ELF header')
        if header[:6] != b'\x7fELF\x02\x01':
            raise ValueError(f'{path} is not a 64-bit little-endian ELF image')
        table = _u64(header, 40)
        entry_size, count, names_index = struct.unpack_from('<HHH', header, 58)

        def section(index):
            entry = _read_at(
                handle, file_size, table + index * entry_size, 64, f'{path} ELF section header'
            )
            name_offset, section_type = struct.unpack_from('<II', entry)
            offset, size = struct.unpack_from('<QQ', entry, 24)
            return name_offset, section_type, offset, size

        def contents(section_type, offset, size):
            if section_type == 8:  # SHT_NOBITS
                return b''
            return _read_at(handle, file_size, offset, size, f'{path} ELF section')

        names = contents(*section(names_index)[1:])
        wanted = name.encode() + b'\0'
        for index in range(count):
            name_offset, *location = section(index)
            if names.startswith(wanted, name_offset):
                return contents(*location)
    return b''


def _check_linux_line_tables(target, binary, debug):
    """Check that line tables are in the archive as expected, never in the game.

    The precompiled standard library brings line tables of its own. The game's
    are there only if `.debug_str`, which holds the names of the functions and
    crates they cover, also names a `vera20k` crate.
    """
    if _elf_section(binary, '.debug_line'):
        raise ValueError(f'{binary} still contains line tables')
    if has_line_tables(target) and not (
        _elf_section(debug, '.debug_line') and b'vera20k' in _elf_section(debug, '.debug_str')
    ):
        raise ValueError(f'{debug} has no line tables for the game')


def _identity_json(kind, identity):
    if kind == 'pdb':
        guid, age = identity
        return {'guid': guid.hex(), 'age': age}
    if kind == 'dsym':
        return {'uuid': sorted(value.hex() for value in identity)}
    return {'build_id': identity.hex()}


def _binary_identity(kind, path):
    if kind == 'pdb':
        return _pe_codeview(path)
    if kind == 'dsym':
        return _macho_identity(path)
    return _elf_build_id(path)


def _symbol_identity(kind, path):
    """Identity of an archived symbol file (the PDB itself, not its PE image)."""
    if kind == 'pdb':
        return _pdb_identity(path)
    return _binary_identity(kind, path)


def _safe_symbol_path(symbols_dir, value):
    if not isinstance(value, str) or not value:
        raise ValueError('symbol metadata file must be a non-empty relative path')
    if '\\' in value:
        raise ValueError(f'symbol metadata path uses a forbidden separator: {value}')
    relative = PurePosixPath(value)
    if relative.is_absolute() or any(part in ('', '.', '..') for part in relative.parts):
        raise ValueError(f'symbol metadata path is not safely relative: {value}')
    windows = PureWindowsPath(value)
    if windows.is_absolute() or windows.drive:
        raise ValueError(f'symbol metadata path is not safely relative: {value}')
    root = Path(symbols_dir).resolve()
    path = root.joinpath(*relative.parts)
    cursor = root
    for part in relative.parts:
        cursor = cursor / part
        if cursor.is_symlink():
            raise ValueError(f'symbol metadata path contains a symlink: {value}')
    resolved = path.resolve(strict=False)
    if os.path.commonpath((str(root), str(resolved))) != str(root):
        raise ValueError(f'symbol metadata path escapes the archive: {value}')
    return path


def _symbol_command(kind, symbol_path, binary_name, target):
    if kind == 'pdb':
        return (
            'Windows (llvm-symbolizer from the llvm-tools component):\n'
            f'  llvm-symbolizer --obj={binary_name} --pdb={symbol_path} 0xADDRESS\n'
            'WinDbg can instead load the same PDB next to vera20k.exe.'
        )
    if kind == 'dsym':
        arch = 'arm64' if 'aarch64' in target else 'x86_64'
        return (
            'macOS (atos; load_address is the module base address printed by the crash, or 0 for a non-PIE offset):\n'
            f'  atos -o {symbol_path} -arch {arch} -l LOAD_ADDRESS 0xADDRESS\n'
            'Check the UUID with: dwarfdump --uuid <vera20k> and dwarfdump --uuid '
            f'{symbol_path}'
        )
    commands = (
        'Linux (binutils / llvm-tools; subtract image_bias in signal.txt from rip on PIE builds):\n'
        f'  addr2line -e {symbol_path} -f -C 0xADDRESS\n'
        f'  llvm-symbolizer --obj={symbol_path} 0xADDRESS'
    )
    if not has_line_tables(target):
        commands += '\nThis build has no line tables, so these give function names only.'
    return commands


def _copy_dsym(source, destination):
    payload = source / 'Contents' / 'Resources' / 'DWARF'
    if not payload.is_dir() or not any(payload.iterdir()):
        raise FileNotFoundError(f'{source} has no DWARF payload')
    if destination.exists():
        shutil.rmtree(destination)
    shutil.copytree(source, destination)
    return destination


def collect_symbols(target, built_binary, shipped_binary, symbols_dir, metadata, *, run=subprocess.run):
    """Archive symbols for *built_binary* and strip *shipped_binary* if needed.

    Returns the metadata dictionary written to ``metadata.json``.
    """
    target = str(target)
    kind = debug_format(target)
    built_binary = Path(built_binary)
    shipped_binary = Path(shipped_binary)
    symbols_dir = Path(symbols_dir)
    symbols_dir.mkdir(parents=True, exist_ok=True)
    for old in ('vera20k.pdb', 'vera20k.dSYM', 'vera20k.debug', 'metadata.json', 'README.txt'):
        stale = symbols_dir / old
        if stale.is_dir():
            shutil.rmtree(stale)
        elif stale.exists():
            stale.unlink()

    symbols = []
    if kind == 'pdb':
        binary_identity = _binary_identity(kind, built_binary)
        pdb = built_binary.with_suffix('.pdb')
        if not pdb.is_file() or pdb.stat().st_size == 0:
            raise FileNotFoundError(f'{pdb} was not produced by the shipping build')
        pdb_identity = _pdb_identity(pdb)
        if pdb_identity != binary_identity:
            raise ValueError(f'{pdb} CodeView identity does not match {built_binary}')
        destination = symbols_dir / 'vera20k.pdb'
        shutil.copy2(pdb, destination)
        symbols.append({
            'kind': kind,
            'file': destination.name,
            'sha256': sha256_file(destination),
            'identity': _identity_json(kind, binary_identity),
        })
        symbol_path = destination.name
    elif kind == 'dsym':
        binary_identity = _binary_identity(kind, built_binary)
        dsym = Path(str(built_binary) + '.dSYM')
        if not dsym.is_dir():
            raise FileNotFoundError(f'{dsym} was not produced by the shipping build')
        destination = symbols_dir / dsym.name
        _copy_dsym(dsym, destination)
        payload = destination / 'Contents' / 'Resources' / 'DWARF' / destination.name[:-5]
        if not payload.is_file():
            # The bundle is named after the binary (`vera20k.dSYM`), but keep
            # the fallback for differently named products.
            payload_candidates = list((destination / 'Contents' / 'Resources' / 'DWARF').iterdir())
            payload = payload_candidates[0]
        symbol_identity = _binary_identity(kind, payload)
        if not binary_identity.intersection(symbol_identity):
            raise ValueError(f'{payload} Mach-O UUID does not match {built_binary}')
        symbols.append({
            'kind': kind,
            'file': payload.relative_to(symbols_dir).as_posix(),
            'sha256': sha256_file(payload),
            'identity': _identity_json(kind, binary_identity.intersection(symbol_identity)),
        })
        # Signing covers the shipped executable; remove debug data first. The
        # Mach-O UUID stays unchanged, so the dSYM still matches the signed app.
        run(['strip', '-S', str(shipped_binary)], check=True)
        symbol_path = f'{destination.name}/Contents/Resources/DWARF/{payload.name}'
    else:
        binary_identity = _binary_identity(kind, shipped_binary)
        debug = symbols_dir / 'vera20k.debug'
        run(['objcopy', '--only-keep-debug', str(shipped_binary), str(debug)], check=True)
        run(['strip', '--strip-debug', str(shipped_binary)], check=True)
        if not debug.is_file() or debug.stat().st_size == 0:
            raise RuntimeError(f'objcopy did not write {debug}')
        debug_identity = _binary_identity(kind, debug)
        if debug_identity != binary_identity:
            raise ValueError(f'{debug} ELF build-id does not match {shipped_binary}')
        symbols.append({
            'kind': kind,
            'file': debug.name,
            'sha256': sha256_file(debug),
            'identity': _identity_json(kind, binary_identity),
        })
        symbol_path = debug.name

    program_sha = sha256_file(shipped_binary)
    result = {
        'target': target,
        'debug_format': kind,
        'program': shipped_binary.name,
        'program_sha256': program_sha,
        'version': str(metadata.get('version', 'unknown')),
        'build': str(metadata.get('build', 'unknown')),
        'commit': str(metadata.get('commit', 'unknown')),
        'symbols': symbols,
    }
    (symbols_dir / 'metadata.json').write_text(json.dumps(result, indent=2) + '\n', encoding='utf-8')
    symbol_files = '\n'.join(
        f'  {entry["file"]}  sha256={entry["sha256"]}' for entry in symbols
    )
    (symbols_dir / 'README.txt').write_text(
        README_TEMPLATE.format(
            program_sha256=program_sha,
            target=target,
            version=result['version'],
            build=result['build'],
            commit=result['commit'],
            debug_format=kind,
            symbolication=_symbol_command(kind, symbol_path, shipped_binary.name, target),
            symbol_files=symbol_files,
        ),
        encoding='utf-8',
    )
    return result


def verify_symbols(target, binary, symbols_dir):
    """Check that a release binary has matching, non-empty archived symbols."""
    target = str(target)
    kind = debug_format(target)
    binary = Path(binary)
    symbols_dir = Path(symbols_dir)
    metadata_path = symbols_dir / 'metadata.json'
    if not metadata_path.is_file():
        raise FileNotFoundError(f'{metadata_path} is missing')
    metadata = json.loads(metadata_path.read_text(encoding='utf-8'))
    if metadata.get('target') != target:
        raise ValueError(f'{metadata_path} is for {metadata.get("target")}, not {target}')
    if metadata.get('debug_format') != kind:
        raise ValueError(f'{metadata_path} has the wrong debug format')
    actual_program_sha = sha256_file(binary)
    if metadata.get('program_sha256') != actual_program_sha:
        raise ValueError(
            f'program SHA-256 {actual_program_sha} does not match archived symbols '
            f'{metadata.get("program_sha256")}'
        )
    symbols = metadata.get('symbols')
    if not isinstance(symbols, list) or not symbols:
        raise ValueError(f'{metadata_path} lists no symbols')
    binary_identity = _binary_identity(kind, binary)
    for entry in symbols:
        if not isinstance(entry, dict):
            raise ValueError(f'{metadata_path} contains a malformed symbol entry')
        path = _safe_symbol_path(symbols_dir, entry.get('file'))
        if not path.is_file() or path.stat().st_size == 0:
            raise FileNotFoundError(f'{path} is missing or empty')
        if sha256_file(path) != entry.get('sha256'):
            raise ValueError(f'{path} does not match its metadata SHA-256')
        if entry.get('kind') != kind:
            raise ValueError(f'{path} has the wrong symbol kind')
        symbol_identity = _symbol_identity(kind, path)
        if kind == 'dsym':
            matching = binary_identity.intersection(symbol_identity)
            if not matching:
                raise ValueError(f'{path} Mach-O UUID does not match {binary}')
            actual_identity = _identity_json(kind, matching)
        else:
            if symbol_identity != binary_identity:
                label = 'CodeView identity' if kind == 'pdb' else 'ELF build-id'
                raise ValueError(f'{path} {label} does not match {binary}')
            actual_identity = _identity_json(kind, binary_identity)
        if entry.get('identity') != actual_identity:
            raise ValueError(f'{path} native debug identity does not match its metadata')
        if kind == 'elf-dwarf':
            _check_linux_line_tables(target, binary, path)
    return metadata


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    verify = commands.add_parser('verify', help='verify a collected symbol archive')
    verify.add_argument('--target', required=True)
    verify.add_argument('--binary', required=True)
    verify.add_argument('--symbols', required=True)
    collect = commands.add_parser('collect', help='collect symbols for a local build')
    collect.add_argument('--target', required=True)
    collect.add_argument('--built-binary', required=True)
    collect.add_argument('--shipped-binary', required=True)
    collect.add_argument('--symbols', required=True)
    collect.add_argument('--version', default='unknown')
    collect.add_argument('--build', default='unknown')
    collect.add_argument('--commit', default='unknown')
    args = parser.parse_args(argv)
    if args.command == 'verify':
        verify_symbols(args.target, args.binary, args.symbols)
        print(f'verified {args.symbols}')
    else:
        result = collect_symbols(
            args.target,
            args.built_binary,
            args.shipped_binary,
            args.symbols,
            {'version': args.version, 'build': args.build, 'commit': args.commit},
        )
        print(json.dumps(result, indent=2))


if __name__ == '__main__':
    main()
