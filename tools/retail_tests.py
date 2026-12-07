"""Run the ignored library tests that need only the retail install, failing on missing inputs.

Library tests that need the retail game folder, that take minutes, or that need
a GPU or another device are `#[ignore]`d, so no ordinary run reaches them. This
is the routine run of those the retail install alone satisfies: the game folder
in `RA2_DIR` and the extracted INIs in `ini/`. It checks both before building,
selects the tests from their ignore reasons, and runs them through
tools.cargo_run (`--lib`) with VERA20K_REQUIRE_RETAIL_INI and
VERA20K_REQUIRE_RETAIL_ASSETS set, so a fixture that cannot find its input
fails instead of printing SKIPPED and passing. A selected test that reports no
result counts as a failure.

    python -m tools.retail_tests list [--all]
    python -m tools.retail_tests run [--filter TEXT ...] [-- LIBTEST ARGS]
    python -m tools.retail_tests ci [-- LIBTEST ARGS]

`--filter` keeps the selected tests whose path contains any TEXT (a batch, such
as `sim::world::`); arguments after `--` go to the test binaries, such as
`--test-threads=4`. `ci` is the CI library test job's run of the tests ignored
as `slow; CI runs it`, without the retail inputs, so their fixtures print
SKIPPED as every other test's do there. Exit status: 0 when every selected test
passed, 1 when one failed or reported no result, 2 when an input, the source
scan, the selection or a build is unusable. See tools/README.md.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
import json
import os
from pathlib import Path
import re
import subprocess
import sys

from tools.cargo_run import invoke
from tools.group_tests import manifests
from tools.prepare_checkout import INI, game_folder_problem

ROOT = Path(__file__).resolve().parents[1]
# The workspace crates with library tests: those listing test groups
# (tools/group_tests.py), the client and engine crates and the ones split from them.
_CRATES = manifests(ROOT)
PACKAGES = tuple(_CRATES)
REQUIRE_ENV = {'VERA20K_REQUIRE_RETAIL_INI': '1', 'VERA20K_REQUIRE_RETAIL_ASSETS': '1'}
# Windows limits a command line to 32,767 characters; each batch of exact
# names stays well under it.
BATCH_CHARACTERS = 12_000

# The first class whose pattern the ignore reason matches; `run` is the routine
# set. An ignore reason must therefore name every input beyond RA2_DIR and ini/.
EXCLUDED = (
    ('gpu', 'needs a GPU adapter', re.compile(r'\bgpu\b|wgpu|adapter|offscreen|readback', re.I)),
    ('device', 'needs a display or audio output device',
     re.compile(r'x11|audio output|requires an audio (?:output )?device', re.I)),
    ('input', 'needs another input (a VERA20K_* variable or the recorded retail corpus)',
     re.compile(r'\bVERA(?:20K)?_[A-Z0-9_]+|retail corpus', re.I)),
    ('manual', 'manual timing or local export, not a regression check',
     re.compile(r'\bmanual\b|timing;|census|writes a local|benchmark', re.I)),
)
RUN = re.compile(r'^(?:slow;|physical\b)|^(?:requires|needs)\b.*(?:retail|RA2_DIR|install|physical|stock|archives)',
                 re.I)
CLASSES = {name: description for name, description, _ in EXCLUDED}
CLASSES['run'] = 'selected: needs only RA2_DIR and ini/ (or is slow)'
CLASSES['other'] = 'ignored for another reason, such as a recorded failure'
# The reason of a slow test CI still runs: without retail data it passes, by
# checking what needs none or by printing SKIPPED, as it did before it was
# left out of ordinary runs. `run` takes it with the rest of the `run` class.
CI_REASON = 'slow; CI runs it'
# The library test targets of those crates, as Cargo names them.
CI_TARGETS = tuple(data.get('lib', {}).get('name', package.replace('-', '_'))
                   for package, (_, _, data) in _CRATES.items())

IGNORE = re.compile(r'^\s*#\[ignore\s*=\s*"((?:[^"\\]|\\.)*)"\s*\]')
FN = re.compile(r'^\s*(?:pub(?:\([^)]*\))?\s+)?fn\s+([A-Za-z0-9_]+)')
RESULT = re.compile(r'^test (\S+) \.\.\. (ok|FAILED|ignored)\b')


def classify(reason: str) -> str:
    for name, _, pattern in EXCLUDED:
        if pattern.search(reason):
            return name
    return 'run' if RUN.search(reason) else 'other'


def scan(src: Path) -> dict[str, list[tuple[str, str]]]:
    """Each `#[ignore = "..."]` test function name: its (file, reason) pairs."""
    found = defaultdict(list)
    for path in sorted(src.rglob('*.rs')):
        lines = path.read_text(encoding='utf-8', errors='replace').splitlines()
        for i, line in enumerate(lines):
            if match := IGNORE.match(line):
                function = next((fn[1] for later in lines[i + 1:i + 12] if (fn := FN.match(later))), None)
                if function is None:
                    raise ValueError(f'{path}:{i + 1}: no fn follows the ignore attribute')
                found[function].append((path.relative_to(src.parent).as_posix(), match[1]))
    return found


def test_class(name: str, inventory: dict[str, list[tuple[str, str]]]) -> str:
    """The class of the listed test NAME, by its function's ignore reason."""
    entries = inventory.get(name.rsplit('::', 1)[-1])
    if not entries:
        raise ValueError(f'{name} is ignored, but no `#[ignore = "reason"]` in src/ names it')
    classes = {classify(reason) for _, reason in entries}
    if len(classes) > 1:
        raise ValueError(f'{name}: ignored functions of that name in {[file for file, _ in entries]} '
                         'classify differently; rename one')
    return classes.pop()


def prerequisite_problems(root: Path, environ) -> list[str]:
    problems = []
    folder = environ.get('RA2_DIR')
    if not folder:
        problems.append("RA2_DIR is unset or empty; set it to the Yuri's Revenge game folder")
    elif problem := game_folder_problem(Path(folder), for_tests=True):
        problems.append(f'RA2_DIR: {problem}')
    if not (root / INI / 'rulesmd.ini').is_file():
        problems.append(f'{root / INI} has no rulesmd.ini; run python -m tools.prepare_checkout')
    return problems


def cargo_test(arguments: list[str], on_line) -> int:
    packages = [option for package in PACKAGES for option in ('-p', package)]
    return invoke(['test', *packages, '--lib', '--', '--ignored', *arguments], cwd=ROOT,
                  env_extra=REQUIRE_ENV, on_line=on_line)


def listed_ignored() -> list[str]:
    names, output = [], []

    def collect(line):
        output.append(line)
        if line.endswith(': test\n'):
            names.append(line.removesuffix(': test\n'))

    if status := cargo_test(['--list'], collect):
        sys.stdout.writelines(output)
        raise ValueError(f'listing the ignored tests failed with status {status}')
    return names


def batches(names: list[str]) -> list[list[str]]:
    result, size = [[]], 0
    for name in names:
        if result[-1] and size + len(name) + 1 > BATCH_CHARACTERS:
            result.append([])
            size = 0
        result[-1].append(name)
        size += len(name) + 1
    return result


def run_batches(selected: list[str], launch, extra: list[str], results: dict[str, str]) -> int:
    """Run SELECTED with `--exact` in batches through LAUNCH(arguments, on_line),
    recording each reported result; the status of a batch that reported none."""
    def show(line):
        sys.stdout.write(line)
        sys.stdout.flush()
        if match := RESULT.match(line):
            results[match[1]] = match[2]

    groups = batches(selected)
    unrun = 0
    for number, group in enumerate(groups, 1):
        print(f'retail_tests: batch {number} of {len(groups)}, {len(group)} tests', flush=True)
        reported = len(results)
        if (status := launch(['--exact', *group, *extra], show)) and len(results) == reported:
            print(f'retail_tests: batch {number} ran no test (status {status})', file=sys.stderr)
            unrun = status
    return unrun


def run(filters: list[str], extra: list[str]) -> int:
    if problems := prerequisite_problems(ROOT, os.environ):
        for problem in problems:
            print(f'retail_tests: {problem}', file=sys.stderr)
        return 2
    inventory = scan(ROOT / 'src')
    selected = [name for name in listed_ignored() if test_class(name, inventory) == 'run'
                and (not filters or any(text in name for text in filters))]
    if not selected:
        raise ValueError('the selection is empty; check --filter')
    results = {}
    unrun = run_batches(selected, cargo_test, extra, results)
    return report(selected, results, unrun)


def runs_on_ci(name: str, inventory: dict[str, list[tuple[str, str]]]) -> bool:
    """Whether the listed test NAME is ignored as `slow; CI runs it`."""
    reasons = {reason for _, reason in inventory.get(name.rsplit('::', 1)[-1], [])}
    if CI_REASON in reasons and len(reasons) > 1:
        raise ValueError(f'{name}: ignored functions of that name differ on whether CI runs them; rename one')
    return reasons == {CI_REASON}


def ci_executables() -> list[tuple[Path, Path]]:
    """(executable, package directory) of every library test target, as
    `cargo test --workspace --lib` builds them: CI's library test step has built
    them, so this builds nothing and selects packages the way that step did."""
    found = {}

    def collect(line):
        try:
            message = json.loads(line)
        except ValueError:
            return
        target = message.get('target') or {}
        if (message.get('reason') == 'compiler-artifact' and message.get('executable')
                and (message.get('profile') or {}).get('test') and target.get('name') in CI_TARGETS
                and 'lib' in target.get('kind', [])):
            found[target['name']] = (Path(message['executable']), Path(message['manifest_path']).parent)

    if status := invoke(['test', '--workspace', '--lib', '--no-run', '--message-format=json'],
                        cwd=ROOT, isolated_ci=True, on_line=collect):
        raise ValueError(f'building the library tests failed with status {status}')
    if missing := [name for name in CI_TARGETS if name not in found]:
        raise ValueError(f'the build named no library test executable for {", ".join(missing)}')
    return [found[name] for name in CI_TARGETS]


def libtest(executable: Path, directory: Path, arguments: list[str], on_line) -> int:
    """Run a test executable from its package directory, as Cargo does."""
    with subprocess.Popen([str(executable), *arguments], cwd=directory, stdout=subprocess.PIPE,
                          text=True, encoding='utf-8', errors='replace') as child:
        assert child.stdout is not None
        for line in child.stdout:
            on_line(line)
        return child.wait()


def ci(extra: list[str]) -> int:
    if os.environ.get('GITHUB_ACTIONS') != 'true':
        print('retail_tests: ci is the CI library test job\'s step (plain Cargo, no retail data); '
              'locally, run takes these tests with the retail install', file=sys.stderr)
        return 2
    inventory = scan(ROOT / 'src')
    selected, results, unrun = [], {}, 0
    for executable, directory in ci_executables():
        names = []

        def collect(line):
            if line.endswith(': test\n'):
                names.append(line.removesuffix(': test\n'))

        if status := libtest(executable, directory, ['--list', '--ignored'], collect):
            raise ValueError(f'listing the ignored tests of {executable.name} failed with status {status}')
        chosen = [name for name in names if runs_on_ci(name, inventory)]
        selected += chosen
        if chosen:
            unrun = run_batches(chosen, lambda arguments, on_line: libtest(
                executable, directory, ['--ignored', *arguments], on_line), extra, results) or unrun
    if not selected:
        raise ValueError(f'no test is ignored as "{CI_REASON}"')
    return report(selected, results, unrun)


def report(selected: list[str], results: dict[str, str], unrun: int) -> int:
    failed = [name for name in selected if results.get(name) == 'FAILED']
    missing = [name for name in selected if results.get(name) not in ('ok', 'FAILED')]
    print(f'retail_tests: {len(selected)} selected, {sum(results.get(n) == "ok" for n in selected)} passed, '
          f'{len(failed)} failed, {len(missing)} reported no result')
    for name in failed:
        print(f'FAILED     {name}')
    for name in missing:
        print(f'NO RESULT  {name}')
    return 2 if unrun else 1 if failed or missing else 0


def list_classes(show_all: bool) -> int:
    by_class = defaultdict(list)
    for function, entries in scan(ROOT / 'src').items():
        for file, reason in entries:
            by_class[classify(reason)].append((file, function, reason))
    for name, description in CLASSES.items():
        tests = sorted(by_class[name])
        print(f'{name:7} {len(tests):4}  {description}')
        if show_all or name == 'run':
            for file, function, reason in tests:
                print(f'          {file} {function}  [{reason}]')
    print('Counts are ignored functions in src/; `run` takes those this platform compiles.')
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    commands = parser.add_subparsers(dest='command', required=True)
    listing = commands.add_parser('list', help='classify every ignored test by its reason; no build')
    listing.add_argument('--all', action='store_true', help='also name the tests of the excluded classes')
    running = commands.add_parser('run', help='check the inputs, then build and run the selected tests')
    running.add_argument('--filter', action='append', default=[], metavar='TEXT',
                         help='keep the selected tests whose path contains TEXT; repeatable')
    commands.add_parser('ci', help=f'CI only: run the tests ignored as "{CI_REASON}" without retail data')
    args, extra = parser.parse_known_args(argv)
    extra = [value for value in extra if value != '--']
    if args.command == 'list':
        if extra:
            parser.error('list takes no test arguments')
        return list_classes(args.all)
    try:
        if args.command == 'ci':
            return ci(extra)
        return run(args.filter, extra)
    except (OSError, ValueError) as error:
        print(f'retail_tests: {error}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    raise SystemExit(main())
