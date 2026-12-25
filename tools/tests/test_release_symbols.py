import runpy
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


class SymbolArchiveTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.meta = {'version': '0.5.2', 'build': '20261224-120000', 'commit': 'a678327'}

    def tearDown(self):
        self.temp.cleanup()

    def test_windows_copies_pdb_and_verification_checks_program_hash(self):
        built = self.root / 'target' / 'vera20k.exe'
        built.parent.mkdir(parents=True)
        built.write_bytes(b'game binary')
        pdb = built.with_suffix('.pdb')
        pdb.write_bytes(b'pdb symbols')
        shipped = self.root / 'dist' / 'vera20k.exe'
        shipped.parent.mkdir()
        shipped.write_bytes(b'game binary')

        result = collect_symbols(
            'x86_64-pc-windows-msvc', built, shipped, self.root / 'symbols', self.meta
        )
        symbols = self.root / 'symbols'
        self.assertEqual(result['debug_format'], 'pdb')
        self.assertEqual((symbols / 'vera20k.pdb').read_bytes(), b'pdb symbols')
        self.assertEqual(result['program_sha256'], sha256_file(shipped))
        self.assertIn('llvm-symbolizer', (symbols / 'README.txt').read_text())
        self.assertEqual(verify_symbols('x86_64-pc-windows-msvc', shipped, symbols)['commit'], 'a678327')

        shipped.write_bytes(b'a different binary')
        with self.assertRaisesRegex(ValueError, 'does not match archived symbols'):
            verify_symbols('x86_64-pc-windows-msvc', shipped, symbols)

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
                Path(argv[3]).write_bytes(b'dwarf debug')
            elif argv[0] == 'strip':
                self.assertEqual(argv[1], '--strip-debug')
                Path(argv[2]).write_bytes(b'stripped game')
            else:
                self.fail(f'unexpected command {argv}')

        result = collect_symbols(
            'x86_64-unknown-linux-gnu', built, shipped, self.root / 'symbols', self.meta, run=run
        )
        self.assertEqual([call[0] for call in calls], ['objcopy', 'strip'])
        symbols = self.root / 'symbols'
        self.assertEqual((symbols / 'vera20k.debug').read_bytes(), b'dwarf debug')
        self.assertEqual(shipped.read_bytes(), b'stripped game')
        self.assertEqual(result['program_sha256'], sha256_file(shipped))
        self.assertIn('addr2line', (symbols / 'README.txt').read_text())
        self.assertEqual(
            verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)['debug_format'],
            'elf-dwarf',
        )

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

        collect_symbols(
            'aarch64-apple-darwin', built, shipped, self.root / 'symbols', self.meta, run=run
        )
        self.assertEqual(calls, [['strip', '-S', str(shipped)]])
        symbols = self.root / 'symbols'
        copied = symbols / 'vera20k.dSYM' / 'Contents' / 'Resources' / 'DWARF' / 'vera20k'
        self.assertEqual(copied.read_bytes(), b'dwarf payload')
        self.assertIn('atos', (symbols / 'README.txt').read_text())
        self.assertIn('-arch arm64', (symbols / 'README.txt').read_text())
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

            collect_symbols(
                'x86_64-unknown-linux-gnu', built, shipped, root / 'symbols', self.meta, run=run
            )
            symbols = root / 'symbols'
            (symbols / 'vera20k.debug').write_bytes(b'tampered debug')
            with self.assertRaisesRegex(ValueError, 'does not match its metadata SHA-256'):
                verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)
            (symbols / 'vera20k.debug').unlink()
            with self.assertRaisesRegex(FileNotFoundError, 'missing or empty'):
                verify_symbols('x86_64-unknown-linux-gnu', shipped, symbols)


class PgoDebugTests(unittest.TestCase):
    def test_only_the_final_pass_requests_line_tables(self):
        driver = Path(__file__).resolve().parents[2] / '.github/release/pgo.py'
        build = runpy.run_path(str(driver))['build']
        with patch('subprocess.run') as run, patch('builtins.print'):
            build('x86_64-pc-windows-msvc', Path('target'), '-Cprofile-generate=raw')
            flags = run.call_args.kwargs['env']['CARGO_ENCODED_RUSTFLAGS'].split('\x1f')
            self.assertNotIn('-Cdebuginfo=1', flags)
            build('x86_64-pc-windows-msvc', Path('target'), '-Cprofile-use=merged', debuginfo=True)
            flags = run.call_args.kwargs['env']['CARGO_ENCODED_RUSTFLAGS'].split('\x1f')
            self.assertIn('-Cdebuginfo=1', flags)
            self.assertNotIn('-Csplit-debuginfo=unpacked', flags)
            build('aarch64-apple-darwin', Path('target'), '-Cprofile-use=merged', debuginfo=True)
            flags = run.call_args.kwargs['env']['CARGO_ENCODED_RUSTFLAGS'].split('\x1f')
            self.assertNotIn('-Csplit-debuginfo=unpacked', flags)
            self.assertIn('-Csplit-debuginfo=packed', flags)