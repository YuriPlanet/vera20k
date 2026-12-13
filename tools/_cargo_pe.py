"""Conservative PE debug-closure admission for Cargo cache retention.

A standalone LLD build ID can occupy the debug directory. Embedded
DWARF still needs the shared streamed split-DWARF check. CodeView/PDB (including
FASTLINK), legacy DBG and unknown debug formats remain blocked: a PDB pathname
alone does not establish that its original compiler objects are disposable.

PE32/PE32+ headers, COFF strings and image debug directory layouts:
https://learn.microsoft.com/en-us/windows/win32/debug/pe-format
"""
import mmap
from pathlib import Path
import re
import struct


def _range(offset: int, size: int, limit: int, what: str):
    if offset < 0 or size < 0 or offset > limit or size > limit - offset:
        raise ValueError(f'Unsupported PE: malformed {what} extent')


def dwarf_sections(binary: Path) -> dict[bytes, int]:
    """Validate the image and return the extents of its DWARF unit sections.

    An empty result proves no declared debug closure, never just an MZ prefix.
    This parser does not load other files or follow embedded paths.
    """
    with binary.open('rb') as source:
        if source.seek(0, 2) < 64:
            raise ValueError('Unsupported PE: truncated DOS header')
        with mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ) as data:
            return _image(data)


def _anonymous_build_id(data, section, directory, timestamp):
    # LLD MinGW stores an RSDS identifier with an empty filename in .buildid.
    # Require the entire fixed record, both address mappings, and zero padding.
    # https://github.com/llvm/llvm-project/blob/main/lld/COFF/Writer.cpp
    rva, offset, virtual, size = section
    if directory != (rva, 28) or virtual != 53 or size != 512:
        return False
    entry = struct.unpack_from('<IIHHIIII', data, offset)
    return (entry == (0, timestamp, 0, 0, 2, 25, rva + 28, offset + 28)
            and data[offset + 28:offset + 32] == b'RSDS'
            and any(data[offset + 32:offset + 48])
            and data[offset + 48:offset + 52] == b'\x01\0\0\0'
            and not any(data[offset + 52:offset + size]))


def _image(data) -> dict[bytes, int]:
    if data[:2] != b'MZ':
        raise ValueError('Unsupported PE: missing DOS signature')
    pe, = struct.unpack_from('<I', data, 0x3c)
    _range(pe, 24, len(data), 'PE header')
    if pe < 64 or data[pe:pe + 4] != b'PE\0\0':
        raise ValueError('Unsupported PE: invalid image signature')
    machine, count, timestamp, symbols, symbol_count, optional_size, flags = struct.unpack_from('<HHIIIHH', data, pe + 4)
    if not flags & 2 or not 1 <= count <= 96:
        raise ValueError('Unsupported PE: non-executable or invalid section count')
    optional = pe + 24
    _range(optional, optional_size, len(data), 'optional header')
    if optional_size < 2:
        raise ValueError('Unsupported PE: missing optional header')
    magic, = struct.unpack_from('<H', data, optional)
    fixed = {0x10b: 96, 0x20b: 112}.get(magic)
    if fixed is None or optional_size < fixed:
        raise ValueError('Unsupported PE optional header format')
    directories, = struct.unpack_from('<I', data, optional + fixed - 4)
    if directories > (optional_size - fixed) // 8:
        raise ValueError('Unsupported PE: truncated data directories')
    headers, = struct.unpack_from('<I', data, optional + 60)
    sections = optional + optional_size
    _range(sections, count * 40, len(data), 'section table')
    if not sections + count * 40 <= headers <= len(data):
        raise ValueError('Unsupported PE: invalid image header size')

    # GNU PE long section names use /decimal offsets into the COFF string table.
    strings = None
    strings_end = 0
    if symbols:
        _range(symbols, symbol_count * 18 + 4, len(data), 'COFF symbol table')
        strings = symbols + symbol_count * 18
        string_size, = struct.unpack_from('<I', data, strings)
        if string_size < 4:
            raise ValueError('Unsupported PE: invalid COFF string table size')
        _range(strings, string_size, len(data), 'COFF string table')
        strings_end = strings + string_size
    elif symbol_count:
        raise ValueError('Unsupported PE: missing COFF symbol table')

    raw_ranges, virtual_ranges = [], []
    dwarf = {}
    build_id = None
    for index in range(count):
        section = sections + index * 40
        name, virtual_size, rva, size, offset = struct.unpack_from('<8sIIII', data, section)
        name = name.rstrip(b'\0')
        if name.startswith(b'/'):
            digits = name[1:]
            if not digits.isdigit() or strings is None:
                raise ValueError('Unsupported PE: unresolved long section name')
            start = strings + int(digits)
            if not strings + 4 <= start < strings_end:
                raise ValueError('Unsupported PE: invalid section-name string offset')
            end = data.find(b'\0', start, strings_end)
            if end < 0:
                raise ValueError('Unsupported PE: unterminated long section name')
            name = data[start:end]
        if not name or any(byte < 33 or byte > 126 for byte in name):
            raise ValueError('Unsupported PE: invalid section name')
        if name == b'.debug' or name.startswith((b'.gnu_debug', b'.debug_sup', b'.debug_cu_index',
                            b'.debug_tu_index', b'.zdebug_', b'.stab', b'.debug$')):
            raise ValueError('Unsupported external/compressed/legacy PE debug closure')
        if name.endswith(b'.dwo'):
            raise ValueError('Unsupported split-DWARF PE debug closure')
        if name == b'.buildid':
            if build_id is not None:
                raise ValueError('Unsupported PE: multiple build IDs')
            build_id = (rva, offset, virtual_size, size)
        if name in (b'.debug_info', b'.debug_types', b'.debug_abbrev'):
            if not 0 < virtual_size <= size or name in dwarf:
                raise ValueError('Unsupported PE: ambiguous DWARF extent')
            dwarf[name] = virtual_size
        if size:
            _range(offset, size, len(data), 'section data')
            if offset < headers:
                raise ValueError('Unsupported PE: section overlaps image headers')
            raw_ranges.append((offset, offset + size))
        span = max(virtual_size, size)
        if span:
            if rva < headers or rva + span > 0x100000000:
                raise ValueError('Unsupported PE: invalid section virtual extent')
            virtual_ranges.append((rva, rva + span))
    for ranges in (raw_ranges, virtual_ranges):
        ordered = sorted(ranges)
        if any(a[1] > b[0] for a, b in zip(ordered, ordered[1:])):
            raise ValueError('Unsupported PE: overlapping image sections')
    if symbols and (symbols < headers or any(symbols < end and strings_end > start
                                             for start, end in raw_ranges)):
        raise ValueError('Unsupported PE: COFF table overlaps image data')

    if directories > 6:
        debug_rva, debug_size = struct.unpack_from('<II', data, optional + fixed + 6 * 8)
        if debug_rva or debug_size:
            if not (machine == 0x8664 and magic == 0x20b and not flags & 0x200
                    and build_id and b'.debug_abbrev' in dwarf and b'.debug_info' in dwarf
                    and _anonymous_build_id(data, build_id, (debug_rva, debug_size), timestamp)):
                raise ValueError('Unsupported PE debug directory closure (PDB/DBG/unknown format)')
    # GNU ld also sets IMAGE_FILE_DEBUG_STRIPPED on ordinary no-debug images.
    # The bit alone is not a DBG reference. Microsoft's locator requires a
    # CodeView/MISC directory entry to find debug information in this image:
    # https://github.com/microsoft/microsoft-pdb/blob/master/PDB/dbi/locator.cpp
    dwarf.pop(b'.debug_abbrev', None)
    return dwarf


def check_llvm_dwarf(lines, sections):
    """Require complete ordinary compilation units from Apple LLVM's local dump.

    Read the abbreviation tables for *all* attributes and forms, including
    children. Dump only the roots to prove exact unit coverage without formatting
    millions of child values. Neither --dwo nor a symbol lookup is requested.
    https://llvm.org/docs/CommandGuide/llvm-dwarfdump.html
    """
    header = re.compile(r'0x([0-9a-f]+): Compile Unit: length = 0x([0-9a-f]+), format = DWARF32, '
                        r'version = 0x000[234], abbr_offset = 0x[0-9a-f]+, addr_size = 0x0[48] '
                        r'\(next unit at 0x([0-9a-f]+)\)')
    root = re.compile(r'0x([0-9a-f]+): DW_TAG_compile_unit')
    external = re.compile(r'DW_AT_(?:GNU_)?dwo_|DW_UT_(?:skeleton|split_)|DW_TAG_skeleton_unit|'
                          r'DW_FORM_(?:indirect|(?:strp|ref)_sup|GNU_(?:ref|strp)_alt)')
    headings = iter(('.debug_abbrev contents:', '.debug_info contents:', '.debug_types contents:'))
    section = None
    abbreviation = False
    end = 0
    expected_root = None
    for line in lines:
        text = line.strip()
        if external.search(text):
            raise ValueError('Unsupported split-DWARF or supplementary debug dependency')
        if text.endswith(' contents:'):
            if text != next(headings, None):
                raise ValueError('Unexpected PE DWARF section')
            section = text.split()[0]
        elif section == '.debug_abbrev':
            abbreviation |= text.startswith('DW_AT_') and 'DW_FORM_' in text
        elif text.startswith('0x'):
            unit = header.fullmatch(text)
            tag = root.fullmatch(text)
            if section == '.debug_info' and unit and expected_root is None:
                start, size, after = (int(value, 16) for value in unit.groups())
                if start != end or size < 8 or after != start + size + 4:
                    raise ValueError('Invalid PE DWARF unit extent')
                expected_root = start + 11
                end = after
            elif section == '.debug_info' and tag and int(tag[1], 16) == expected_root:
                expected_root = None
            else:
                raise ValueError('Unsupported PE DWARF unit')
    if (section != '.debug_types' or not abbreviation or expected_root is not None
            or not end or sections != {b'.debug_info': end}):
        raise ValueError('Incomplete PE DWARF inspection')
