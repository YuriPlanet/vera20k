import runpy
import json
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


SYMBOLS = runpy.run_path(
    str(Path(__file__).resolve().parents[2] / '.github/release/symbols.py')
)
collect_symbols = SYMBOLS['collect_symbols']
verify_symbols = SYMBOLS['verify_symbols']
sha256_file = SYMBOLS['sha256_file']
MODULE_GLOBALS = collect_symbols.__globals__


def pe_with_codeview(guid, age=7):
    pe = bytearray(0x400)
    pe[:2] = b'MZ'
    struct.pack_into('<I', pe, 0x3C, 0x80)
    pe[0x80:0x84] = b'PE\0\0'
    struct.pack_into('<H', pe, 0x86, 1)
    struct.pack_into('<H', pe, 0x94, 0xE0)
    optional = 0x98
    struct.pack_into('<H', pe, optional, 0x20B)
    debug_directory = optional + 112 + 6 * 8
    struct.pack_into('<II', pe, debug_directory, 0x200, 28)
    section = optional + 0xE0
    struct.pack_into('<IIII', pe, section + 8, 0x100, 0x200, 0x100, 0x200)
    struct.pack_into('<IIIIIII', pe, 0x200, 0, 0, 0, 2, 24, 0x220, 0x220)
    pe[0x220:0x224] = b'RSDS'
    pe[0x224:0x234] = guid
    struct.pack_into('<I', pe, 0x234, age)
    return bytes(pe)


def pdb_with_identity(guid, age=7):
    page_size = 0x400
    pdb = bytearray(page_size * 4)
    pdb[:len(SYMBOLS['PDB_SIGNATURE'])] = SYMBOLS['PDB_SIGNATURE']
    struct.pack_into('<IIIIII', pdb, 32, page_size, 0, 4, 16, 0, 1)
    struct.pack_into('<I', pdb, page_size + 0, 2)
    struct.pack_into('<I', pdb, page_size * 2, 2)
    struct.pack_into('<II', pdb, page_size * 2 + 4, 0xFFFFFFFF, 28)
    struct.pack_into('<I', pdb, page_size * 2 + 12, 3)
    struct.pack_into('<III', pdb, page_size * 3, 0, 0, age)
    pdb[page_size * 3 + 12:page_size * 3 + 28] = guid
    return bytes(pdb)


def elf_with_sections(sections):
    """Build an ELF file. `None` is a section whose contents objcopy left out."""
    sections = {'': b'', **sections, '.shstrtab': b''}
    names = b''.join(name.encode() + b'\0' for name in sections)
    sections['.shstrtab'] = names
    body, headers = b'', b''
    for name, data in sections.items():
        name_offset = names.index(name.encode() + b'\0')
        section_type, size = (8, 0x1000) if data is None else (1, len(data))
        headers += struct.pack(
            '<IIQQQQIIQQ', name_offset, section_type, 0, 0, 64 + len(body), size, 0, 0, 1, 0
        )
        body += data or b''
    header = b'\x7fELF\x02\x01\x01'.ljust(16, b'\0') + struct.pack(
        '<HHIQQQIHHHHHH', 2, 62, 1, 0, 0, 64 + len(body), 0, 64, 0, 0, 64, len(sections), len(sections) - 1
    )
    return header + body + headers


STRIPPED_GAME = elf_with_sections({'.text': b'code', '.symtab': b'names'})
# Line tables name sources by folder (`src/sim/...`), functions by crate.
GAME_DEBUG = elf_with_sections({
    '.text': None,
    '.debug_line': b'src/sim/runtime_crate\0lib.rs\0',
    '.debug_str': b'_RNvCs1_19vera20k_sim_runtime4tick\0',
})


class SymbolArchiveTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.meta = {'version': '0.5.2', 'build': '20261224-120000', 'commit': 'a678327'}

    def tearDown(self):
        self.temp.cleanup()

    def test_native_debug_identity_parsers(self):
        guid = bytes(range(16))
        age = 7
        pe = bytearray(0x400)
        pe[:2] = b'MZ'
        struct.pack_into('<I', pe, 0x3C, 0x80)
        pe[0x80:0x84] = b'PE\0\0'
        struct.pack_into('<H', pe, 0x86, 1)
        struct.pack_into('<H', pe, 0x94, 0xE0)
        optional = 0x98
        struct.pack_into('<H', pe, optional, 0x20B)
        debug_directory = optional + 112 + 6 * 8
        struct.pack_into('<II', pe, debug_directory, 0x200, 28)
        section = optional + 0xE0
        struct.pack_into('<IIII', pe, section + 8, 0x100, 0x200, 0x100, 0x200)
        struct.pack_into('<IIIIIII', pe, 0x200, 0, 0, 0, 2, 24, 0x220, 0x220)
        pe[0x220:0x224] = b'RSDS'
        pe[0x224:0x234] = guid
        struct.pack_into('<I', pe, 0x234, age)
        pe_path = self.root / 'identity.exe'
        pe_path.write_bytes(pe)
        self.assertEqual(SYMBOLS['_pe_codeview'](pe_path), (guid, age))

        page_size = 0x400
        pdb = bytearray(page_size * 4)
        pdb[:len(SYMBOLS['PDB_SIGNATURE'])] = SYMBOLS['PDB_SIGNATURE']
        struct.pack_into('<IIIIII', pdb, 32, page_size, 0, 4, 16, 0, 1)
        struct.pack_into('<I', pdb, page_size + 0, 2)
        struct.pack_into('<I', pdb, page_size * 2, 2)
        struct.pack_into('<II', pdb, page_size * 2 + 4, 0xFFFFFFFF, 28)
        struct.pack_into('<I', pdb, page_size * 2 + 12, 3)
        struct.pack_into('<III', pdb, page_size * 3, 0, 0, age)
        pdb[page_size * 3 + 12:page_size * 3 + 28] = guid
        pdb_path = self.root / 'identity.pdb'
        pdb_path.write_bytes(pdb)
        self.assertEqual(SYMBOLS['_pdb_identity'](pdb_path), (guid, age))

        uuid = bytes(reversed(range(16)))
        macho = bytearray(56)
        struct.pack_into('<IiiIIII', macho, 0, 0xfeedfacf, 0, 0, 0, 1, 24, 0)
        struct.pack_into('<II', macho, 32, 0x1B, 24)
        macho[40:56] = uuid
        macho_path = self.root / 'identity.macho'
        macho_path.write_bytes(macho)
        self.assertEqual(SYMBOLS['_macho_identity'](macho_path), {uuid})
        fat = bytearray(0x100 + len(macho))
        fat[:4] = b'\xca\xfe\xba\xbe'
        struct.pack_into('>II', fat, 4, 1, 0)
        struct.pack_into('>IIIII', fat, 8, 0, 0, 0x100, len(macho), 0)
        fat[0x100:] = macho
        fat_path = self.root / 'identity-fat.macho'
        fat_path.write_bytes(fat)
        self.assertEqual(SYMBOLS['_macho_identity'](fat_path), {uuid})

        build_id = bytes(range(16, 32))
        note = struct.pack('<III', 4, len(build_id), 3) + b'GNU\0' + build_id
        elf = bytearray(0x100 + len(note))
        ident = bytearray(16)
        ident[:4] = b'\x7fELF'
        ident[4:6] = bytes([2, 1])
        elf[:16] = ident
        struct.pack_into('<HHIQQQIHHHHHH', elf, 16, 2, 62, 1, 0, 64, 0, 0, 64, 56, 1, 0, 0, 0)
        struct.pack_into('<IIQQQQQQ', elf, 64, 4, 0, 0x100, 0, 0, len(note), len(note), 4)
        elf[0x100:] = note
        elf_path = self.root / 'identity.elf'
        elf_path.write_bytes(elf)
        self.assertEqual(SYMBOLS['_elf_build_id'](elf_path), build_id)

    def test_windows_copies_pdb_and_verification_checks_program_hash(self):
        built = self.root / 'target' / 'vera20k.exe'
        built.parent.mkdir(parents=True)
        guid = bytes(range(16))
        age = 7
        built.write_bytes(pe_with_codeview(guid, age))
        pdb = built.with_suffix('.pdb')
        pdb.write_bytes(pdb_with_identity(guid, age))
        shipped = self.root / 'dist' / 'vera20k.exe'
        shipped.parent.mkdir()
        shipped.write_bytes(pe_with_codeview(guid, age))

        result = collect_symbols(
            'x86_64-pc-windows-msvc', built, shipped, self.root / 'symbols', self.meta
        )
        symbols = self.root / 'symbols'
        self.assertEqual(result['debug_format'], 'pdb')
        self.assertEqual((symbols / 'vera20k.pdb').read_bytes(), pdb_with_identity(guid, age))
        self.assertEqual(result['program_sha256'], sha256_file(shipped))
        self.assertIn('llvm-symbolizer', (symbols / 'README.txt').read_text())
        self.assertEqual(
            verify_symbols('x86_64-pc-windows-msvc', shipped, symbols)['commit'], 'a678327'
        )

        shipped.write_bytes(b'a different binary')
        with self.assertRaisesRegex(ValueError, 'does not match archived symbols'):
            verify_symbols('x86_64-pc-windows-msvc', shipped, symbols)

    def test_pdb_stream_validates_stream_pages_and_info_length(self):
        page_size = 0x400
        guid = bytes(range(16))
        truncated = bytearray(pdb_with_identity(guid, 7)[:page_size * 3])
        path = self.root / 'truncated-pdb.pdb'
        path.write_bytes(truncated)
        with self.assertRaisesRegex(ValueError, 'invalid PDB stream page'):
            SYMBOLS['_pdb_identity'](path)

        short = bytearray(pdb_with_identity(guid, 7))
        struct.pack_into('<I', short, page_size * 2 + 8, 24)
        path.write_bytes(short)
        with self.assertRaisesRegex(ValueError, 'truncated PDB info stream'):
            SYMBOLS['_pdb_identity'](path)

    def test_pdb_stream_rejects_oversized_directory_and_info_stream(self):
        page_size = 0x400
        guid = bytes(range(16))
        oversized_info = bytearray(pdb_with_identity(guid, 7))
        struct.pack_into(
            '<I',
            oversized_info,
            page_size * 2 + 8,
            SYMBOLS['MAX_PDB_INFO_STREAM_BYTES'] + 1,
        )
        path = self.root / 'oversized-info.pdb'
        path.write_bytes(oversized_info)
        with self.assertRaisesRegex(ValueError, 'stream exceeds the size limit'):
            SYMBOLS['_pdb_identity'](path)

        oversized_directory = bytearray(pdb_with_identity(guid, 7))
        struct.pack_into(
            '<I',
            oversized_directory,
            44,
            SYMBOLS['MAX_PDB_DIRECTORY_BYTES'] + 1,
        )
        path = self.root / 'oversized-directory.pdb'
        path.write_bytes(oversized_directory)
        with self.assertRaisesRegex(ValueError, 'directory exceeds the size limit'):
            SYMBOLS['_pdb_identity'](path)

    def test_pdb_stream_rejects_oversized_stream_count(self):
        page_size = 0x400
        pdb = bytearray(page_size * 4)
        pdb[:len(SYMBOLS['PDB_SIGNATURE'])] = SYMBOLS['PDB_SIGNATURE']
        struct.pack_into('<IIIIII', pdb, 32, page_size, 0, 4, 4, 0, 1)
        struct.pack_into('<I', pdb, page_size, 2)
        struct.pack_into('<I', pdb, page_size * 2, SYMBOLS['MAX_PDB_STREAMS'] + 1)
        path = self.root / 'oversized-streams.pdb'
        path.write_bytes(pdb)
        with self.assertRaisesRegex(ValueError, 'too many PDB streams'):
            SYMBOLS['_pdb_identity'](path)

    def test_linux_extracts_debug_then_strips_the_shipped_binary(self):
        built = self.root / 'target' / 'vera20k'
        built.parent.mkdir(parents=True)
        built.write_bytes(b'game binary with debug')
        shipped = self.root / 'dist' / 'vera20k'
        shipped.parent.mkdir()
        shipped.write_bytes(b'game binary with debug')
        calls = []

        def run(argv, check=True):
            calls.append(argv)
            self.assertTrue(check)
            if argv[0] == 'objcopy':
                self.assertEqual(argv[1], '--only-keep-debug')
                Path(argv[3]).write_bytes(GAME_DEBUG)
            elif argv[0] == 'strip':
                self.assertEqual(argv[1], '--strip-debug')
                Path(argv[2]).write_bytes(STRIPPED_GAME)
            else:
                self.fail(f'unexpected command {argv}')

        with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
            result = collect_symbols(
                'x86_64-unknown-linux-gnu', built, shipped, self.root / 'symbols', self.meta, run=run
            )
        self.assertEqual([call[0] for call in calls], ['objcopy', 'strip'])
        symbols = self.root / 'symbols'
        self.assertEqual((symbols / 'vera20k.debug').read_bytes(), GAME_DEBUG)
        self.assertEqual(shipped.read_bytes(), STRIPPED_GAME)
        self.assertEqual(result['program_sha256'], sha256_file(shipped))
        self.assertIn('addr2line', (symbols / 'README.txt').read_text())
        with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
            self.assertEqual(
                verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)['debug_format'],
                'elf-dwarf',
            )
            metadata = json.loads((symbols / 'metadata.json').read_text())
            metadata['symbols'][0]['file'] = '../outside.debug'
            (symbols / 'metadata.json').write_text(json.dumps(metadata))
            with self.assertRaisesRegex(ValueError, 'safely relative'):
                verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)

    def verify_linux(self, target, debug, shipped=STRIPPED_GAME):
        root = Path(tempfile.mkdtemp(dir=self.root))
        game = root / 'vera20k'
        game.write_bytes(b'game')

        def run(argv, check=True):
            Path(argv[-1]).write_bytes(debug if argv[0] == 'objcopy' else shipped)

        with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
            collect_symbols(target, game, game, root / 'symbols', self.meta, run=run)
            verify_symbols(target, game, root / 'symbols')
        return (root / 'symbols' / 'README.txt').read_text()

    def test_linux_archive_needs_line_tables_for_the_game(self):
        x64, arm64 = 'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu'
        self.assertNotIn('function names only', self.verify_linux(x64, GAME_DEBUG))
        # What Cargo's own strip leaves, a section without contents, and the
        # tables the standard library brings by itself.
        stripped = elf_with_sections({'.debug_gdb_scripts': None, '.strtab': b'vera20k'})
        empty = elf_with_sections({'.debug_line': None, '.debug_str': b'vera20k'})
        std_only = elf_with_sections({
            '.debug_line': b'library/std/src\0portable-simd/crates/core_simd/src/simd\0',
            '.debug_str': b'_RNvCs1_3std4main\0',
            '.strtab': b'vera20k',
        })
        for debug in (stripped, empty, std_only):
            with self.assertRaisesRegex(ValueError, 'no line tables for the game'):
                self.verify_linux(x64, debug)
            self.assertIn('function names only', self.verify_linux(arm64, debug))

    def test_linux_game_must_not_ship_line_tables(self):
        for target in ('x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu'):
            with self.assertRaisesRegex(ValueError, 'still contains line tables'):
                self.verify_linux(target, GAME_DEBUG, shipped=GAME_DEBUG)

    def test_macos_copies_dsym_and_strips_the_shipped_binary(self):
        built = self.root / 'target' / 'vera20k'
        built.parent.mkdir(parents=True)
        built.write_bytes(b'mach-o with debug')
        dsym = Path(str(built) + '.dSYM')
        payload = dsym / 'Contents' / 'Resources' / 'DWARF' / 'vera20k'
        payload.parent.mkdir(parents=True)
        payload.write_bytes(b'dwarf payload')
        shipped = self.root / 'dist' / 'vera20k'
        shipped.parent.mkdir()
        shipped.write_bytes(b'mach-o with debug')
        calls = []

        def run(argv, check=True):
            calls.append(argv)
            Path(argv[2]).write_bytes(b'stripped mach-o')

        with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: {b'uuid'}}):
            collect_symbols(
                'aarch64-apple-darwin', built, shipped, self.root / 'symbols', self.meta, run=run
            )
        self.assertEqual(calls, [['strip', '-S', str(shipped)]])
        symbols = self.root / 'symbols'
        copied = symbols / 'vera20k.dSYM' / 'Contents' / 'Resources' / 'DWARF' / 'vera20k'
        self.assertEqual(copied.read_bytes(), b'dwarf payload')
        self.assertIn('atos', (symbols / 'README.txt').read_text())
        self.assertIn('-arch arm64', (symbols / 'README.txt').read_text())
        with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: {b'uuid'}}):
            self.assertEqual(
                verify_symbols('aarch64-apple-darwin', shipped, symbols)['debug_format'], 'dsym'
            )

    def test_missing_symbols_or_tampered_archive_fail(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            built = root / 'vera20k'
            built.write_bytes(b'game')
            shipped = root / 'shipped'
            shipped.write_bytes(b'game')
            # An objcopy that writes no debug file must be rejected rather than
            # relying on the host's objcopy failing on the fake binary.
            with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
                with self.assertRaisesRegex(RuntimeError, 'did not write'):
                    collect_symbols(
                        'x86_64-unknown-linux-gnu',
                        built,
                        shipped,
                        root / 'symbols',
                        self.meta,
                        run=lambda argv, check=True: None,
                    )

            def run(argv, check=True):
                if argv[0] == 'objcopy':
                    Path(argv[3]).write_bytes(b'dwarf debug')
                else:
                    Path(argv[2]).write_bytes(b'stripped game')

            with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
                collect_symbols(
                    'x86_64-unknown-linux-gnu', built, shipped, root / 'symbols', self.meta, run=run
                )
            symbols = root / 'symbols'
            (symbols / 'vera20k.debug').write_bytes(b'tampered debug')
            with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
                with self.assertRaisesRegex(ValueError, 'does not match its metadata SHA-256'):
                    verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)
            (symbols / 'vera20k.debug').unlink()
            with patch.dict(MODULE_GLOBALS, {'_binary_identity': lambda kind, path: b'build-id'}):
                with self.assertRaisesRegex(FileNotFoundError, 'missing or empty'):
                    verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)


class PgoDebugTests(unittest.TestCase):
    def test_each_final_pass_keeps_or_leaves_out_line_tables(self):
        driver = Path(__file__).resolve().parents[2] / '.github/release/pgo.py'
        build = runpy.run_path(str(driver))['build']
        final = {
            'x86_64-unknown-linux-gnu': ['-Cdebuginfo=1', '-Cstrip=none'],
            'aarch64-unknown-linux-gnu': [],
            'aarch64-apple-darwin': ['-Cdebuginfo=1', '-Csplit-debuginfo=packed'],
            'x86_64-apple-darwin': ['-Cdebuginfo=1', '-Csplit-debuginfo=packed'],
            'x86_64-pc-windows-msvc': ['-Cdebuginfo=1'],
        }
        with patch('subprocess.run') as run, patch('builtins.print'):
            for target, expected in final.items():
                for profile_flag, debuginfo in (('-Cprofile-generate=raw', False), ('-Cprofile-use=merged', True)):
                    with self.subTest(target=target, debuginfo=debuginfo):
                        build(target, Path('target'), profile_flag, debuginfo=debuginfo)
                        flags = run.call_args.kwargs['env']['CARGO_ENCODED_RUSTFLAGS'].split('\x1f')
                        self.assertEqual(
                            [flag for flag in flags if 'debuginfo' in flag or 'strip' in flag],
                            expected if debuginfo else [],
                        )
