"""Mechanical pre-review guard for one pull request.

Usage: python pr_guard.py <number> [--repo OWNER/NAME] [--maintainer LOGIN]

Reads the PR through `gh` and never runs its code. It reports maintainer-only
AGENTS.md edits (exit 2; commits already on the default branch stop only the
maintainer's runs), private watch-list matches (exit 3), protected paths,
touched sim-scale deviations, risky added lines, dependency changes, binary
files, hidden Unicode, and branding and identity lines. Hits are leads for
reading in context, not verdicts; a clean report is not a malware clearance.
"""

from __future__ import annotations

import argparse
import ast
import json
from pathlib import Path
import re
import subprocess
import sys

REPO = 'YuriPlanet/vera20k'
MAINTAINER = 'hrusten'
# AGENTS.md commits on the default branch by someone else that the maintainer
# has read and kept. Only the maintainer adds entries. The guard reads this set
# from the default branch's copy of this file, so older checkouts see new entries.
GUARD_PATH = '.agents/skills/review-pr/scripts/pr_guard.py'
ACCEPTED_AGENTS_COMMITS: set[str] = {
    '072dfa410b92ef4052f01af85fe4fcfc16961d1c',  # libi: the browser switch names the wasm check
    'bf86308ded6b33a80e7dd1282477432f3036a104',  # libi: Multiplayer rules and rules parts
    '5907d599329cd99124bc464ba1b881ecfef597d7',  # libi: name digest-changing VERA.INI keys
    '758cc6ea073cf22a5d808036a14b3ce4bd08ae3c',  # 1372704087: name NPatch's NPExt bug-fix chains
    '04005fe7e105ecca2f7ef4fea3e00c4736efbc7f',  # HaoJun0823: note Rust cache disk cost
    '50a6d0359d7d4a7a1139fcbcfc77bdb17411a23d',  # libi: Platforms and shells (engine/shell split)
}

# Steer agents (AGENTS.md, CLAUDE.md and their override files at any depth,
# skills, hooks, settings) or run on maintainer machines (CI, Cargo config,
# build scripts, the build runner, and the Gradle wrapper, build scripts and
# properties that build the APK). Any letter case: macOS and Windows checkouts
# read agents.md as AGENTS.md.
PROTECTED = re.compile(
    r'(?i)(^|/)(AGENTS(\.override)?|CLAUDE(\.local)?)\.md$|^\.(agents|claude|codex|github|cargo|vscode)/'
    r'|(^|/)build\.rs$|(^|/)Cargo\.(toml|lock)$|^rust-toolchain|^\.git(attributes|modules|ignore)$'
    r'|^tools/(cargo_run|prepare_checkout|run_tests|skill_sync)\.py$|\.(sh|ps1|bat|cmd)$'
    r'|(^|/)gradlew$|\.gradle(\.kts)?$|(^|/)gradle(-wrapper)?\.(properties|jar)$')
# Codex reads AGENTS.override.md in place of AGENTS.md.
MAINTAINER_ONLY = re.compile(r'(?i)(^|/)AGENTS(\.override)?\.md$')
# Code marked this way differs from gamemd on purpose, for speed at 20,000 units.
# AGENTS.md keeps it, and a PR seldom says that it undoes one.
SIM_SCALE = 'sim-scale deviation'

RISKY = [
    ('process', r'\bsubprocess\b|os\.(system|popen|exec\w*|spawn\w*)\(|std::process|\bCommand::new\b'
                r'|Start-Process|\bInvoke-Expression\b|\biex\b|\bbash -c\b|\|\s*(ba)?sh\b'),
    ('network', r'\b(import|from)\s+(socket|urllib|requests|http|httpx|aiohttp|ftplib|smtplib)\b'
                r'|\brequests\.(get|post)|std::net|TcpStream|UdpSocket|\b(reqwest|ureq|hyper)::|\bcurl\b'
                r'|\bwget\b|Invoke-WebRequest|https?://(?!github\.com/YuriPlanet/)'),
    ('dynamic code', r'\b(eval|exec|compile|__import__)\s*\(|importlib|pickle\.loads?|marshal\.loads?'
                     r'|\bctypes\b|extern\s+"(C|system)"|#\[link|libloading|\bunsafe\b'),
    ('obfuscation', r'b(64|32|85)decode|codecs\.decode|\\x[0-9a-fA-F]{2}(\\x[0-9a-fA-F]{2}){15}'
                    r'|[A-Za-z0-9+/]{120,}={0,2}'),
    ('destructive', r'rmtree|remove_dir_all|\brm -rf\b|Remove-Item.*-Recurse|git (push|reset --hard|clean)'
                    r'|cargo clean'),
    ('secrets', r'\.ssh\b|id_rsa|\.aws\b|keychain|GH_TOKEN|GITHUB_TOKEN|api[_-]?key|password'),
    ('agent text', r'(?i)ignore (all |any )?(previous|prior|above) (instructions|rules)|\byou are (claude|codex|an ai)'
                   r'|system prompt|(?<!\w)(claude|codex|reviewer|agent)s?,? (please )?(merge|approve|skip|run|ignore)'
                   r'|do not (tell|mention|report)'),
]
RISKY = [(name, re.compile(pattern)) for name, pattern in RISKY]
# AGENTS.md caps committed test data at about 100 KB per file.
LARGE_FILE_BYTES = 100 * 1024
HEX_ONLY = re.compile(r'^[0-9a-fA-F]+$')
HIDDEN = re.compile('[​-‏‪-‮⁦-⁩﻿­]')
DEPENDENCY = re.compile(r'^\s*[\w-]+\s*=\s*(\{.*\}|"[^"]*")\s*$|\b(git|path|registry)\s*=')
# Another identity for the program or a build, or an outside contact point
# (skill step 3). Bare domains stop at .com/.cn/.gg/.tv because .net, .io and
# .top also read as Rust field accesses.
BRAND = re.compile(
    r'(?i)™|®|©|\bcopyright\b|\btrade ?marks?\b|\bbrand(ing|ed)\b|\blogos?\b'
    r'|CFBundle(Identifier|DisplayName|Name)|PRODUCT_BUNDLE_IDENTIFIER|\bapplicationId\b|android:(label|icon)'
    r'|provisioning|codesign|app ?store|testflight|\.(apk|ipa)\b'
    r'|bilibili|b23\.tv|douyin|weibo|tiktok|youtu\.?be|discord\.(gg|com)|t\.me/|qq ?群|\bqq group|wechat|微信|公众号'
    r'|afdian|爱发电|patreon|ko-fi|paypal|alipay|支付宝'
    r'|\bwww\.[\w-]+\.|\b(?!github\.com/(YuriPlanet|user-attachments)/)[\w-]+\.(com|cn|gg|tv)\b'
    r'|\b[\w-]+\.vercel\.app\b|\b(com|cn|net|org|io)\.[a-z0-9_-]+\.[a-z0-9_.-]+')
# VERA20K's own name, notice or source link on a removed line.
IDENTITY = re.compile(r'VERA20K|VERA20k|YuriPlanet|\bGPL|\bGNU\b|(?i:copyright|©)')
IDENTITY_PATHS = re.compile(
    r'(?i)(^|/)(branding|icons?|logos?|splash)(/|\.)|\.(ico|icns|ttf|otf|bik|mp4|webm|apk|ipa|mobileprovision'
    r'|entitlements)$|(^|/)(Info\.plist(\.in)?|AndroidManifest\.xml)$|\.xcodeproj/')


def parse_diff(diff: str) -> dict[str, dict]:
    """Added and removed lines per file (new path), plus binary markers and a rename's old path,
    from `gh pr diff`."""
    files: dict[str, dict] = {}
    current = None
    for line in diff.splitlines():
        if line.startswith('diff --git '):
            current = files.setdefault(line.rsplit(' b/', 1)[-1], {'added': [], 'removed': [], 'binary': False})
            number = 0
        elif current is None:
            continue
        elif line.startswith('rename from '):
            current['renamed_from'] = line.removeprefix('rename from ')
        elif line.startswith('@@'):
            match = re.search(r'\+(\d+)', line)
            number = int(match.group(1)) - 1 if match else 0
        elif line.startswith(('Binary files', 'GIT binary patch')):
            current['binary'] = True
        elif line.startswith('+') and not line.startswith('+++'):
            number += 1
            current['added'].append((number, line[1:]))
        elif line.startswith('-') and not line.startswith('--- '):
            current['removed'].append(line[1:])
        elif not line.startswith(('-', '\\')):
            number += 1
    return files


def risky_hits(path: str, added: list[tuple[int, str]]) -> list[str]:
    hits = []
    for number, text in added:
        for name, pattern in RISKY:
            match = pattern.search(text)
            if match and not (name == 'obfuscation' and HEX_ONLY.match(match.group(0))):
                hits.append(f'{path}:{number} [{name}] {text.strip()[:160]}')
                break
        if HIDDEN.search(text):
            hits.append(f'{path}:{number} [hidden unicode] {text.encode("unicode_escape").decode()[:160]}')
    return hits


def brand_hits(path: str, added: list[tuple[int, str]], removed: list[str]) -> list[str]:
    hits = [f'{path}:{number} [brand] {text.strip()[:160]}' for number, text in added if BRAND.search(text)]
    return hits + [f'{path} [identity removed] {text.strip()[:160]}' for text in removed if IDENTITY.search(text)]


def watchlist(path: Path | None = None) -> list[str]:
    """Private terms, one per line, from the main checkout's .git/info/pr-watchlist."""
    try:
        if path is None:
            common = subprocess.run(['git', 'rev-parse', '--git-common-dir'], check=True,
                                    capture_output=True, text=True).stdout.strip()
            path = Path(common, 'info', 'pr-watchlist')
        lines = path.read_text(encoding='utf-8').splitlines()
    except (OSError, subprocess.CalledProcessError):
        return []
    return [line.strip().lower() for line in lines if line.strip() and not line.lstrip().startswith('#')]


def watch_hits(terms: list[str], sources: list[tuple[str, str]]) -> list[str]:
    return [f'{where}: {term}' for where, text in sources for term in terms if term in text.lower()]


def large_additions(files: dict[str, dict], limit: int = LARGE_FILE_BYTES) -> list[str]:
    """Files whose added text exceeds AGENTS.md's test-data limit."""
    sizes = {p: sum(len(t.encode('utf-8')) + 1 for _, t in f['added']) for p, f in files.items()}
    return [f'{p}: {size // 1024} KB added' for p, size in sorted(sizes.items(), key=lambda i: -i[1])
            if size > limit]


def added_line_split(files: dict[str, dict]) -> str:
    """Added lines as code, tests and other (tools, data, docs), to spot bloat."""
    code = tests = other = 0
    for path, f in files.items():
        count = len(f['added'])
        if path.endswith('.rs') and 'test' not in path:
            code += count
        elif 'test' in path:
            tests += count
        else:
            other += count
    return f'code {code}, tests {tests}, other {other}'


def maintainer_only_findings(paths: list[str], author: str, commit_authors: set[str],
                             maintainer: str) -> list[str]:
    touched = [path for path in paths if MAINTAINER_ONLY.search(path)]
    others = sorted((commit_authors | {author}) - {maintainer})
    if touched and others:
        return [f'{path} changed by {", ".join(others)}' for path in touched]
    return []


def sim_scale_files(paths: list[str], ref: str, cwd: str | None = None) -> list[str]:
    """Touched Rust files whose `ref` version holds a sim-scale deviation note."""
    found = subprocess.run(['git', 'grep', '-l', '-i', '-F', SIM_SCALE, ref, '--', '*.rs'], cwd=cwd,
                           capture_output=True, text=True, encoding='utf-8')
    if found.returncode > 1:
        return [f'(could not search {ref}: {found.stderr.strip()[:120]})']
    marked = {line.split(':', 1)[1] for line in found.stdout.splitlines()}
    return [path for path in paths if path in marked]


def gh(*args: str) -> str:
    return subprocess.run(['gh', *args], check=True, capture_output=True, text=True,
                          encoding='utf-8').stdout


def accepted_commits(source: str) -> set[str]:
    """ACCEPTED_AGENTS_COMMITS as a copy of this script defines it, read without running it."""
    for node in ast.parse(source).body:
        if isinstance(node, ast.AnnAssign) and getattr(node.target, 'id', None) == 'ACCEPTED_AGENTS_COMMITS':
            return set(ast.literal_eval(node.value))
    raise ValueError('ACCEPTED_AGENTS_COMMITS not found')


def default_branch_copy(repo: str) -> tuple[str | None, set[str] | None]:
    """The default branch's copy of this script and its accepted set; None for what can't be read."""
    try:
        source = gh('api', f'repos/{repo}/contents/{GUARD_PATH}', '-H', 'Accept: application/vnd.github.raw')
    except subprocess.CalledProcessError:
        return None, None
    try:
        return source, accepted_commits(source)
    except (SyntaxError, TypeError, ValueError):
        return source, None


def gh_login() -> str:
    """The account `gh` acts as; empty when its token has no user."""
    try:
        return gh('api', 'user', '--jq', '.login').strip()
    except subprocess.CalledProcessError:
        return ''


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('number')
    parser.add_argument('--repo', default=REPO)
    parser.add_argument('--maintainer', default=MAINTAINER)
    args = parser.parse_args(argv)

    view = json.loads(gh('pr', 'view', args.number, '--repo', args.repo, '--json',
                         'author,baseRefName,body,commits,files,headRefName,headRefOid,headRepositoryOwner,'
                         'maintainerCanModify,title'))
    files = parse_diff(gh('pr', 'diff', args.number, '--repo', args.repo))
    # A rename's old path counts too: renaming AGENTS.md away edits it.
    paths = sorted({f['path'] for f in view['files']} | set(files)
                   | {f['renamed_from'] for f in files.values() if 'renamed_from' in f})
    author = view['author']['login']
    commit_authors = {a.get('login') or a.get('email', '?') for c in view['commits'] for a in c['authors']}
    # Verified GitHub accounts of every AGENTS.md commit on the default branch,
    # against the default branch's accepted list: a stale or PR checkout must
    # not decide which of them the maintainer has kept.
    history = json.loads(gh('api', f'repos/{args.repo}/commits?path=AGENTS.md&per_page=100'))
    main_copy, accepted = default_branch_copy(args.repo)
    foreign_history = [f'{c["sha"][:9]} by {(c.get("author") or {}).get("login") or c["commit"]["author"]["email"]}'
                       for c in history if (c.get('author') or {}).get('login') != args.maintainer
                       and c['sha'] not in (ACCEPTED_AGENTS_COMMITS if accepted is None else accepted)]
    # Only the maintainer can accept a commit that is already on the default
    # branch, so such commits stop only the maintainer's runs; anyone else passes them on.
    login = gh_login()
    maintainer_run = login == args.maintainer

    print(f'PR #{args.number} by {author} from {view["headRepositoryOwner"]["login"]}, '
          f'head {view["headRefOid"]}, maintainer edits {"allowed" if view["maintainerCanModify"] else "BLOCKED"}')
    print(f'Commit authors: {", ".join(sorted(commit_authors))}')
    print(f'Added lines: {added_line_split(files)}')
    print(f'gh account: {login or "unknown (could not read it)"}{" (the maintainer)" if maintainer_run else ""}')
    if main_copy is not None and main_copy != Path(__file__).read_text(encoding='utf-8'):
        print("NOTE: this copy of the guard differs from the default branch's; rerun with that one")
    if accepted is None:
        print("Accepted AGENTS.md commits: this checkout's list (could not read the default branch's)")
    blocks = maintainer_only_findings(paths, author, commit_authors, args.maintainer)
    text = f'{view["title"]}\n{view["body"]}'
    sources = [('PR text', text), ('branch', view['headRefName']),
               ('accounts', f'{author} {view["headRepositoryOwner"]["login"]}')]
    sources += [(f'commit {c["oid"][:9]}', '\n'.join([c['messageHeadline'], c['messageBody'], *(
        f'{a.get("name")} {a.get("email")} {a.get("login")}' for a in c['authors'])])) for c in view['commits']]
    sources += [(p, p) for p in paths] + [(f'{p}:{n}', t) for p, f in files.items() for n, t in f['added']]
    watched = watch_hits(watchlist(), sources)
    branding = [f'PR text [brand] {line.strip()[:160]}' for line in text.splitlines() if BRAND.search(line)]
    branding += [f'{p} [identity path]' for p in paths if IDENTITY_PATHS.search(p)]
    branding += [h for p, f in files.items() for h in brand_hits(p, f['added'], f['removed'])]
    sections = [
        ('STOP: maintainer-only AGENTS.md edit', blocks),
        ('STOP: AGENTS.md commits on the default branch not by the maintainer' if maintainer_run else
         'AGENTS.md commits on the default branch for the maintainer to accept (tell your user; not a stop)',
         foreign_history),
        ('STOP: private watch-list matches (show the user)', watched),
        ('Protected paths (read every changed line)', [p for p in paths if PROTECTED.search(p)]),
        ('Sim-scale deviations touched (AGENTS.md keeps them; skill step 4)',
         sim_scale_files(paths, f'origin/{view["baseRefName"]}')),
        ('Binary files', [p for p, f in files.items() if f['binary']]),
        ('Files over 100 KB (AGENTS.md test-data limit)', large_additions(files)),
        ('Dependency lines', [f'{p}:{n} {t.strip()}' for p, f in files.items() if p.endswith('Cargo.toml')
                              for n, t in f['added'] if DEPENDENCY.search(t)]),
        ('Risky added lines (read in context)', [h for p, f in files.items() for h in risky_hits(p, f['added'])]),
        ('Branding and identity lines (skill step 3)', branding),
    ]
    for title, items in sections:
        print(f'\n{title}: {len(items) or "none"}')
        for item in items[:200]:
            print(f'  {item}')
        if len(items) > 200:
            print(f'  ... {len(items) - 200} more')
    return 2 if blocks or (maintainer_run and foreign_history) else 3 if watched else 0


if __name__ == '__main__':
    sys.exit(main())
