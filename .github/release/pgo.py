"""Build the native installer game with the current runner's gameplay profile."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import symbols as release_symbols


def log_peak_rss(label):
    if os.name == 'nt':
        return
    import resource

    peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    mib = peak / (1024 * 1024) if sys.platform == 'darwin' else peak / 1024
    print(f'{label}: peak child RSS so far {mib:.1f} MiB', flush=True)


def build(target, cargo_dir, profile_flag, debuginfo=False):
    # Encoded flags keep an absolute PGO path with spaces one rustc argument.
    # Cargo gives them precedence over target rustflags, including the static
    # Windows CRT that release.yml sets. Carry those flags into both passes.
    rustflags_key = 'CARGO_TARGET_' + target.upper().replace('-', '_') + '_RUSTFLAGS'
    flags = os.environ.get(rustflags_key, '').split() + [profile_flag]
    # The instrumented game exceeds the reach of some ARM64 branch instructions.
    # LLD inserts long-branch thunks. Keep the same linker for both passes.
    if target == 'aarch64-unknown-linux-gnu':
        flags.append('-Clink-arg=-fuse-ld=lld')
    if debuginfo and release_symbols.has_line_tables(target):
        # The final shipping build keeps function names and line tables for
        # release symbolication. They are archived outside the installer; the
        # instrumented training build does not need them.
        flags.append('-Cdebuginfo=1')
        if target.endswith('-apple-darwin'):
            # symbols.py archives the .dSYM bundle, and rustc only runs
            # dsymutil to create it for `packed` (Cargo's macOS default is
            # `unpacked`, which leaves separate .o files and no dSYM).
            flags.append('-Csplit-debuginfo=packed')
        elif target.endswith('-linux-gnu'):
            # Cargo doesn't count `-Cdebuginfo` as a debug setting, so it passes
            # `-C strip=debuginfo`, which drops the line tables at the link. The
            # last value wins. symbols.py strips the shipped game afterwards. A
            # profile setting for this pass only would change the crates' metadata
            # hashes, and with them the function names that match the training profile.
            flags.append('-Cstrip=none')
    # Only the instrumented game includes the benchmark entry point.
    if profile_flag.startswith('-Cprofile-generate='):
        flags.append('--cfg=vera20k_pgo_train')
    command = ['cargo', 'build', '--locked', '--profile', 'shipping', '--target', target,
               '--target-dir', str(cargo_dir), '--no-default-features', '-p', 'vera20k',
               '--bin', 'vera20k']
    env = {**os.environ, 'CARGO_ENCODED_RUSTFLAGS': '\x1f'.join(flags)}
    if target.endswith('-apple-darwin'):
        # cc 1.2 forwards Rust's PGO flags to Apple Clang. Its profile records
        # are incompatible with Rust's LLVM runtime (rust-lang/cc-rs#1986).
        # cc appends target C/C++ flags last, so these keep both passes Rust-only.
        for language in ('CFLAGS', 'CXXFLAGS'):
            flags_key = f'{language}_{target}'
            env[flags_key] = f'{env.get(flags_key, "")} -fno-profile-generate -fno-profile-use'.strip()
    lto = os.environ.get('CARGO_PROFILE_SHIPPING_LTO', 'Cargo.toml default')
    print(f'Building {target} (vera20k, lto={lto}) with {flags}', flush=True)
    try:
        subprocess.run(command, check=True, env=env)
    finally:
        log_peak_rss(f'{target} (vera20k)')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('target', help='native Rust target triple from the release matrix')
    args = parser.parse_args()
    target = args.target
    compiler = subprocess.check_output(['rustc', '-vV'], text=True)
    if f'host: {target}' not in compiler.splitlines():
        sys.exit(f'PGO needs a native {target} runner. rustc reports:\n{compiler}')
    sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip())
    suffix = '.exe' if os.name == 'nt' else ''
    profdata = sysroot / 'lib' / 'rustlib' / target / 'bin' / ('llvm-profdata' + suffix)
    if not profdata.is_file():
        sys.exit(f'Missing {profdata}. Install llvm-tools-preview for this Rust toolchain.')
    with tempfile.TemporaryDirectory(dir=os.environ.get('RUNNER_TEMP'), prefix='pgo-') as temporary:
        work = Path(temporary).resolve()
        raw = work / 'raw'
        raw.mkdir()
        cargo_dir = work / 'target'
        bins = cargo_dir / target / 'shipping'
        game = bins / ('vera20k' + suffix)
        generate = f'-Cprofile-generate={raw}'
        build(target, cargo_dir, generate)
        training = [sys.executable, '-m', 'tools.pgo_train', '--game', str(game)]
        subprocess.run(training, check=True,
                       env={**os.environ, 'LLVM_PROFILE_FILE': str(raw / '%m-%p.profraw')})

        merged = work / 'game.profdata'
        subprocess.run([profdata, 'merge', '--failure-mode=any', '-o', merged, raw], check=True)
        summary = subprocess.check_output([profdata, 'show', merged], text=True)
        print(summary, flush=True)
        if not re.search(r'^Maximum function count: [1-9][0-9]*$', summary, re.MULTILINE):
            sys.exit('Gameplay training produced no executed function counters.')
        # Each runner gets fresh profile data and a fresh target directory.
        # Drop the instrumented game and rlibs before the final LTO
        # pass to make room on hosted runners. Cargo can reuse the host tools.
        shutil.rmtree(cargo_dir / target)
        build(target, cargo_dir, f'-Cprofile-use={merged}', debuginfo=True)
        out = Path('dist/pgo-optimized')
        out.mkdir(parents=True, exist_ok=True)
        shipped = out / game.name
        shutil.copy2(game, shipped)
        with merged.open('rb') as profile, shipped.open('rb') as binary:
            print(f'{target} PGO profile SHA256 {hashlib.file_digest(profile, "sha256").hexdigest()}')
            print(f'{shipped} SHA256 {hashlib.file_digest(binary, "sha256").hexdigest()}')
        release_symbols.collect_symbols(
            target,
            game,
            shipped,
            Path('dist/pgo-symbols'),
            {
                'version': os.environ.get('VERSION', 'unknown'),
                'build': os.environ.get('STAMP', 'unknown'),
                'commit': os.environ.get('VERA20K_COMMIT')
                or os.environ.get('SHA7', 'unknown'),
            },
        )
        print(f'{target} release symbols archived in dist/pgo-symbols', flush=True)


if __name__ == '__main__':
    main()
