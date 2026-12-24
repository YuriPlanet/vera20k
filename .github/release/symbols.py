"""Collect and verify release debug symbols outside the game installers.

Called at the end of `.github/release/pgo.py`: the shipping build carries line
tables (`-Cdebuginfo=1`), so Windows leaves a PDB beside the executable, macOS
leaves a dSYM bundle, and Linux embeds DWARF that `objcopy` moves into a
separate `.debug` file before the shipped executable is stripped. The symbol
files are uploaded as separate workflow artifacts and never enter an installer.
"""

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
from pathlib import Path


README_TEMPLATE = """VERA20K release symbols
=======================

This archive matches the pre-signing release build binary whose SHA-256 is:

  {program_sha256}

Platform code signing (Windows Authenticode, macOS codesign/notarization) can
change the executable bytes after this file is collected. Match symbols by
their debug identifiers (PDB GUID, Mach-O UUID, or ELF debug data), which
signing preserves.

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


def sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest()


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
    return (
        'Linux (binutils / llvm-tools; subtract image_bias in signal.txt from rip on PIE builds):\n'
        f'  addr2line -e {symbol_path} -f -C 0xADDRESS\n'
        f'  llvm-symbolizer --obj={symbol_path} 0xADDRESS'
    )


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
        pdb = built_binary.with_suffix('.pdb')
        if not pdb.is_file() or pdb.stat().st_size == 0:
            raise FileNotFoundError(f'{pdb} was not produced by the shipping build')
        destination = symbols_dir / 'vera20k.pdb'
        shutil.copy2(pdb, destination)
        symbols.append({'kind': kind, 'file': destination.name, 'sha256': sha256_file(destination)})
        symbol_path = destination.name
    elif kind == 'dsym':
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
        symbols.append({
            'kind': kind,
            'file': payload.relative_to(symbols_dir).as_posix(),
            'sha256': sha256_file(payload),
        })
        # Signing covers the shipped executable; remove debug data first. The
        # Mach-O UUID stays unchanged, so the dSYM still matches the signed app.
        run(['strip', '-S', str(shipped_binary)], check=True)
        symbol_path = f'{destination.name}/Contents/Resources/DWARF/{payload.name}'
    else:
        debug = symbols_dir / 'vera20k.debug'
        run(['objcopy', '--only-keep-debug', str(shipped_binary), str(debug)], check=True)
        run(['strip', '--strip-debug', str(shipped_binary)], check=True)
        if not debug.is_file() or debug.stat().st_size == 0:
            raise RuntimeError(f'objcopy did not write {debug}')
        symbols.append({'kind': kind, 'file': debug.name, 'sha256': sha256_file(debug)})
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
    for entry in symbols:
        path = symbols_dir / entry['file']
        if not path.is_file() or path.stat().st_size == 0:
            raise FileNotFoundError(f'{path} is missing or empty')
        if sha256_file(path) != entry.get('sha256'):
            raise ValueError(f'{path} does not match its metadata SHA-256')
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