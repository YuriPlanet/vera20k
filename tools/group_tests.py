"""Test groups: which test modules a focused test run compiles.

Each workspace crate lists its groups in its Cargo.toml: a `tests-<group>`
feature and, under `[package.metadata.test-groups]`, the module path prefixes
the group owns. A test module carries its group's cfg,
`#[cfg(all(test, tests_<group>))]`; the crate's build script switches every
group on unless the `test-focus` feature narrows the build to the named ones
(src/test_group_cfgs.rs). tools.cargo_run picks the group from a test filter.
In a crate of two or more groups, a test that every test build would compile
(one in a shared test module) carries its own group's cfg, `#[cfg(tests_<group>)]`,
and no test's own cfg names another group. The checks walk each crate's module
tree as rustc does, `#[path]` and `include!` too.
See tools/README.md ("Test groups"). Standard library only; Python >= 3.11.

    python -m tools.group_tests check    every test module, and every test a shared
                                         module holds, names its own group
    python -m tools.group_tests tag      write those group cfgs
    python -m tools.group_tests list     groups, prefixes and test module counts
    python -m tools.group_tests lend MODULE GROUP
                                         let GROUP's build compile test module MODULE
                                         too; GROUP `all` is every test build
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass, field
import os
from pathlib import Path
import re
import sys
import tomllib

# The workspace crates whose manifests carry `[package.metadata.test-groups]`,
# found from the root manifest's package and `[workspace] members`.
FOCUS_FEATURE = 'test-focus'
# A test module that code outside every group uses keeps a cfg without a group
# and says so on the same line.
SHARED_MARK = '// shared by test groups'

_ATTRIBUTE = re.compile(r'^([ \t]*)#\[cfg\(', re.M)
_MOD = re.compile(r'\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]')
_TOP_MOD = re.compile(r'^(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]', re.M)
_MOD_DECL_IN_ROOT = re.compile(
    r'((?:^[ \t]*#\[[^\]]*\][ \t]*\n)*)[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])',
    re.M,
)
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
    package: str
    top_modules: frozenset[str]
    prefixes: tuple[tuple[str, str], ...]  # (module path prefix, group), longest first
    features: frozenset[str]
    manifest: str = ''      # relative to the checkout
    crate_root: str = ''    # the library's root file, relative to the checkout
    build_script: str = ''  # relative to the checkout; empty without one
    library: str = ''       # the library target's name, as Cargo names it
    owned_files: frozenset[str] = frozenset()  # exact repo-relative .rs files owned by this crate
    owned_dirs: frozenset[str] = frozenset()   # repo-relative directory prefixes (trailing `/`) owned by this crate

    @property
    def groups(self) -> list[str]:
        return sorted({group for _, group in self.prefixes})

    def group_of(self, module_path: str) -> str | None:
        """The group owning a module path: its longest listed prefix (plain text)."""
        return next((group for prefix, group in self.prefixes if module_path.startswith(prefix)), None)

    def groups_for_filter(self, text: str) -> list[str]:
        """The groups holding the tests whose path starts with a filter.

        Empty when the filter names no group: libtest matches a filter anywhere
        in a test's path, so one counts only when it starts with a listed prefix.
        """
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
        data = tomllib.loads((root / manifest).read_text(encoding='utf-8'))
        package = data.get('package', {})
        if 'test-groups' not in package.get('metadata', {}):
            continue
        library = Path(member) / data.get('lib', {}).get('path', 'src/lib.rs')
        found[package['name']] = (manifest.as_posix(), library.as_posix(), data)
    return found


def _enclosing_inline_mods_with_paths(text: str, offset: int) -> list[tuple[str, str | None]]:
    """(name, explicit_path) of open inline `mod <name> {` blocks containing OFFSET."""
    stack: list[tuple[int, str, str | None]] = []
    depth = 0
    pos = 0
    mod_open = re.compile(r'((?:^[ \t]*#\[[^\]]*\][ \t]*\n)*)[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*\{', re.M)
    while pos < offset:
        ch = text[pos]
        if ch == '/' and pos + 1 < offset and text[pos + 1] == '/':
            nl = text.find('\n', pos)
            pos = offset if nl < 0 else nl + 1
            continue
        if ch == '"':
            pos += 1
            while pos < offset and text[pos] != '"':
                pos += 2 if text[pos] == '\\' else 1
            pos += 1
            continue
        match = mod_open.match(text, pos)
        if match and match.end() <= offset:
            depth += 1
            paths = _PATH_STRING.findall(match.group(1))
            stack.append((depth, match.group(2), paths[-1] if paths else None))
            pos = match.end()
            continue
        if ch == '{':
            depth += 1
        elif ch == '}':
            if stack and stack[-1][0] == depth:
                stack.pop()
            depth = max(0, depth - 1)
        pos += 1
    return [(name, explicit) for _, name, explicit in stack]


def _enclosing_inline_mods(text: str, offset: int) -> list[str]:
    """Names of open inline `mod <name> {` blocks containing byte/char OFFSET."""
    return [name for name, _ in _enclosing_inline_mods_with_paths(text, offset)]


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

    for match in _MOD_DECL_IN_ROOT.finditer(text):
        attrs, name, kind = match.group(1), match.group(2), match.group(3)
        if kind != ';':
            continue
        enclosing = _enclosing_inline_mods_with_paths(text, match.start(2))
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
        parent_dir = Path(rel_file).parent
        for match in _MOD_DECL_IN_ROOT.finditer(file_text):
            attrs, kind = match.group(1), match.group(3)
            if kind != ';':
                continue
            for rel_target in _PATH_STRING.findall(attrs):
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
        root_text = (root / crate_root).read_text(encoding='utf-8')
        owned_files, owned_dirs = _root_ownership(root, crate_root, root_text)
        crates[package] = Crate(
            package, frozenset(_TOP_MOD.findall(root_text)),
            tuple(prefixes), frozenset(data.get('features', {})), manifest, crate_root,
            os.path.normpath(member / build).replace(os.sep, '/') if build else '',
            data.get('lib', {}).get('name', package.replace('-', '_')),
            owned_files, owned_dirs)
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


def module_path(relative: Path) -> str:
    """`src/sim/combat/mod.rs` -> `sim::combat`; `src/sim/ammo.rs` -> `sim::ammo`."""
    parts = list(relative.with_suffix('').parts[1:])
    if parts and parts[-1] == 'mod':
        parts.pop()
    return '::'.join(parts)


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
        for match in _ATTRIBUTE.finditer(text):
            start = match.end(1)
            end = _attribute_end(text, start)
            terms = _conjuncts(text[match.end():end - 2]) if end else None
            if terms is None:
                continue
            # The item follows on this line or after further attributes and comments.
            rest = text[end:]
            line_end = rest.find('\n')
            trailer = (rest if line_end < 0 else rest[:line_end]).rstrip('\r')
            position = 0
            while True:
                skipped = re.compile(r'\s*(?://[^\n]*|#\[)').match(rest, position)
                if not skipped:
                    break
                if skipped.group().endswith('#['):
                    position = _attribute_end(rest, skipped.end() - 2) or len(rest)
                else:
                    position = skipped.end()
            name = _MOD.match(rest, position)
            if not name:
                continue
            mod_base = '::'.join(_enclosing_inline_mods(text, start)) if is_root else base
            found.append(TestMod(path, start, end, text.count('\n', 0, start) + 1, match.group(1), terms,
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


# Test functions that every test build of their crate compiles: those in a shared
# or test-support module, or in a module no test cfg gates. Each carries its own
# group's cfg, so another group's build compiles the module's helpers without its
# tests. Finding them walks each crate's module tree from its root.

# Every branch starts with one fixed character, so the regex engine skips the rest
# of the text in C. A raw or byte string is found at its quote (see _scan).
_TOKEN = re.compile(
    r'//[^\n]*'
    r'|/\*'
    r'|"'
    r"|'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|[^\n])|[^\\'\n])'"
    r'|#!?\['
    r'|mod\s+([A-Za-z_]\w*)\s*([;{])'
)
# Inside an inline module its braces count too, to find where it ends.
_TOKEN_IN_MODULE = re.compile(_TOKEN.pattern + r'|[{}]')
# A file that splices another in with `include!` is scanned for that too.
_INCLUDE = r'|include!\s*\(\s*"([^"\\\n]+)"\s*\)'
_TOKEN_WITH_INCLUDE = re.compile(_TOKEN.pattern + _INCLUDE)
_TOKEN_IN_MODULE_WITH_INCLUDE = re.compile(_TOKEN_IN_MODULE.pattern + _INCLUDE)
_GROUP_NAME = re.compile(r'\btests_\w+')
_STRING_REST = re.compile(r'(?:\\.|[^"\\])*"', re.S)
_BETWEEN_ATTRIBUTES = re.compile(r'(?:\s+|//[^\n]*)*')
_ITEM_MOD = re.compile(r'(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*([;{])')
_ITEM_FN = re.compile(
    r'(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:async|const|unsafe|extern\s+"[^"]*")\s+)*fn\s+([A-Za-z_]\w*)')
_PATH_ATTRIBUTE = re.compile(r'path\s*=\s*"([^"]+)"')
_BLOCK_EDGE = re.compile(r'/\*|\*/')


@dataclass
class _Module:
    name: str
    cfgs: list[str]     # the expressions of its `#[cfg(...)]` attributes
    path: str | None    # its first `#[path = "..."]`, the one rustc reads
    shared: bool        # its cfg line carries SHARED_MARK
    start: int = 0      # where its declaration starts


@dataclass
class _Test:
    start: int          # the `#` of its `#[test]`
    indent: str | None  # the indentation before `#[test]`, None when other text precedes it
    cfgs: list[str]
    name: str
    enclosing: list[_Module]  # the inline modules around it, outermost first
    cfg_spans: list[tuple[int, int]] = field(default_factory=list)  # each cfg attribute, `#` to `]`


def _identifier_tail(text: str, index: int) -> bool:
    """Whether the `r` at INDEX ends a longer identifier rather than starting a raw string
    (`br"` is a raw byte string, `cr"` a raw C string)."""
    before = text[index - 1] if index else ''
    if before in ('b', 'c'):
        before = text[index - 2] if index > 1 else ''
    return before.isalnum() or before == '_'


def _bracket_end(text: str, start: int) -> int | None:
    """Index after the bracket that closes the one at START, skipping string literals."""
    depth = 0
    index = start
    while index < len(text):
        char = text[index]
        if char == '"':
            rest = _STRING_REST.match(text, index + 1)
            if rest is None:
                return None
            index = rest.end()
            continue
        if char in '[({':
            depth += 1
        elif char in '])}':
            depth -= 1
            if depth == 0:
                return index + 1
        index += 1
    return None


def _scan(text: str) -> tuple[list[tuple[_Module, list[_Module]]], list[_Test], list[tuple[str, list[_Module]]]]:
    """The file modules TEXT declares (each with the inline modules around it), its
    test functions, and the files it splices in with `include!` (each with the inline
    modules around it). Comments and literals are skipped, not parsed as code."""
    declared, tests, included = [], [], []
    # The blocks open around the scan from the outermost inline module in: each an
    # inline module's body, or None for any other block. Outside every inline
    # module no brace matters, and none is counted.
    stack: list[_Module | None] = []
    position = 0
    tokens = ((_TOKEN_WITH_INCLUDE, _TOKEN_IN_MODULE_WITH_INCLUDE) if 'include!' in text
              else (_TOKEN, _TOKEN_IN_MODULE))
    while match := tokens[bool(stack)].search(text, position):
        token = match.group()
        position = match.end()
        first = token[0]
        if token.startswith('//') or first == "'":
            continue
        if token == '/*':
            depth = 1
            while depth and (edge := _BLOCK_EDGE.search(text, position)):
                depth += 1 if edge.group() == '/*' else -1
                position = edge.end()
            if depth:
                break
        elif first == '"':
            # `r"`, `r#"`, `br##"` open a raw string: no escapes, closed by `"` and as many `#`.
            begin = match.start()
            while begin and text[begin - 1] == '#':
                begin -= 1
            hashes = match.start() - begin
            raw = begin and text[begin - 1] == 'r' and not _identifier_tail(text, begin - 1)
            if raw:
                close = text.find('"' + '#' * hashes, position)
                position = len(text) if close < 0 else close + 1 + hashes
            else:
                rest = _STRING_REST.match(text, position)
                position = rest.end() if rest else len(text)
        elif first == '{':
            stack.append(None)
        elif first == '}':
            if stack:
                stack.pop()
        elif first in 'mi':
            if match.start() and (text[match.start() - 1].isalnum() or text[match.start() - 1] == '_'):
                position = match.start() + 1
                continue
            if first == 'i':
                included.append((match.group(3), [entry for entry in stack if entry is not None]))
                continue
            module = _Module(match.group(1), [], None, False, match.start())
            if match.group(2) == '{':
                stack.append(module)
            else:
                declared.append((module, [entry for entry in stack if entry is not None]))
        else:  # an attribute
            if text.startswith('#![', match.start()):
                position = _bracket_end(text, match.start() + 2) or len(text)
                continue
            # A run of outer attributes, then the item they belong to.
            attributes = []  # (start, end, inner text, rest of its line)
            cursor = match.start()
            while text.startswith('#[', cursor):
                end = _bracket_end(text, cursor + 1)
                if end is None:
                    return declared, tests, included
                line_end = text.find('\n', end)
                attributes.append((cursor, end, text[cursor + 2:end - 1].strip(),
                                   text[end:len(text) if line_end < 0 else line_end]))
                cursor = _BETWEEN_ATTRIBUTES.match(text, end).end()
            position = cursor
            cfg_attributes = [(start, end, inner[4:-1]) for start, end, inner, _ in attributes
                              if inner.startswith('cfg(') and inner.endswith(')')]
            cfgs = [cfg for _, _, cfg in cfg_attributes]
            item = _ITEM_MOD.match(text, cursor)
            if item:
                paths = [found.group(1) for _, _, inner, _ in attributes
                         if (found := _PATH_ATTRIBUTE.fullmatch(inner))]
                module = _Module(item.group(1), cfgs, paths[0] if paths else None,
                                 any(SHARED_MARK in rest for _, _, inner, rest in attributes if inner.startswith('cfg(')),
                                 match.start())
                position = item.end()
                if item.group(2) == '{':
                    stack.append(module)
                else:
                    declared.append((module, [entry for entry in stack if entry is not None]))
                continue
            marks = [start for start, _, inner, _ in attributes if inner == 'test']
            if marks:
                line_start = text.rfind('\n', 0, marks[0]) + 1
                before = text[line_start:marks[0]]
                name = _ITEM_FN.match(text, cursor)
                tests.append(_Test(marks[0], before if not before.strip() else None, cfgs,
                                   name.group(1) if name else '?', [entry for entry in stack if entry is not None],
                                   [(start, end) for start, end, _ in cfg_attributes]))
    return declared, tests, included


def _module_files(root: Path, crate: Crate):
    """Each file of CRATE's module tree, as (path relative to ROOT, module path, the
    modules above it from the crate root down, text, test functions), and each
    module declaration no file answers. A file that `include!` splices into a module
    counts as part of that module."""
    found, missing, seen = [], [], set()

    def read(relative: Path, module: str, above: list[_Module]):
        seen.add(relative)
        text = (root / relative).read_bytes().decode('utf-8')
        declared, tests, included = (_scan(text) if 'mod' in text or '#[test]' in text or 'include!' in text
                                     else ([], [], []))
        found.append((relative, module, above, text, tests))
        for name, enclosing in included:
            spliced = Path(os.path.normpath(relative.parent / name))
            if spliced not in seen and (root / spliced).is_file():
                read(spliced, '::'.join(part for part in (module, *(entry.name for entry in enclosing)) if part),
                     [*above, *enclosing])
        return text, declared

    def visit(relative: Path, module: str, mod_rs: bool, above: list[_Module]):
        text, declared = read(relative, module, above)
        own = relative.parent if mod_rs else relative.parent / relative.stem
        for node, enclosing in declared:
            child = '::'.join(part for part in (module, *(entry.name for entry in enclosing), node.name) if part)
            # An inline module's `#[path]` names the directory of the modules in it: from
            # this file's directory for the outermost, from the enclosing one's inside.
            base = own
            for index, entry in enumerate(enclosing):
                base = (base if index else relative.parent) / entry.path if entry.path else base / entry.name
            chain = [*above, *enclosing, node]
            if node.path:
                candidates = [(base if enclosing else relative.parent) / node.path]
            else:
                candidates = [base / f'{node.name}.rs', base / node.name / 'mod.rs']
            target = next((Path(os.path.normpath(path)) for path in candidates if (root / path).is_file()), None)
            if target is None:
                missing.append((relative, text.count('\n', 0, node.start) + 1, child,
                                Path(os.path.normpath(candidates[0]))))
            elif target not in seen:
                visit(target, child, bool(node.path) or target.name == 'mod.rs', chain)

    visit(Path(crate.crate_root), '', True, [])
    return found, missing


@dataclass
class MisgroupedTest:
    path: Path          # absolute
    start: int          # the `#` of its `#[test]`
    line: int
    indent: str | None
    test: str           # the test's path, as libtest names it
    group: str          # the cfg of the group that owns it
    package: str
    names: list[str]    # the group cfgs its own attributes name now; none means it needs one
    fix: tuple[int, int, str] | None = None  # a span of the file and its new text, when NAMES is wrong


# Folders whose tests need not carry their groups yet: the client's get theirs as it
# is split into crates. Drop an entry once `tag` has run there.
UNGROUPED_TESTS_ALLOWED_UNDER = ('src/app/',)


def _own_group_fix(text: str, test: _Test, want: str, chain_names: list[str]) -> tuple[int, int, str] | None:
    """The edit that makes TEST's one group cfg attribute name WANT: removing it when
    the module around the test already names WANT and the attribute names nothing else,
    else replacing the group it names. None when the attribute is not that simple."""
    spans = [(start, end) for (start, end), cfg in zip(test.cfg_spans, test.cfgs) if _GROUP_NAME.search(cfg)]
    names = [name for cfg in test.cfgs for name in _GROUP_NAME.findall(cfg)]
    if len(spans) != 1 or len(names) != 1:
        return None
    start, end = spans[0]
    attribute_text = text[start:end]
    if want in chain_names and attribute_text.replace(' ', '') == f'#[cfg({names[0]})]':
        line_start = text.rfind('\n', 0, start) + 1
        line_end = text.find('\n', end)
        line_end = len(text) if line_end < 0 else line_end + 1
        if not text[line_start:start].strip() and not text[end:line_end].strip():
            return line_start, line_end, ''
        return start, len(text) - len(text[end:].lstrip(' \t')), ''
    return start, end, _GROUP_NAME.sub(want, attribute_text, count=1)


def misgrouped_tests(root: Path, crates: dict[str, Crate]) -> tuple[list[MisgroupedTest], list[str], list[str]]:
    """Test functions whose own cfg does not name their group: those that every test
    build of their crate compiles (in a shared module or one no test cfg gates) and
    those whose own cfg names another group. Then the tests that two crates compile in
    different groups (no one cfg serves both, so `tag` leaves them alone), and the
    module declarations no file answers. A crate with one group compiles it in every
    focused build already, so its tests need no group of their own."""
    found: dict[tuple[Path, int], MisgroupedTest] = {}
    # Per test, each crate that compiles it: (package, its group's cfg, whether that
    # crate's builds need the test's own cfg to name it).
    seen_by: dict[tuple[Path, int], list[tuple[str, str | None, bool]]] = {}
    places: dict[tuple[Path, int], tuple[str, int, str]] = {}
    missing = []
    for crate in crates.values():
        known = {cfg_name(name) for name in crate.groups}
        files, unresolved = _module_files(root, crate)
        missing += [f'{relative.as_posix()}:{line}: module {module} of {crate.package} has no file '
                    f'{target.as_posix()}; group_tests cannot see its tests'
                    for relative, line, module, target in unresolved]
        for relative, module, above, text, tests in files:
            exempt = relative.as_posix().startswith(UNGROUPED_TESTS_ALLOWED_UNDER)
            for test in tests:
                path = '::'.join(part for part in (module, *(node.name for node in test.enclosing), test.name)
                                 if part)
                group = crate.group_of(path)
                want = cfg_name(group) if group else None
                key = (root / relative, test.start)
                line = text.count('\n', 0, test.start) + 1
                places.setdefault(key, (relative.as_posix(), line, path))
                names = [name for cfg in test.cfgs for name in _GROUP_NAME.findall(cfg)]
                chain = [*above, *test.enclosing]
                named = [node for node in chain if any(_GROUP_TERM.search(cfg) for cfg in node.cfgs)]
                gated = [node for node in chain if any(_conjuncts(cfg) is not None for cfg in node.cfgs)]
                # Its own cfg chooses the build when it names a group, or when nothing
                # around it does and no group-gated test module holds it.
                own_chooses = bool(names) or not (named or (gated and not gated[-1].shared))
                seen_by.setdefault(key, []).append((crate.package, want, own_chooses and len(crate.groups) > 1))
                if len(crate.groups) < 2 or exempt or want is None or not own_chooses:
                    continue
                if names and want in names and set(names) <= known:
                    continue
                chain_names = [name for cfg in named[-1].cfgs for name in _GROUP_NAME.findall(cfg)] if named else []
                found.setdefault(key, MisgroupedTest(
                    key[0], test.start, line, test.indent, path, want, crate.package, names,
                    _own_group_fix(text, test, want, chain_names) if names else None))
    conflicts = {}
    for key, crates_seen in seen_by.items():
        wants = {want for _, want, _ in crates_seen}
        if len(crates_seen) > 1 and len(wants) > 1 and any(needs for _, _, needs in crates_seen):
            relative, line, path = places[key]
            (first, first_want, _), (second, second_want, _) = [
                next(entry for entry in crates_seen if entry[1] == want) for want in
                list(dict.fromkeys(want for _, want, _ in crates_seen))[:2]]
            conflicts[key] = (f'{relative}:{line}: test {path} belongs to {first_want or "no group"} in {first} and '
                              f'to {second_want or "no group"} in {second}; move it to a file one crate compiles')
    return ([test for key, test in found.items() if key not in conflicts], list(conflicts.values()),
            list(dict.fromkeys(missing)))


def _tag_tests(tests: list[MisgroupedTest]) -> int:
    """Write the group cfg of each test that has none above its `#[test]`, and make a
    wrong own group cfg name the right group; returns how many tests changed. A cfg
    too involved to rewrite is left for `check` to report."""
    by_file: dict[Path, list[MisgroupedTest]] = {}
    for test in tests:
        if not test.names or test.fix is not None:
            by_file.setdefault(test.path, []).append(test)
    for path, items in by_file.items():
        text = path.read_bytes().decode('utf-8')
        newline = '\r\n' if '\r\n' in text else '\n'
        edits = []
        for test in items:
            if test.fix is not None:
                edits.append(test.fix)
            elif test.indent is None:
                edits.append((test.start, test.start, f'#[cfg({test.group})] '))
            else:
                begin = test.start - len(test.indent)
                edits.append((begin, begin, f'{test.indent}#[cfg({test.group})]{newline}'))
        for start, end, replacement in sorted(edits, key=lambda edit: -edit[0]):
            text = text[:start] + replacement + text[end:]
        path.write_bytes(text.encode('utf-8'))
    return sum(len(items) for items in by_file.values())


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
    tests, conflicts, missing = misgrouped_tests(root, crates)
    for test in tests:
        where = f'{test.path.relative_to(root).as_posix()}:{test.line}: test {test.test}'
        if not test.names:
            found.append(f'{where} compiles in every test build of {test.package}; give it {test.group}: '
                         'run python -m tools.group_tests tag')
        else:
            found.append(f'{where} belongs to {test.group} but its cfg names {", ".join(test.names)}; '
                         + ('run python -m tools.group_tests tag' if test.fix else 'fix that cfg by hand'))
    return found + conflicts + missing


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
    """Write each test module's group cfg, then the cfg of each test that every test
    build would compile; returns how many attributes changed."""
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
    changed = rewrite(edits)
    # Then the tests a shared module still compiles in every build (modules may have moved).
    return changed + _tag_tests(misgrouped_tests(root, crates)[0])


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
        print(f'{tag(root, crates)} test group attributes changed')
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
    found = problems(root, crates)
    for problem in found:
        print(problem, file=sys.stderr)
    return 1 if found else 0


if __name__ == '__main__':
    raise SystemExit(main())
