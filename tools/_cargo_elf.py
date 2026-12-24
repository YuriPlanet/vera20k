"""Section names of an ELF file, for Cargo cache retention.

A program or library without debug information names no compiler object. Its
section table says so without GNU readelf, which macOS lacks: one such Linux or
Android file otherwise stops every cleanup on a Mac.

ELF header, section header and string table layouts:
https://refspecs.linuxfoundation.org/elf/gabi4+/contents.html
"""
from pathlib import Path
import struct


def section_names(binary: Path) -> set[bytes]:
    """Every section's name. A file without a plain section table is refused."""
    with binary.open('rb') as source:
        length = source.seek(0, 2)

        def read(offset: int, size: int) -> bytes:
            if size <= 0 or offset <= 0 or offset > length or size > length - offset:
                raise ValueError('Unsupported ELF: malformed extent')
            source.seek(offset)
            return source.read(size)

        source.seek(0)
        header = source.read(64)
        if len(header) < 52 or header[:4] != b'\x7fELF' or header[4] not in (1, 2) or header[5] not in (1, 2):
            raise ValueError('Unsupported ELF: invalid header')
        wide, order = header[4] == 2, '<' if header[5] == 1 else '>'
        if wide and len(header) < 64:
            raise ValueError('Unsupported ELF: truncated header')
        table, = struct.unpack_from(order + ('Q' if wide else 'I'), header, 40 if wide else 32)
        size, count, names = struct.unpack_from(order + 'HHH', header, 58 if wide else 46)
        # A count or index of zero or from 0xff00 up is stored elsewhere.
        if size != (64 if wide else 40) or not 0 < names < count < 0xff00:
            raise ValueError('Unsupported ELF: unknown section table')
        sections = read(table, size * count)
        entry = struct.Struct(order + ('IIQQQQ' if wide else 'IIIIII'))
        offsets = [entry.unpack_from(sections, at * size) for at in range(count)]
        if offsets[names][1] != 3:  # SHT_STRTAB
            raise ValueError('Unsupported ELF: missing section names')
        strings = read(offsets[names][4], offsets[names][5])
    found = set()
    for name, *_ in offsets:
        end = strings.find(b'\0', name)
        if name >= len(strings) or end < 0:
            raise ValueError('Unsupported ELF: malformed section name')
        found.add(strings[name:end])
    return found


def may_hold_debug_information(binary: Path) -> bool:
    """False only where the section table clearly lists no debug section."""
    try:
        names = section_names(binary)
    except ValueError:
        return True
    return any(b'debug' in name or name.startswith((b'.stab', b'.gdb_index')) for name in names)
