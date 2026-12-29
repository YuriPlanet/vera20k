"""Test groups: which test modules a focused test run compiles.

Each workspace crate lists its groups in its Cargo.toml: a `tests-<group>`
feature and, under `[package.metadata.test-groups]`, the module path prefixes
the group owns. A test module carries its group's cfg,
`#[cfg(all(test, tests_<group>))]`; the crate's build script switches every
group on unless the `test-focus` feature narrows the build to the named ones
(src/test_group_cfgs.rs). tools.cargo_run picks the group from a test filter.
See tools/README.md ("Test groups"). Standard library only; Python >= 3.11.

    python -m tools.group_tests check    every test module names its own group, and
                                         the low crates stay low (LOW_CRATES)
    python -m tools.group_tests tag      write each test module's group cfg
    python -m tools.group_tests list     groups, prefixes and test module counts
    python -m tools.group_tests lend MODULE GROUP
                                         let GROUP's build compile test module MODULE
                                         too; GROUP `all` is every test build
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
from functools import cached_property
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

# The workspace crates whose manifests carry `[package.metadata.test-groups]`,
# found from the root manifest's package and `[workspace] members`.
FOCUS_FEATURE = 'test-focus'
# A test module that code outside every group uses keeps a cfg without a group
# and says so on the same line.
SHARED_MARK = '// shared by test groups'

_ATTRIBUTE = re.compile(r'#\[cfg\(')
_MOD = re.compile(r'\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]')
_TOP_MOD = re.compile(r'^(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]', re.M)
_ATTR_LINE = r'^[ \t]*#\[[^\]]*\][ \t]*\n'
_MOD_ITEM = r'[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*'
_MOD_HEAD = f'((?:{_ATTR_LINE})*){_MOD_ITEM}'
_MOD_DECL_IN_ROOT = re.compile(_MOD_HEAD + r'([;{])', re.M)
_ATTRIBUTED_MOD = re.compile(f'((?:{_ATTR_LINE})+){_MOD_ITEM};', re.M)
_SCOPE_TOKEN = re.compile(r'//[^\n]*|"(?:[^"\\]|\\[\s\S])*(?:"|\Z)|' + _MOD_HEAD + r'\{|[{}]', re.M)
_PATH_STRING = re.compile(r'\bpath\s*=\s*"([^"]+)"')
_GROUP_TERM = re.compile(r'tests_\w+|any\(\s*tests_\w+(?:\s*,\s*tests_\w+)*\s*,?\s*\)')
# rustfmt's defaults: max_width and attr_fn_like_width.
_MAX_WIDTH, _ARGUMENTS_WIDTH = 100, 70


def feature(group: str) -> str:
    return f'tests-{group}'


def cfg_name(group: str) -> str:
    return 'tests_' + group.replace('-', '_')


def is_group_feature(name: str) -> bool:
    """Whether a Cargo feature only chooses which tests compile; it is no capability."""
    return name == FOCUS_FEATURE or name.startswith('tests-')


@dataclass(frozen=True)
class Crate:
    """Manifest metadata. Only source-based queries need to inspect Rust modules."""
    package: str
    prefixes: tuple[tuple[str, str], ...]  # (module path prefix, group), longest first
    features: frozenset[str]
    includes: dict[str, set[str]]  # test groups enabled by another group feature
    root: Path
    manifest: str      # relative to the checkout
    crate_root: str    # the library's root file, relative to the checkout
    build_script: str  # relative to the checkout, empty without one
    library: str       # the library target's name, as Cargo names it

    @cached_property
    def _root_text(self) -> str:
        return (self.root / self.crate_root).read_text(encoding='utf-8')

    @cached_property
    def top_modules(self) -> frozenset[str]:
        return frozenset(_TOP_MOD.findall(self._root_text))

    @cached_property
    def _ownership(self) -> tuple[frozenset[str], frozenset[str]]:
        return _root_ownership(self.root, self.crate_root, self._root_text)

    @property
    def owned_files(self) -> frozenset[str]:
        return self._ownership[0]

    @property
    def owned_dirs(self) -> frozenset[str]:
        return self._ownership[1]

    @property
    def groups(self) -> list[str]:
        return sorted({group for _, group in self.prefixes})

    def required_groups(self, groups: set[str]) -> list[str]:
        """Cargo already enables subgroup features with their parent."""
        needed = set(groups)
        for group in sorted(groups):
            if group in needed:
                needed.difference_update(self.includes.get(group, set()) - {group})
        return sorted(needed)

    def group_of(self, module_path: str) -> str | None:
        """The group owning a module path: its longest listed prefix (plain text)."""
        return next((group for prefix, group in self.prefixes if module_path.startswith(prefix)), None)

    def groups_for_filter(self, text: str) -> list[str]:
        """The groups holding the tests whose path starts with a filter.

        Empty when the filter names no group: libtest matches a filter anywhere
        in a test's path, so one counts only when it starts with a listed prefix.
        """
        # Prefixes inside a module may be partial (sim::a), but the crate's
        # first segment must be complete. A bare simulation_* test can live
        # anywhere, including outside the group whose prefix is "sim".
        first, separator, _ = text.partition('::')
        if not separator or not any(prefix.partition('::')[0] == first for prefix, _ in self.prefixes):
            return []
        own = self.group_of(text)
        if own is None:
            return []
        return sorted({own} | {group for prefix, group in self.prefixes if prefix.startswith(text)})


def manifests(root: Path) -> dict[str, tuple[str, str, dict]]:
    """Package -> (manifest, library root file, parsed manifest) of each workspace
    crate that lists test groups, paths relative to the checkout."""
    workspace = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))
    # The members in their listed order, then the root package (the client).
    members = [*workspace.get('workspace', {}).get('members', []), '.']
    found = {}
    for member in members:
        manifest = Path(member) / 'Cargo.toml'
        if not (root / manifest).is_file():
            continue
        data = workspace if member == '.' else tomllib.loads((root / manifest).read_text(encoding='utf-8'))
        package = data.get('package', {})
        if 'test-groups' not in package.get('metadata', {}):
            continue
        library = Path(member) / data.get('lib', {}).get('path', 'src/lib.rs')
        found[package['name']] = (manifest.as_posix(), library.as_posix(), data)
    return found


class InlineModules:
    """Track enclosing modules in a single pass over a crate root, in source order."""

    def __init__(self, text: str):
        self.tokens = _SCOPE_TOKEN.finditer(text)
        self.token = next(self.tokens, None)
        self.stack: list[tuple[int, str, str | None]] = []
        self.depth = self.offset = 0

    def at(self, offset: int) -> list[tuple[str, str | None]]:
        if offset < self.offset:
            raise ValueError('Module offsets must be in source order')
        self.offset = offset
        while (token := self.token) is not None and token.end() <= offset:
            if token[2]:
                self.depth += 1
                paths = _PATH_STRING.findall(token[1])
                self.stack.append((self.depth, token[2], paths[-1] if paths else None))
            elif token[0] == '{':
                self.depth += 1
            elif token[0] == '}':
                if self.stack and self.stack[-1][0] == self.depth:
                    self.stack.pop()
                self.depth = max(0, self.depth - 1)
            self.token = next(self.tokens, None)
        return [(name, path) for _, name, path in self.stack]


def _inline_base_dir(root_dir: Path, enclosing: list[tuple[str, str | None]]) -> Path:
    base = root_dir
    for name, explicit in enclosing:
        base = base / explicit if explicit is not None else base / name
    return base


def _root_ownership(root: Path, crate_root: str, text: str) -> tuple[frozenset[str], frozenset[str]]:
    """Exact files and directory prefixes declared by a crate's library root file."""
    files: set[str] = set()
    dirs: set[str] = set()
    root_dir = Path(crate_root).parent
    resolved_root = root.resolve()

    def norm_rel(target: Path) -> str | None:
        try:
            return target.resolve().relative_to(resolved_root).as_posix()
        except ValueError:
            return None

    scope = InlineModules(text)
    for match in _MOD_DECL_IN_ROOT.finditer(text):
        attrs, name, kind = match.group(1), match.group(2), match.group(3)
        if kind != ';':
            continue
        enclosing = scope.at(match.start(2))
        base_dir = _inline_base_dir(root_dir, enclosing)
        paths = _PATH_STRING.findall(attrs)
        if paths:
            for rel_target in paths:
                target = root / base_dir / rel_target
                rel_posix = norm_rel(target)
                if rel_posix is None:
                    continue
                files.add(rel_posix)
                if rel_posix.endswith('/mod.rs'):
                    dirs.add(rel_posix.removesuffix('mod.rs'))
                elif rel_posix.endswith('.rs'):
                    subdir = Path(rel_posix).with_suffix('')
                    if (root / subdir).is_dir():
                        dirs.add(subdir.as_posix() + '/')
        # Also register the default module file when #[cfg_attr(..., path = ...)] only overrides one target.
        if not paths or 'cfg_attr' in attrs:
            file_rel = norm_rel(root / base_dir / f'{name}.rs')
            mod_rel = norm_rel(root / base_dir / name / 'mod.rs')
            dir_rel = norm_rel(root / base_dir / name)
            if file_rel:
                files.add(file_rel)
            if mod_rel:
                files.add(mod_rel)
            if dir_rel and (root / base_dir / name).is_dir():
                dirs.add(dir_rel + '/')

    # Also own explicit `#[path = "..."]` submodules declared inside those files
    # (e.g. a leaf module in `vera20k-sim-base` declaring `#[path = "foo_tests.rs"] mod tests;`).
    pending = sorted(files)
    seen = set(pending)
    while pending:
        rel_file = pending.pop()
        file_path = root / rel_file
        if not file_path.is_file():
            continue
        file_text = file_path.read_text(encoding='utf-8')
        if 'path' not in file_text or '#[' not in file_text:
            continue
        parent_dir = Path(rel_file).parent
        for match in _ATTRIBUTED_MOD.finditer(file_text):
            for rel_target in _PATH_STRING.findall(match[1]):
                rel_posix = norm_rel(root / parent_dir / rel_target)
                if rel_posix and rel_posix not in seen:
                    seen.add(rel_posix)
                    files.add(rel_posix)
                    pending.append(rel_posix)

    # Also own the crate's own manifest directory when it lives inside `src/.../`.
    if root_dir != Path('.') and root_dir != Path('src'):
        crate_dir = norm_rel(root / root_dir)
        if crate_dir:
            dirs.add(crate_dir + '/')

    return frozenset(files), frozenset(dirs)


def file_owner(rel_posix: str, crates: dict[str, Crate]) -> Crate | None:
    """The workspace crate owning repo-relative Rust file REL_POSIX."""
    for crate in crates.values():
        if crate.crate_root == rel_posix:
            return crate
    for crate in crates.values():
        if rel_posix in crate.owned_files:
            return crate
    best: tuple[int, Crate] | None = None
    for crate in crates.values():
        for directory in crate.owned_dirs:
            if rel_posix.startswith(directory):
                if best is None or len(directory) > best[0]:
                    best = (len(directory), crate)
    if best is not None:
        return best[1]
    parts = Path(rel_posix).parts
    if len(parts) >= 2:
        top = parts[1].removesuffix('.rs')
        for crate in crates.values():
            if top in crate.top_modules:
                return crate
    return None


def load(root: Path) -> dict[str, Crate]:
    crates = {}
    for package, (manifest, crate_root, data) in manifests(root).items():
        table = data['package']['metadata']['test-groups']
        prefixes = sorted(((prefix, group) for group, owned in table.items() for prefix in owned),
                          key=lambda item: -len(item[0]))
        member = Path(manifest).parent
        build = data['package'].get('build', 'build.rs' if (root / member / 'build.rs').is_file() else '')
        crates[package] = Crate(
            package=package, prefixes=tuple(prefixes), features=frozenset(data.get('features', {})),
            includes={group: {item.removeprefix('tests-') for item in data.get('features', {}).get(feature(group), [])
                              if item.startswith('tests-')} for group in table},
            root=root, manifest=manifest, crate_root=crate_root,
            build_script=os.path.normpath(member / build).replace(os.sep, '/') if build else '',
            library=data.get('lib', {}).get('name', package.replace('-', '_')),
        )
    return crates


def undiscovered(root: Path, crates: dict[str, Crate]) -> list[str]:
    """Manifests under src/ that list test groups but are no workspace member
    the tools read (Cargo still builds a path dependency inside the workspace)."""
    known = {crate.manifest for crate in crates.values()}
    found = []
    for path in sorted((root / 'src').rglob('Cargo.toml')):
        relative = path.relative_to(root).as_posix()
        if relative in known:
            continue
        data = tomllib.loads(path.read_text(encoding='utf-8'))
        if 'test-groups' in data.get('package', {}).get('metadata', {}):
            found.append(relative)
    return found


# The crates each of these may be built on, through any number of path
# dependencies, so an edit to any other never rebuilds it. Tests may use more.
LOW_CRATES = {
    'vera20k-values': set(),
    'vera20k-wasm-ext-abi': {'vera20k-values'},
    'vera20k-rules': {'vera20k-assets', 'vera20k-util', 'vera20k-values'},
    'vera20k-map': {'vera20k-assets', 'vera20k-rules', 'vera20k-util', 'vera20k-values'},
    'vera20k-sim-command': {'vera20k-util', 'vera20k-values'},
    'vera20k-sim-base': {'vera20k-assets', 'vera20k-map', 'vera20k-rules', 'vera20k-sim-execution',
                         'vera20k-sim-storage', 'vera20k-spatial-core', 'vera20k-util', 'vera20k-values'},
    'vera20k-net': {'vera20k-relay-protocol', 'vera20k-sim-command', 'vera20k-util', 'vera20k-values'},
}
# The renderer reads the world, never the crates that run, save or load it.
LOW_CRATES['vera20k-render'] = LOW_CRATES['vera20k-sim-base'] | {
    'vera20k-gui', 'vera20k-i18n', 'vera20k-render-voxel', 'vera20k-sim-base', 'vera20k-sim-bridge',
    'vera20k-sim-command', 'vera20k-sim-pathfinding', 'vera20k-sim-tracks', 'vera20k-sim-world',
    'vera20k-skirmish-launch', 'vera20k-ui', 'vera20k-wasm-ext-abi'}


def layer_problems(root: Path) -> list[str]:
    """The low crates whose production build reaches a crate above their layer."""
    workspace = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8')).get('workspace', {})
    shared = workspace.get('dependencies', {})
    packages: dict[str, tuple[Path, list[Path]]] = {}  # name -> (manifest, manifests it is built on)

    def read(manifest: Path) -> str:
        data = tomllib.loads(manifest.read_text(encoding='utf-8'))
        name = data['package']['name']
        if name not in packages:
            tables = [data, *data.get('target', {}).values()]
            below = []
            for key, entry in (item for table in tables for kind in ('dependencies', 'build-dependencies')
                               for item in table.get(kind, {}).items()):
                base = manifest.parent
                if isinstance(entry, dict) and entry.get('workspace'):
                    base, entry = root, shared.get(key)
                if isinstance(entry, dict) and 'path' in entry:
                    below.append((base / entry['path'] / 'Cargo.toml').resolve())
            packages[name] = manifest, below
        return name

    found = []
    # The independently built spatial leaf is intentionally outside the engine
    # workspace. It may not depend on the native engine, nor registry crates.
    leaf = root / 'spatial/crates/core/Cargo.toml'
    if leaf.is_file():
        data = tomllib.loads(leaf.read_text(encoding='utf-8'))
        if data.get('package', {}).get('name') != 'vera20k-spatial-core' or any(
            table.get(kind) for table in [data, *data.get('target', {}).values()]
            for kind in ('dependencies', 'build-dependencies', 'dev-dependencies')
        ):
            found.append('spatial/crates/core/Cargo.toml: spatial core must remain a dependency-free leaf')
    for member in workspace.get('members', []):
        manifest = root / member / 'Cargo.toml'
        if not manifest.is_file() or (name := read(manifest.resolve())) not in LOW_CRATES:
            continue
        via = {name: name}
        queue = [name]
        for package in queue:
            for below in packages[package][1]:
                if (reached := read(below)) in via:
                    continue
                via[reached] = f'{via[package]} -> {reached}'
                queue.append(reached)
                if reached not in LOW_CRATES[name]:
                    found.append(f'{(Path(member) / "Cargo.toml").as_posix()}: {name} must not be built on '
                                 f'{reached} ({via[reached]})')
    return found


def module_path(relative: Path) -> str:
    """`src/sim/combat/mod.rs` -> `sim::combat`; `src/sim/ammo.rs` -> `sim::ammo`."""
    parts = list(relative.with_suffix('').parts[1:])
    if parts and parts[-1] == 'mod':
        parts.pop()
    return '::'.join(parts)


def _matching_sources(root: Path, text: str) -> list[Path]:
    result = subprocess.run(
        ['git', '-C', str(root), 'grep', '-z', '-l', '-F', '--untracked', '--exclude-standard',
         '--no-textconv', '-e', text, '--', '*.rs'], capture_output=True)
    if result.returncode not in (0, 1) or result.stderr:
        raise ValueError('incomplete test name lookup')
    return [Path(os.fsdecode(path)) for path in result.stdout.split(b'\0') if path]


def unique_test_group(crate: Crate, name: str) -> str | None:
    """Infer a group for a single directly declared test in the working tree.

    Libtest matches substrings anywhere, including in module names. Require
    a single occurrence even counting comments, other crates and untracked
    Rust files. Never trust a previous binary's list after an edit.
    """
    if not re.fullmatch(r'[a-zA-Z_]\w*', name, re.ASCII):
        return None
    try:
        sources = _matching_sources(crate.root, name)
        if len(sources) != 1 or sources[0].parts[:1] != ('src',):
            return None
        relative, = sources
        path = crate.root / relative
        text = path.read_text(encoding='utf-8')
        test = re.search(rf'(?m)^\s*#\[test\]\s*(?:#\[ignore[^\n]*\]\s*)?fn\s+{name}\s*\(\s*\)', text)
        if text.count(name) != 1 or not test:
            return None

        # A #[path] module can live in another group's directory. Follow the
        # declaring cfg instead of guessing its ownership from the file name.
        if path.name != 'mod.rs':
            declarations = []
            for source in _matching_sources(crate.root, path.name):
                parent = crate.root / source
                body = parent.read_text(encoding='utf-8')
                for attr in _PATH_STRING.finditer(body):
                    if (attr[1].endswith(path.name)
                            and (parent.parent / attr[1]).resolve() == path.resolve()):
                        declarations.append(body[:attr.start()])
            if len(declarations) > 1:
                return None
            if declarations:
                guard = re.search(r'#\[cfg\(all\(\s*test,\s*(?:any\(\s*)?(tests_\w+)[^\]]*\)\]\s*#\[\s*$',
                                  declarations[0])
                # An unguarded #[path] may be nested inside a differently
                # gated parent. The physical filename cannot prove its group.
                if not guard:
                    return None
                return next((g for g in crate.groups if cfg_name(g) == guard[1]), None)

        # Conventional module paths, or shared helpers with individually
        # gated tests. An inferred run with no match retries the full crate.
        return crate.group_of(module_path(relative))
    except (OSError, ValueError):
        return None


def _split(arguments: str) -> list[str]:
    """Top-level comma-separated terms of a cfg argument list."""
    terms, depth, start, quoted = [], 0, 0, False
    for index, char in enumerate(arguments):
        if char == '"':
            quoted = not quoted
        elif not quoted:
            depth += char == '('
            depth -= char == ')'
            if char == ',' and depth == 0:
                terms.append(arguments[start:index])
                start = index + 1
    terms.append(arguments[start:])
    return [' '.join(term.split()) for term in terms if term.strip()]


def _conjuncts(expression: str) -> list[str] | None:
    """The `all(...)` terms of a cfg that requires `test`, else None."""
    expression = expression.strip()
    if expression == 'test':
        return ['test']
    if not (expression.startswith('all(') and expression.endswith(')')):
        return None
    terms = _split(expression[4:-1])
    return terms if 'test' in terms else None


@dataclass
class TestMod:
    path: Path
    start: int      # character span of the cfg attribute, `#` to `]`
    end: int
    line: int       # 1-based line of the attribute
    indent: str
    terms: list[str]
    shared: bool
    module: str     # full module path of the test module
    package: str

    @property
    def named(self) -> list[str]:
        """The group cfgs the attribute names: its own first, then borrowers."""
        return [name for term in self.terms if _GROUP_TERM.fullmatch(term)
                for name in re.findall(r'tests_\w+', term)]


def _attribute_end(text: str, start: int) -> int | None:
    """Index after the `]` closing the attribute whose `#` is at START."""
    depth, quoted = 0, False
    for index in range(start, len(text)):
        char = text[index]
        if char == '"':
            quoted = not quoted
        elif not quoted:
            depth += char in '[('
            depth -= char in ')]'
            if depth == 0 and char == ']':
                return index + 1
    return None


def test_modules(root: Path, crates: dict[str, Crate]) -> list[TestMod]:
    """Every `mod` item behind a cfg that requires `test`, in any crate."""
    roots = {crate.crate_root: crate.package for crate in crates.values()}
    scripts = {crate.build_script for crate in crates.values()}
    found = []
    for path in sorted((root / 'src').rglob('*.rs')):
        relative = path.relative_to(root)
        rel_posix = relative.as_posix()
        if rel_posix in scripts:
            continue
        is_root = rel_posix in roots
        if is_root:
            package, base = roots[rel_posix], ''
        else:
            crate = file_owner(rel_posix, crates)
            if crate is None:
                continue
            package, base = crate.package, module_path(relative)
        text = path.read_bytes().decode('utf-8')
        scope = InlineModules(text) if is_root else None
        for match in _ATTRIBUTE.finditer(text):
            start = match.start()
            indent = text[text.rfind('\n', 0, start) + 1:start]
            if indent.strip(' \t'):
                continue
            end = _attribute_end(text, start)
            terms = _conjuncts(text[match.end():end - 2]) if end else None
            if terms is None:
                continue
            # The item follows on this line or after further attributes and comments.
            line_end = text.find('\n', end)
            trailer = text[end:line_end if line_end >= 0 else len(text)]
            position = end
            while True:
                skipped = re.compile(r'\s*(?://[^\n]*|#\[)').match(text, position)
                if not skipped:
                    break
                if skipped.group().endswith('#['):
                    position = _attribute_end(text, skipped.end() - 2) or len(text)
                else:
                    position = skipped.end()
            name = _MOD.match(text, position)
            if not name:
                continue
            mod_base = '::'.join(name for name, _ in scope.at(start)) if scope else base
            found.append(TestMod(path, start, end, text.count('\n', 0, start) + 1, indent, terms,
                                 SHARED_MARK in trailer,
                                 f'{mod_base}::{name.group(1)}' if mod_base else name.group(1), package))
    return found


def _render(expression: str, indent: str, room: int) -> str:
    """One cfg expression as rustfmt writes it; ROOM is the columns left on its line."""
    if '(' not in expression:
        return expression
    name, arguments = expression.split('(', 1)
    terms = _split(arguments[:-1])
    flat = f'{name}({", ".join(terms)})'
    if len(', '.join(terms)) <= _ARGUMENTS_WIDTH and len(flat) <= room:
        return flat
    inner = indent + '    '
    lines = [_render(term, inner, _MAX_WIDTH - len(inner) - 1) for term in terms]
    return f'{name}(\n' + ',\n'.join(inner + line for line in lines) + f'\n{indent})'


def attribute(terms: list[str], indent: str) -> str:
    expression = terms[0] if len(terms) == 1 else f'all({", ".join(terms)})'
    return f'#[cfg({_render(expression, indent, _MAX_WIDTH - len(indent) - len("#[cfg()]"))})]'


def group_terms(mod: TestMod, own: str, borrowers: list[str] | None = None) -> list[str]:
    """MOD's cfg terms naming OWN first, then the groups that borrow it."""
    names = [own] + [name for name in (mod.named if borrowers is None else borrowers) if name != own]
    names = list(dict.fromkeys(names))
    term = names[0] if len(names) == 1 else f'any({", ".join(names)})'
    terms = [term for term in mod.terms if not _GROUP_TERM.fullmatch(term)]
    terms.insert(terms.index('test') + 1, term)
    return terms


def problems(root: Path, crates: dict[str, Crate] | None = None) -> list[str]:
    """What keeps a focused build from compiling exactly its group's tests."""
    crates = crates or load(root)
    found = [f'{manifest}: lists test groups but is not in [workspace] members'
             for manifest in undiscovered(root, crates)]
    used: dict[str, set[str]] = {package: set() for package in crates}
    for crate in crates.values():
        wanted = {feature(group) for group in crate.groups}
        declared = {name for name in crate.features if name.startswith('tests-')}
        for name in sorted(wanted - declared):
            found.append(f'{crate.package}: feature {name} is missing from [features]')
        for name in sorted(declared - wanted):
            found.append(f'{crate.package}: feature {name} has no [package.metadata.test-groups] entry')
        if wanted and FOCUS_FEATURE not in crate.features:
            found.append(f'{crate.package}: feature {FOCUS_FEATURE} is missing from [features]')
    for mod in test_modules(root, crates):
        crate = crates[mod.package]
        if not crate.prefixes:
            continue
        where = f'{mod.path.relative_to(root).as_posix()}:{mod.line}'
        group = crate.group_of(mod.module)
        if group is None:
            found.append(f'{where}: no test group owns {mod.module}; add a prefix to {crate.manifest}')
            continue
        used[mod.package].add(group)
        known = {cfg_name(name) for name in crate.groups}
        if mod.shared:
            if mod.named:
                found.append(f'{where}: shared test module {mod.module} also names a group')
        elif mod.named[:1] != [cfg_name(group)] or not set(mod.named) <= known:
            found.append(f'{where}: test module {mod.module} belongs to {cfg_name(group)} but names '
                         f'{", ".join(mod.named) or "no group"}; run python -m tools.group_tests tag')
    for crate in crates.values():
        for group in sorted(set(crate.groups) - used[crate.package]):
            found.append(f'{crate.package}: test group {group} owns no test module')
    return found


def rewrite(edits: list[tuple[TestMod, str]]) -> int:
    """Replace each module's cfg attribute with new text; returns how many changed."""
    changed = 0
    by_file: dict[Path, list[tuple[TestMod, str]]] = {}
    for mod, text in edits:
        by_file.setdefault(mod.path, []).append((mod, text))
    for path, items in by_file.items():
        source = path.read_bytes().decode('utf-8')
        result = source
        for mod, text in sorted(items, key=lambda item: -item[0].start):
            changed += result[mod.start:mod.end] != text
            result = result[:mod.start] + text + result[mod.end:]
        if result != source:
            path.write_bytes(result.encode('utf-8'))
    return changed


def tag(root: Path, crates: dict[str, Crate] | None = None) -> int:
    """Write each test module's group cfg; returns how many attributes changed."""
    crates = crates or load(root)
    edits = []
    for mod in test_modules(root, crates):
        crate = crates[mod.package]
        group = crate.group_of(mod.module)
        if group is None or mod.shared:
            continue
        known = {cfg_name(name) for name in crate.groups}
        borrowers = [name for name in mod.named if name in known]
        edits.append((mod, attribute(group_terms(mod, cfg_name(group), borrowers), mod.indent)))
    return rewrite(edits)


def lend(root: Path, module: str, group: str, crates: dict[str, Crate] | None = None) -> None:
    """Let GROUP's focused build compile test module MODULE too; `all` is every test build."""
    crates = crates or load(root)
    found = [mod for mod in test_modules(root, crates) if mod.module == module]
    if len(found) != 1:
        raise ValueError(f'{len(found)} test modules are named {module}; give the full module path')
    mod = found[0]
    crate = crates[mod.package]
    own = crate.group_of(module)
    if own is None or (group != 'all' and group not in crate.groups):
        raise ValueError(f'{crate.package} has no test group for {module if own is None else group}')
    if mod.shared:
        return
    if group == 'all':
        plain = [term for term in mod.terms if not _GROUP_TERM.fullmatch(term)]
        rewrite([(mod, f'{attribute(plain, mod.indent)} {SHARED_MARK}')])
    else:
        rewrite([(mod, attribute(group_terms(mod, cfg_name(own), mod.named + [cfg_name(group)]), mod.indent))])


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('command', choices=('check', 'tag', 'list', 'lend'))
    parser.add_argument('lend', nargs='*', metavar='MODULE GROUP', help='for lend: test module path, group')
    options = parser.parse_args(argv)
    if len(options.lend) != (2 if options.command == 'lend' else 0):
        parser.error('lend takes a test module path and a group; the other commands take nothing')
    root = Path(__file__).resolve().parents[1]
    crates = load(root)
    if options.command == 'lend':
        try:
            lend(root, *options.lend, crates=crates)
        except ValueError as error:
            print(error, file=sys.stderr)
            return 2
    if options.command == 'tag':
        print(f'{tag(root, crates)} test module attributes changed')
    if options.command == 'list':
        counts: dict[tuple[str, str | None], int] = {}
        for mod in test_modules(root, crates):
            group = None if mod.shared else crates[mod.package].group_of(mod.module)
            counts[mod.package, group] = counts.get((mod.package, group), 0) + 1
        for crate in crates.values():
            for group in crate.groups:
                owned = ', '.join(prefix for prefix, name in sorted(crate.prefixes) if name == group)
                print(f'{crate.package:20} {group:22} {counts.get((crate.package, group), 0):5}  {owned}')
            print(f'{crate.package:20} {"(shared)":22} {counts.get((crate.package, None), 0):5}')
        return 0
    found = problems(root, crates) + layer_problems(root)
    for problem in found:
        print(problem, file=sys.stderr)
    return 1 if found else 0


if __name__ == '__main__':
    raise SystemExit(main())
