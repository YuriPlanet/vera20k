#!/usr/bin/env python3
"""Rebuild the docs Atlas from the docs tree.

The page (``docs/atlas/index.html``) keeps a compact metadata index in
``atlas-data.json`` and an embedded
fallback. A document body is fetched from ``atlas-content/<id>.json`` only when
it is opened, with a per-body cache key, and the matching full-text search payload
(``atlas-search.json`` for English, ``atlas-search.<lang>.json`` otherwise) only
when that language is searched. Translations live in the same body file as their
canonical document, so a language switch does not fetch another copy.

Run from the repository root with ``python -m tools.build_docs_atlas``.
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
from collections import Counter
from datetime import date
from pathlib import Path

ROOT = Path(os.environ.get("VERA_DOCS_ROOT", Path(__file__).resolve().parent.parent / "docs"))
TODAY = date.today().isoformat()
BUILD_ID = ""
# Everything the Atlas reads besides the pages, and everything it writes,
# sits in one folder; the page is that folder's index.html.
OUT = ROOT / "atlas"
HTML = OUT / "index.html"
DATA = OUT / "atlas-data.json"
CONTENT_DIR = OUT / "atlas-content"
SEARCH = OUT / "atlas-search.json"
BASELINE = OUT / "translation-baseline.json"
REVIEW = OUT / "review-state.json"
SHELL = Path(__file__).resolve().parent / "docs_atlas_shell.json"
REVIEW_STATUSES = {"todo", "ok", "issue", "fixed"}
SUPPORT_STATES = {
    "implemented", "partial", "not-ported", "planned", "in-progress",
    "not-applicable",
}
SUPPORT_NAMES = {
    "phobos": "Phobos",
    "ares": "Ares",
    "npatch": "NPatch",
    "kratos": "Kratos",
    "verax": "VeraX",
    "npbug": "NPBug",
}

LANGS = ["de", "zh-CN", "ar", "ru", "sv", "th", "tr"]
SEARCH_LANGS = ["en", *LANGS]
LANG_LABEL = {
    "en": "English", "de": "Deutsch", "zh-CN": "简体中文", "ar": "العربية",
    "ru": "Русский", "sv": "Svenska", "th": "ไทย", "tr": "Türkçe",
}


def translation_of(rel: str):
    """Return (lang, canonical base rel, rel) for either translation layout."""
    parts = rel.split("/")
    if parts[0] == "en":
        return None
    if len(parts) > 1 and parts[0] in LANGS:
        lang = parts[0]
        base_parts = parts[1:]
        name = base_parts[-1]
        suffix = f".{lang}.md"
        if name.endswith(suffix):
            base_parts[-1] = name[:-len(suffix)] + ".md"
        return lang, "/".join(base_parts), rel
    name = parts[-1]
    if name.endswith(".en.md"):
        return "en", "/".join(parts[:-1] + [name[:-len(".en.md")] + ".md"]), rel
    for lang in LANGS:
        suffix = f".{lang}.md"
        if name.endswith(suffix):
            return lang, "/".join(parts[:-1] + [name[:-len(suffix)] + ".md"]), rel
    return None


def is_chinese_source(path: Path) -> bool:
    """True when a canonical .md is written in Chinese (its .en.md is the translation)."""
    text = path.read_text(encoding="utf-8", errors="replace")
    m = re.match(r"^---\n(.*?)\n---\n", text, re.S)
    if m:
        lang = re.search(r"^lang:\s*([A-Za-z-]+)\s*$", m.group(1), re.M)
        if lang:
            return lang.group(1) == "zh-CN"
    cjk = len(re.findall(r"[\u4e00-\u9fff]", text))
    latin = len(re.findall(r"[A-Za-z]", text))
    return cjk > 50 and cjk > latin * 0.3

PILLARS = [
    {"id": "extensions", "label": "扩展", "en": "EXTENSIONS", "color": "#b5622f"},
    {"id": "gameplay", "label": "玩法", "en": "GAMEPLAY", "color": "#4e7468"},
    {"id": "rules", "label": "规则与数据", "en": "RULES & DATA", "color": "#4d6f87"},
    {"id": "ui", "label": "界面", "en": "INTERFACE", "color": "#b06548"},
    {"id": "architecture", "label": "引擎与联机", "en": "ENGINE & NET", "color": "#6c7359"},
    {"id": "rfcs", "label": "设计提案", "en": "RFC", "color": "#8b5e5a"},
    {"id": "i18n", "label": "译文", "en": "I18N", "color": "#8d8371"},
    {"id": "misc", "label": "入口", "en": "PORTAL", "color": "#9a9a8e"},
]

RULES = [
    # (prefix or exact stem, target dir, pillar)
    (("ares-",), "extensions/ares", "extensions"),
    (("phobos-",), "extensions/phobos", "extensions"),
    (("npatch",), "extensions/npatch", "extensions"),
    (("kratos",), "extensions/kratos", "extensions"),
    (("verax",), "extensions/verax", "extensions"),
    (("ts-",), "gameplay/tiberian-sun", "gameplay"),
    (("ini-",), "rules", "rules"),
    (("gui-",), "ui", "ui"),
    (("jumpjet-", "terrain-deformation", "level-bridge-decks", "relation-colours"), "gameplay/world", "gameplay"),
    (("ferry", "formation-line", "primary-rotation", "smart-command", "minimap-beacons"), "gameplay/orders", "gameplay"),
    (("auto-repair", "health-bars", "color-vision-config", "convenience-help",
      "sidebar-columns", "ra2-mode"), "gameplay/options", "gameplay"),
    (("skirmish-cheats", "superweapon-limit", "ai-nearest-enemy", "random-map-extras"), "gameplay/skirmish", "gameplay"),
    (("script-action-",), "gameplay/scripts", "gameplay"),
    (("map-format", "campaign-manifest"), "formats", "rules"),
    (("picture-model-",), "rules", "rules"),
    (("autosave", "save-compression", "campaign-game-speed"), "gameplay/options", "gameplay"),
    (("ai-mass-team-phase", "vera-ai", "guard-zone", "no-harvester-auto-attack"), "gameplay/skirmish", "gameplay"),
    (("lightning-storm-concurrency",), "gameplay/world", "gameplay"),
    (("movie-subtitles", "opus-audio", "widescreen", "hd-art", "zoom-one-pass"), "ui", "ui"),
    (("replay-video",), "architecture", "architecture"),
    (("telemetry-dashboard",), "architecture", "architecture"),
    (("behavior-rule-engine-roadmap",), "architecture", "architecture"),
    (("modding", "dormant-stock-rules", "personal-rules"), "rules", "rules"),
    (("interface-layout", "menu-reference", "skirmish-colors"), "ui", "ui"),
    (("Networking", "lobby-protocol", "spawn", "android", "wasm", "wasm-net",
      "wasm-modules", "aarch64-linux", "sim-thread", "save-compatibility",
      "capabilities", "scale-benchmark", "ghidra-workflow"), "architecture", "architecture"),
    (("rfcs",), "rfcs", "rfcs"),
]

PILLAR_ALIAS = {"formats": "rules", "multiplayer": "architecture"}


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def file_sha(path: Path) -> str:
    """A text file's hash, with line endings normalized so a CRLF checkout
    does not make an unchanged page look edited."""
    return hashlib.sha256(path.read_bytes().replace(b"\r\n", b"\n")).hexdigest()


def crlf_sha(path: Path) -> str:
    """A text file's hash with CRLF line endings: a baseline recorded on a
    Windows checkout holds this, so an LF checkout must accept it too."""
    lf = path.read_bytes().replace(b"\r\n", b"\n")
    return hashlib.sha256(lf.replace(b"\n", b"\r\n")).hexdigest()


def text_bytes(path: Path) -> int:
    """A page's size with line endings normalized, for the same reason as
    ``file_sha``: a CRLF checkout publishes the lengths an LF checkout does."""
    return len(path.read_bytes().replace(b"\r\n", b"\n"))


def parse_git_log(output: str, root_rel: str) -> dict[str, str]:
    """Return the newest commit date for each Markdown path in ``git log``.

    The log is newest first. ``%x00`` before each date makes a commit boundary
    unambiguous even when a path contains spaces.
    """
    prefix = root_rel.strip("/") + "/" if root_rel.strip("/") else ""
    dates = {}
    current = None
    for line in output.splitlines():
        if line.startswith("\x00"):
            current = line[1:].strip()
            continue
        path = line.strip()
        if not current or not path.endswith(".md"):
            continue
        if prefix:
            if not path.startswith(prefix):
                continue
            path = path[len(prefix):]
        dates.setdefault(path, current)
    return dates


def git_updated(root: Path) -> dict[str, str]:
    """Read per-file commit dates, or return {} when ``root`` is not in Git."""
    try:
        top = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "--show-toplevel"],
            capture_output=True, text=True, timeout=10,
        )
        if top.returncode != 0:
            return {}
        repo = Path(top.stdout.strip())
        root_rel = root.resolve().relative_to(repo.resolve()).as_posix()
        if root_rel == ".":
            root_rel = ""
        cmd = [
            "git", "-C", str(repo), "-c", "core.quotepath=false",
            "log", "--format=%x00%cs", "--name-only", "--no-renames",
            "--diff-filter=AM", "--date-order",
        ]
        if root_rel:
            cmd += ["--", root_rel]
        log = subprocess.run(
            cmd, capture_output=True, text=True, encoding="utf-8",
            errors="replace", timeout=30,
        )
        if log.returncode != 0:
            return {}
    except (OSError, subprocess.SubprocessError, ValueError):
        return {}
    return parse_git_log(log.stdout, root_rel)


def digest_json(value) -> str:
    """A stable cache key for one JSON payload, independent of build order."""
    payload = json.dumps(
        value, ensure_ascii=False, separators=(",", ":"), sort_keys=True
    ).encode("utf-8")
    return hashlib.sha256(payload).hexdigest()[:16]


def target_of(rel: str):
    """Return (target, pillar) for a canonical or translated path."""
    if rel.startswith("en/"):
        rel = rel[3:]
    parts = rel.split("/")
    if len(parts) > 1 and parts[0] in LANGS:
        return f"i18n/{rel}", "i18n"
    if len(parts) > 1 and parts[0] == "rfcs":
        return f"rfcs/{parts[-1]}", "rfcs"
    if len(parts) > 1 and parts[0] == "wasm-modules":
        return f"architecture/wasm-modules/{parts[-1]}", "architecture"
    stem = parts[-1][:-3]
    if stem == "ares":
        return "extensions/ares/index.md", "extensions"
    if stem == "phobos":
        return "extensions/phobos/index.md", "extensions"
    for prefixes, tdir, pillar in RULES:
        for p in prefixes:
            if stem == p or stem.startswith(p):
                return f"{tdir}/{parts[-1]}", pillar
    if stem == "index":
        return "index.md", "misc"
    return f"misc/{parts[-1]}", "misc"


ANCHOR = re.compile(r'<a\s+[^>]*id="([^"]+)"', re.I)
FENCE = re.compile(r"^```", re.M)
LINK = re.compile(r"\[([^\]]+)\]\(([^)]+)\)")
HEAD = re.compile(r"^#{1,6}\s+", re.M)
# A section that records unfinished scope: residuals, or the synonyms pages
# use for the same thing ("Not included", "Not covered", "尚未支持", ...).
RESIDUAL_HEADING = re.compile(
    r"(?i)residual|not\s+included|not\s+covered|not\s+ported|"
    r"out\s+of\s+scope|content\s+not\s+in\s+this\s+document|remaining|"
    r"残留|残渣|遗留|未包含|未覆盖|未移植|未完成|未列入|不在本文|尚未"
)


def strip_front(text: str) -> str:
    if text.startswith("---\n"):
        end = text.find("\n---", 4)
        if end != -1:
            return text[end + 4:]
    return text


def front_matter(text: str) -> str:
    """Return the YAML front matter between the first pair of ``---`` lines."""
    text = text.lstrip("\ufeff").replace("\r\n", "\n")
    if not text.startswith("---\n"):
        return ""
    end = text.find("\n---", 4)
    return text[4:end] if end != -1 else ""


def support_scalar(value: str) -> str:
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
        value = value[1:-1]
    return value


def front_list(text: str, key: str) -> list[str]:
    """Read an optional top-level block list from a page's front matter.

    The Atlas deliberately avoids a YAML dependency, so ``differences:`` uses
    the same shape as ``support:``:

        differences:
          - A deliberate divergence from the extension.
          - Another one, which may continue on an indented line.

    A quoted scalar or an inline empty list is accepted too. Entries are plain
    text for tooltips, so Markdown emphasis and links are removed.
    """
    fm = front_matter(text)
    if not fm:
        return []
    items = []
    in_list = False
    for raw in fm.splitlines():
        if not in_list:
            if re.match(rf"^{re.escape(key)}:\s*\[\s*\]\s*$", raw):
                return []
            if re.match(rf"^{re.escape(key)}:\s*$", raw):
                in_list = True
            continue
        if not raw.strip():
            continue
        if not raw[0].isspace():
            break
        match = re.match(r"^\s*-\s+(.*?)\s*$", raw)
        if match:
            items.append(support_scalar(match.group(1)))
        elif items:
            items[-1] = f"{items[-1]} {raw.strip()}"
    return [clean_inline(value) for value in items if clean_inline(value)]


def parse_support(text):
    """Read the optional ``support:`` list from a page's front matter.

    The shape is deliberately small so docs do not need a YAML dependency:

        support:
          - extension: Phobos
            state: implemented
            tested: false
            optional: true

    States are ``implemented``, ``partial``, ``not-ported``, ``planned``,
    ``in-progress`` and ``not-applicable``. ``tested: false`` marks an
    implemented or partial feature as untested; legacy
    ``implemented-untested``/``untested`` states are split into
    ``implemented`` plus ``tested: false``. ``optional``, ``tested``,
    ``experimental`` and ``default-off`` are booleans. Unknown states are
    retained as ``unknown`` so a typo cannot hide a page from the Atlas; an
    entry without an extension is ignored.
    """
    fm = front_matter(text)
    if not fm:
        return []
    lines = fm.splitlines()
    entries = []
    current = None
    in_support = False
    for raw in lines:
        if not in_support:
            if re.match(r"^support:\s*$", raw):
                in_support = True
            elif re.match(r"^support:\s*\[\s*\]\s*$", raw):
                return []
            continue
        if not raw.strip():
            continue
        if not raw[0].isspace():
            break
        match = re.match(r"^\s*-\s*extension:\s*(.+?)\s*$", raw)
        if match:
            if current is not None:
                entries.append(current)
            current = {
                "extension": support_scalar(match.group(1)),
                "state": "unknown",
                "optional": False,
            }
            continue
        match = re.match(
            r"^\s*(state|optional|tested|experimental|default-off):\s*(.*?)\s*$",
            raw,
        )
        if match and current is not None:
            key, value = match.group(1), support_scalar(match.group(2))
            if key == "state":
                state = value.lower().replace("_", "-").replace(" ", "-")
                if state == "notported":
                    state = "not-ported"
                elif state == "inprogress":
                    state = "in-progress"
                elif state == "notapplicable":
                    state = "not-applicable"
                elif state in {"implemented-untested", "implementeduntested", "untested"}:
                    state = "implemented"
                    current["tested"] = False
                elif state in {"partial-untested", "partialuntested"}:
                    state = "partial"
                    current["tested"] = False
                current["state"] = state if state in SUPPORT_STATES else "unknown"
            else:
                current[key] = value.lower() in {"true", "yes", "1", "on"}
    if current is not None:
        entries.append(current)

    result = []
    for entry in entries:
        extension = entry["extension"].strip()
        if not extension:
            continue
        key = re.sub(r"[^a-z0-9]", "", extension.lower())
        entry["extension"] = SUPPORT_NAMES.get(key, extension)
        result.append(entry)
    return result


def clean_inline(s: str) -> str:
    s = re.sub(r"<[^>]+>", "", s)
    s = re.sub(r"!\[[^\]]*\]\([^)]+\)", "", s)
    s = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", s)
    s = re.sub(r"[*_`]", "", s)
    return re.sub(r"\s+", " ", s).strip()


def residual_headings(body: str) -> list[str]:
    """Section headings that record unfinished or out-of-scope work.

    Titles are deliberately ignored: a draft can say "尚未提交" without
    listing a residual section.
    """
    headings = []
    in_fence = False
    for raw in body.splitlines():
        line = raw.strip()
        if line.startswith("```"):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        match = re.match(r"^#{2,6}\s+(.*?)\s*$", line)
        if match:
            title = clean_inline(match.group(1))
            if title and RESIDUAL_HEADING.search(title):
                headings.append(title)
    return headings


def plain_summary(md: str) -> str:
    """The Atlas app's plainSummary(), used for translated row snippets."""
    lines = md.replace("\r\n", "\n").split("\n")
    parts = []
    started = False
    in_fence = False
    for raw in lines:
        line = raw.strip()
        if not line:
            if started:
                break
            continue
        if line.startswith("```"):
            if started:
                break
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        if not started:
            if (re.match(r"^#{1,6}\s", line) or line.startswith("|")
                    or line.startswith("![")):
                continue
            if re.match(r"^</?[a-z]", line):
                continue
            if re.match(r"^\*\*(?:English|Deutsch|简体中文|Français|Русский)\b", line,
                        re.I):
                continue
            if re.match(r"^\*(?:本页由机器初译|Maschinelle Erstübersetzung|Machine first translation)(?:\*|[;；:]|$)",
                        line):
                continue
            if re.fullmatch(r"[-*_]{3,}", line):
                continue
            started = True
        if re.match(r"^#{1,6}\s", line):
            break
        s = re.sub(r"^\s*(?:[-*+]|\d+[.)])\s+", "", line)
        s = re.sub(r"!\[[^\]]*\]\([^)]+\)", "", s)
        s = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", s)
        s = re.sub(r"[*_~`]", "", s)
        s = re.sub(r"<[^>]+>", "", s)
        s = re.sub(r"\s+", " ", s).strip()
        if s:
            parts.append(s)
        if len(" ".join(parts)) > 220:
            break
    out = " ".join(parts)
    if len(out) > 220:
        out = out[:220]
        out = re.sub(r"\s+\S*$", "", out) + "…"
    return out


DRIFT_PATH = re.compile(r"`((?:src|tools|docs|ini|assets|\.agents)/[A-Za-z0-9_.\-/]+)`")
DRIFT_SYMBOL = re.compile(r"`([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)+)`")
# Files a page may cite from this repository. Phobos and the TypeScript SDK are
# other trees: their `src/Ext/...` and `src/index.ts` are not ours to keep.
DRIFT_SUFFIX = (".rs", ".py", ".md", ".toml", ".json", ".ini")
# Crate paths a doc may quote without the code being ours to keep.
DRIFT_EXTERNAL = (
    "std::", "core::", "alloc::", "serde", "cargo::", "rustc::", "wasm",
    "wgpu", "winit", "glam", "bytemuck", "anyhow", "thiserror", "log::",
    "tracing", "http::", "url::",
)


def drift_path_ok(ref: str) -> bool:
    """Only this repository's own files: .rs under src/, and known suffixes."""
    if ref.endswith("/"):
        return not ref.startswith("src/")
    if not ref.endswith(DRIFT_SUFFIX):
        return False
    if ref.startswith("src/") and not ref.endswith(".rs") and ref != "src/Cargo.toml":
        return False
    return True


def src_identifiers(repo: Path) -> set[str]:
    """Every identifier in src/, so a cited Rust path can be looked up."""
    ids = set()
    src = repo / "src"
    if not src.is_dir():
        return ids
    for p in src.rglob("*.rs"):
        ids.update(re.findall(
            r"[A-Za-z_][A-Za-z0-9_]*",
            p.read_text(encoding="utf-8", errors="replace"),
        ))
    return ids


def drift_of_doc(rel: str, title: str, text: str, repo: Path, ids: set[str]):
    """References this page makes to code in the repository, and whether they resolve.

    Native addresses are evidence about gamemd, not about this repository, so
    they are not drift candidates; a repository path or a Rust path is.
    """
    bad = []
    seen = set()
    if not (repo / "src").is_dir():
        # A docs-only checkout cannot judge code references, so it reports none
        # rather than every `src/...` mention as missing.
        return bad
    for ref in DRIFT_PATH.findall(text):
        if not drift_path_ok(ref) or ref.startswith("docs/atlas"):
            continue
        if (repo / ref).exists() or (ROOT / ref).exists():
            continue
        if ref not in seen:
            seen.add(ref)
            bad.append({"path": rel, "title": title, "kind": "path", "ref": ref})
    for ref in DRIFT_SYMBOL.findall(text):
        if ref.startswith(DRIFT_EXTERNAL) or ref.startswith("docs/"):
            continue
        if not ids:
            break
        last = ref.split("::")[-1]
        if not last.isidentifier() or last in ids:
            continue
        if ref not in seen:
            seen.add(ref)
            bad.append({"path": rel, "title": title, "kind": "symbol", "ref": ref})
    return bad


def is_lang_line(line: str) -> bool:
    s = line.strip()
    if not s or len(s) > 300:
        return False
    labels = re.findall(r"\*\*([^*]+)\*\*|\[([^\]]+)\]\([^)]*\)", s)
    if not labels:
        return False
    names = [a or b for a, b in labels]
    known = {"English", "Englisch", "Deutsch", "简体中文", "العربية", "Русский",
             "Svenska", "ไทย", "Türkçe", "日本語", "Français", "Español", "한국어"}
    return bool(names) and all(n in known or re.fullmatch(r"[A-Za-z]{2,3}", n) for n in names)


def analyse(path: Path):
    text = path.read_text(encoding="utf-8", errors="replace").lstrip("\ufeff")
    body = strip_front(text)
    lines = body.splitlines()
    h1_idx = None
    title = None
    for i, ln in enumerate(lines):
        m = re.match(r"^#\s+(.+)$", ln)
        if m:
            title = clean_inline(m.group(1))
            h1_idx = i
            break
    content = body if h1_idx is None else "\n".join(lines[:h1_idx] + lines[h1_idx + 1:])
    summary = ""
    if h1_idx is not None:
        para = []
        for ln in lines[h1_idx + 1:]:
            s = ln.strip()
            if not s:
                if para:
                    break
                continue
            if is_lang_line(s):
                continue
            if s.startswith(("#", "-", "*", "|", ">", "```", "!", "---", "<!--")):
                if para:
                    break
                continue
            para.append(s)
            if len(" ".join(para)) > 420:
                break
        summary = clean_inline(" ".join(para))
    if len(summary) > 280:
        summary = summary[:277].rstrip() + "…"
    fm = front_matter(text)
    updated = ""
    if fm:
        # A front matter date wins; otherwise main() uses the file's Git date.
        match = re.search(r"^updated:\s*(\S+)\s*$", fm, re.MULTILINE)
        if match:
            value = support_scalar(match.group(1))
            if re.fullmatch(r"\d{4}-\d{2}-\d{2}", value):
                updated = value
    return {
        "title": title or path.stem,
        "summary": summary,
        "content": content.strip("\n"),
        "bytes": text_bytes(path),
        "lines": len(text.splitlines()),
        "words": len(body.split()),
        "headings": len(HEAD.findall(body)),
        "fences": len(FENCE.findall(body)),
        "ids": set(ANCHOR.findall(text)),
        "langline": any(is_lang_line(l) for l in lines[:40]),
        "machine": ("Maschinelle Erstübersetzung" in text) or ("机器翻译" in text)
                   or ("machine translation" in text.lower()),
        "fm": text.startswith("---\n"),
        "updated": updated,
        "support": parse_support(text),
        "residuals": residual_headings(body),
        "differences": front_list(text, "differences"),
    }


def check_links(path: Path, text: str, base: Path):
    broken = 0
    bad_anchor = 0
    for m in LINK.finditer(text):
        href = m.group(2).strip()
        if href.startswith(("http://", "https://", "mailto:", "#")):
            continue
        target, _, anchor = href.partition("#")
        if not target:
            continue
        if not target.endswith(".md"):
            continue
        dest = (path.parent / target).resolve()
        if not dest.exists():
            broken += 1
            continue
        if anchor:
            ids = set(ANCHOR.findall(dest.read_text(encoding="utf-8", errors="replace")))
            if ids and anchor not in ids:
                bad_anchor += 1
    return broken, bad_anchor


def main():
    global BUILD_ID
    # Number the documents by their POSIX path string. Sorting Path objects
    # compares case-folded on Windows and case-sensitively on POSIX, so the
    # same tree would get different ids, shard cut-offs and cache keys on
    # each host.
    files = sorted(
        (
            p
            for p in ROOT.rglob("*.md")
            if not ({"images", "examples", "readme", "atlas"} & set(p.relative_to(ROOT).parts))
            and p.relative_to(ROOT).as_posix() != "index.md"
        ),
        key=lambda p: p.relative_to(ROOT).as_posix(),
    )
    git_dates = git_updated(ROOT)
    drift_ids = src_identifiers(ROOT.parent)
    drift_items = []

    # A content digest keeps unchanged rebuilds byte-identical, while a docs or
    # generator change gets a new cache key for every served asset.
    digest = hashlib.sha256()
    for p in files:
        digest.update(p.relative_to(ROOT).as_posix().encode("utf-8") + b"\0")
        digest.update(p.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    for extra in (SHELL, Path(__file__), BASELINE, REVIEW):
        if extra.exists():
            digest.update(extra.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    BUILD_ID = digest.hexdigest()[:16]
    baseline = {}
    if BASELINE.exists():
        baseline = json.loads(BASELINE.read_text(encoding="utf-8")).get("translations", {})

    canon = []
    translations = {}
    translation_family = {}
    for p in files:
        rel = p.relative_to(ROOT).as_posix()
        info = translation_of(rel)
        if info:
            lang, base, _ = info
            translations.setdefault(base, {})[lang] = rel
            translation_family[rel] = base
            continue
        canon.append((rel, p))

    # canonical docs
    docs = []
    by_rel = {}
    support_by_base = {}
    residual_by_base = {}
    difference_by_base = {}
    for rel, p in canon:
        meta = analyse(p)
        target, pillar = target_of(rel)
        text = p.read_text(encoding="utf-8", errors="replace")
        broken, bad_anchor = check_links(p, text, ROOT)
        drift_items.extend(drift_of_doc(rel, meta["title"], text, ROOT.parent, drift_ids))
        base = rel[3:] if rel.startswith("en/") else rel
        src_lang = "zh-CN" if is_chinese_source(p) else "en"
        langs = {}
        if src_lang != "en":
            langs[src_lang] = rel
        en_alt = translations.get(base, {}).get("en")
        if en_alt:
            langs["en"] = en_alt
        for lang in LANGS:
            alt = translations.get(base, {}).get(lang)
            if alt:
                langs[lang] = alt
        if src_lang == "en":
            langs["en"] = rel
        support = meta["support"]
        if not support:
            for alt in langs.values():
                alt_meta = analyse(ROOT / alt)
                if alt_meta["support"]:
                    support = alt_meta["support"]
                    break
        if support:
            support_by_base[base] = support
        residuals = meta["residuals"]
        if residuals:
            residual_by_base[base] = residuals
        differences = meta["differences"]
        if differences:
            difference_by_base[base] = differences
        doc = {
            "id": len(docs),
            "path": rel,
            "base": base,
            "target": target,
            "pillar": pillar,
            "title": meta["title"],
            "summary": meta["summary"],
            "bytes": meta["bytes"],
            "updated": meta["updated"] or git_dates.get(rel, ""),
            "lines": meta["lines"],
            "words": meta["words"],
            "headings": meta["headings"],
            "outlinks": 0,
            "content": meta["content"] if pillar != "i18n" else None,
            "inbound": 0,
            "inboundFrom": [],
            "langs": langs,
            "defaultLang": src_lang,
            "support": support,
            "residuals": residuals,
            "differences": differences,
        }
        docs.append(doc)
        by_rel[rel] = doc

    # inbound graph
    for rel, p in canon:
        text = p.read_text(encoding="utf-8", errors="replace")
        src = by_rel.get(rel)
        if not src:
            continue
        outs = set()
        for m in LINK.finditer(text):
            href = m.group(2).strip()
            if href.startswith(("http://", "https://", "mailto:", "#")):
                continue
            tgt = href.partition("#")[0]
            if not tgt.endswith(".md"):
                continue
            resolved = os.path.normpath(os.path.join(os.path.dirname(rel), tgt)).replace("\\", "/")
            if resolved in by_rel and resolved != rel:
                outs.add(resolved)
                by_rel[resolved]["inbound"] += 1
                by_rel[resolved]["inboundFrom"].append(src["id"])
        src["outlinks"] = len(outs)

    translated_paths = [p for langs in translations.values() for p in langs.values()]
    en_by_rel = {(rel[3:] if rel.startswith("en/") else rel): p for rel, p in canon}
    lang_content = {}

    # translation docs: one entry per translated file so the i18n pillar is complete
    for rel in sorted(translated_paths):
        p = ROOT / rel
        meta = analyse(p)
        lang = translation_of(rel)[0]
        base = translation_family[rel]
        base_path = ROOT / "en" / base
        base_meta = analyse(base_path) if base_path.exists() else None
        base_is_zh = base_path.exists() and is_chinese_source(base_path)
        family = dict(translations[base])
        if base_is_zh:
            family["zh-CN"] = base
        elif base in en_by_rel:
            family["en"] = "en/" + base
        en_meta = analyse(en_by_rel[base]) if base in en_by_rel else None
        support = meta["support"] or support_by_base.get(base, [])
        docs.append({
            "id": len(docs), "path": rel, "target": f"i18n/{rel}", "pillar": "i18n",
            "title": meta["title"], "summary": meta["summary"],
            "enTitle": en_meta["title"] if en_meta else None,
            "enSummary": en_meta["summary"] if en_meta else None,
            "zhTitle": base_meta["title"] if base_is_zh else None,
            "zhSummary": base_meta["summary"] if base_is_zh else None,
            "bytes": meta["bytes"], "lines": meta["lines"], "words": meta["words"],
            "updated": meta["updated"] or git_dates.get(rel, ""),
            "headings": meta["headings"], "outlinks": 0, "content": None,
            "inbound": 0, "inboundFrom": [], "langs": family, "defaultLang": lang,
            "support": support,
            "residuals": residual_by_base.get(base, []),
            "differences": difference_by_base.get(base, []),
        })
        by_rel[rel] = docs[-1]

    # drop the earlier translation-only duplicates (kept above as full i18n entries)
    seen = set()
    dedup = []
    for d in docs:
        if d["path"] in seen and d["pillar"] == "i18n":
            continue
        seen.add(d["path"])
        dedup.append(d)
    for i, d in enumerate(dedup):
        d["id"] = i
    docs = dedup
    by_rel = {d["path"]: d for d in docs}

    # langContent for every translated file (and escaped English variants)
    for rel in sorted(translated_paths):
        p = ROOT / rel
        meta = analyse(p)
        lang_content[rel] = {
            "title": meta["title"], "summary": plain_summary(meta["content"]),
            "content": meta["content"],
            "bytes": meta["bytes"], "lines": meta["lines"],
            "headings": meta["headings"], "words": meta["words"],
        }

    # per-file audit records
    records = []
    for p in files:
        rel = p.relative_to(ROOT).as_posix()
        text = p.read_text(encoding="utf-8", errors="replace")
        meta = analyse(p)
        broken, bad_anchor = check_links(p, text, ROOT)
        info = translation_of(rel)
        lang = info[0] if info else "en"
        if p.name.endswith(".en.md"):
            lang = "en"
        doc = by_rel.get(rel)
        doc_id = doc["id"] if doc else None
        src_meta = None
        src_path = None
        if lang != "en" and info:
            cand = en_by_rel.get(info[1])
            if cand:
                src_path, src_p = info[1], cand
                src_meta = analyse(src_p)
        struct_detail = []
        if src_meta:
            if meta["headings"] != src_meta["headings"]:
                struct_detail.append(f"标题 {meta['headings']}→{src_meta['headings']}")
            if meta["fences"] != src_meta["fences"]:
                struct_detail.append(f"代码块 {meta['fences']}→{src_meta['fences']}")
        entry = baseline.get(rel) if lang != "en" else None
        base = info[1] if info else (rel[3:] if rel.startswith("en/") else rel)
        support = meta["support"] or support_by_base.get(base, [])
        residuals = residual_by_base.get(base, [])
        differences = difference_by_base.get(base, [])
        stale = False
        if entry and src_path:
            src_file = ROOT / "en" / src_path
            stale = entry.get("sourceHash") not in (
                sha(src_file),
                file_sha(src_file),
                crlf_sha(src_file),
            )
        issues = []
        if not meta["fm"]:
            issues.append("无 front matter")
        if broken:
            issues.append(f"断链 {broken}")
        if bad_anchor:
            issues.append(f"失效锚点 {bad_anchor}")
        if stale:
            issues.append("源文已更新")
        records.append({
            "path": rel,
            "family": p.name,
            "lang": lang,
            "title": meta["title"],
            "bytes": meta["bytes"],
            "updated": meta["updated"] or git_dates.get(rel, ""),
            "lines": meta["lines"],
            "headings": meta["headings"],
            "fileHash": file_sha(p),
            "role": "canonical" if lang == "en" else "translation",
            "docId": doc_id,
            # A row for a translation opens that translation; the English
            # canonical page keeps following the UI language as before.
            "docLang": lang if lang != "en" else None,
            "support": support,
            "differences": differences,
            "health": {
                "fm": meta["fm"],
                "h1": bool(meta["title"]) and meta["title"] != p.stem,
                "langline": meta["langline"],
                "machine": meta["machine"],
                "anchor": bad_anchor,
                "broken": broken,
                "struct": bool(struct_detail),
                "structDetail": struct_detail,
                "stale": stale,
                "baseline": bool(entry),
                "residual": len(residuals),
                "residualHeadings": residuals,
                "sourceHash": entry.get("sourceHash", "") if entry else "",
                "warnStruct": False,
                "issues": issues,
                "issueCount": len(issues),
            },
        })

    record_hashes = {r["path"]: r["fileHash"] for r in records}
    review_files = {}
    if REVIEW.exists():
        state = json.loads(REVIEW.read_text(encoding="utf-8"))
        raw = state.get("files") or state.get("statuses") or {}
        if isinstance(raw, dict):
            for path, rec in raw.items():
                if path not in record_hashes or not isinstance(rec, dict):
                    continue
                status = rec.get("status")
                if status not in REVIEW_STATUSES:
                    continue
                ai = bool(rec.get("ai"))
                human = bool(rec.get("human"))
                if status == "ok" and not ai and not human:
                    human = True
                if status == "todo" and (ai or human):
                    status = "ok"
                review_files[path] = {
                    "status": status,
                    "note": str(rec.get("note") or ""),
                    "hash": str(rec.get("hash") or ""),
                    "updated": str(rec.get("updated") or ""),
                    "ai": ai,
                    "human": human,
                }

    total_bytes = sum(d["bytes"] for d in docs)
    canonical = [d for d in docs if d["pillar"] != "i18n"]
    dirs = sorted({str(Path(d["target"]).parent).replace("\\", "/") for d in docs})
    entry_pages = 1 if (ROOT / "index.md").exists() else 0
    en_flat = sum(
        1 for d in canonical
        if d["path"].startswith("en/") and "/" not in d["path"][3:]
    )

    # The index keeps metadata only. Bodies are split by canonical document and
    # include every language variant, so switching language is a local read.
    content_by_path = {d["path"]: d.get("content") or "" for d in canonical}
    content_by_path.update({path: meta.get("content") or "" for path, meta in lang_content.items()})
    for d in canonical:
        d["contentId"] = d["id"]
    for d in docs:
        if d["pillar"] != "i18n":
            continue
        owner = next((c for c in canonical if d["path"] in (c.get("langs") or {}).values()), None)
        d["contentId"] = owner["id"] if owner else None

    if CONTENT_DIR.exists():
        shutil.rmtree(CONTENT_DIR)
    CONTENT_DIR.mkdir(parents=True, exist_ok=True)
    content_hash_by_id = {}
    for d in canonical:
        contents = {}
        for path in (d.get("langs") or {}).values():
            if path in content_by_path:
                contents[path] = content_by_path[path]
        if not contents:
            continue
        content_hash = digest_json(contents)
        pack = {"version": content_hash, "id": d["id"], "contents": contents}
        (CONTENT_DIR / f"{d['id']}.json").write_text(
            json.dumps(pack, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
        content_hash_by_id[d["id"]] = content_hash

    # A translation without a canonical owner still needs its own body file.
    for d in docs:
        if d["pillar"] != "i18n" or d["contentId"] is not None:
            continue
        content = content_by_path.get(d["path"])
        if content is None:
            continue
        d["contentId"] = d["id"]
        content_hash = digest_json({d["path"]: content})
        pack = {"version": content_hash, "id": d["id"], "contents": {d["path"]: content}}
        (CONTENT_DIR / f"{d['id']}.json").write_text(
            json.dumps(pack, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
        content_hash_by_id[d["id"]] = content_hash

    for d in docs:
        if d.get("contentId") is not None:
            d["contentHash"] = content_hash_by_id.get(d["contentId"])

    search_by_lang = {}
    for d in docs:
        content = content_by_path.get(d["path"])
        if content is None:
            continue
        lang = d.get("defaultLang") or "en"
        search_by_lang.setdefault(lang, []).append([d["id"], content])

    for old in OUT.glob("atlas-search.*.json"):
        old.unlink()
    search_packs = {}
    for lang in SEARCH_LANGS:
        entries = search_by_lang.get(lang)
        if not entries:
            continue
        path = SEARCH if lang == "en" else OUT / f"atlas-search.{lang}.json"
        search_hash = digest_json(entries)
        pack = {"version": search_hash, "lang": lang, "docs": entries}
        path.write_text(
            json.dumps(pack, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
        search_packs[lang] = {
            "url": path.name,
            "hash": search_hash,
            "count": len(entries),
        }

    for d in docs:
        d.pop("content", None)

    lang_meta = {
        path: {key: value for key, value in meta.items() if key != "content"}
        for path, meta in lang_content.items()
    }

    payload = {
        "generated": TODAY,
        "version": BUILD_ID,
        "contentBase": "atlas-content",
        "searchUrl": "atlas-search.json",
        "searchPacks": search_packs,
        "docs": docs,
        "langMeta": lang_meta,
        "stats": {
            "total": len(docs),
            "canonical": len(canonical),
            "translated": len(docs) - len(canonical),
            "bytes": total_bytes,
            "bytesLabel": f"{total_bytes/1048576:.2f} MB",
            "rootFlat": sum(1 for d in docs if "/" not in d["path"]),
            "enFlat": en_flat,
            "entryPages": entry_pages,
            "dirCount": len(dirs),
            "moves": sum(1 for d in canonical if d["target"] != d["path"]),
            "groups": dirs,
        },
        "pillars": PILLARS,
        "files": records,
        "review": {"version": 2, "generated": TODAY, "files": review_files},
        "reviewMeta": {
            "total": len(records),
            "english": sum(1 for r in records if r["lang"] == "en"),
            "translations": sum(1 for r in records if r["lang"] != "en"),
            "stale": sum(1 for r in records if r["health"]["stale"]),
            "residual": sum(1 for r in records if r["health"]["residual"]),
            "baseline": TODAY,
            "baselineEntries": len(baseline),
        },
        "drift": {
            "generated": TODAY,
            "items": drift_items,
            "stats": {
                "paths": sum(1 for i in drift_items if i["kind"] == "path"),
                "symbols": sum(1 for i in drift_items if i["kind"] == "symbol"),
                "docs": len({i["path"] for i in drift_items}),
                "srcIdentifiers": len(drift_ids),
            },
        },
    }

    DATA.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")),
                    encoding="utf-8")

    # Compact fallback: metadata only. file:// keeps the index browsable and
    # reports that a served copy is needed for document bodies.
    compact = payload
    compact["fallback"] = True

    shell_path = SHELL
    if not shell_path.exists():
        raise SystemExit(f"missing Atlas shell: {shell_path}")
    shell = json.loads(shell_path.read_text(encoding="utf-8"))
    head, app = shell["head"], shell["app"]
    if "atlas-fallback" not in app:
        app = app.replace(
        "const DATA = JSON.parse(document.getElementById('atlas-data').textContent);",
        "const DATA = window.__ATLAS_DATA__ || JSON.parse(document.getElementById('atlas-fallback').textContent);",
        1,
    )
    assert "window.__ATLAS_DATA__" in app

    repl = [
        ("2026-11-29", TODAY),
        ("'快照 · {date}<br>{n} 个文件 · {size}<br>静态索引 · 不联网'",
         "'数据 · {date}<br>{n} 个文件 · {size}<br>联网时读取 atlas-data.json'"),
        ("'SNAPSHOT · {date}<br>{n} FILES · {size}<br>STATIC INDEX · NO FETCH'",
         "'DATA · {date}<br>{n} FILES · {size}<br>FETCHES ATLAS-DATA.JSON WHEN SERVED'"),
        ("'STAND · {date}<br>{n} DATEIEN · {size}<br>STATISCHER INDEX · KEIN ABRUF'",
         "'DATEN · {date}<br>{n} DATEIEN · {size}<br>LÄDT ATLAS-DATA.JSON BEIM AUSLIEFERN'"),
        ("'top.snapshot': '快照'", "'top.snapshot': '数据'"),
        ("'top.snapshot': 'SNAPSHOT'", "'top.snapshot': 'DATA'"),
        ("'top.snapshot': 'STAND'", "'top.snapshot': 'DATEN'"),
        ("NPatch / Kratos / VeraX / NPBUG", "NPatch / Kratos / VeraX"),
    ]
    for old, new in repl:
        assert old in app, old
        app = app.replace(old, new)
    app = re.sub(r",\s*\['NPBUG',[^\]]*\]", "", app)
    app = app.replace(
        "const MOVES = DOCS.filter(d => d.target !== d.path);",
        "const MOVES = DOCS.filter(d => d.pillar !== 'i18n' && d.target !== d.path);",
        1,
    )
    assert "d.pillar !== 'i18n' && d.target !== d.path" in app
    old_lang = "${k === 'zh-CN' ? '中文' : k === 'de' ? 'DE' : 'EN'}"
    new_lang = "${({ 'zh-CN': '中文', 'de': 'DE', 'en': 'EN', 'ar': 'AR', 'ru': 'RU', 'sv': 'SV', 'th': 'TH', 'tr': 'TR' })[k] || k.toUpperCase()}"
    assert old_lang in app
    app = app.replace(old_lang, new_lang)
    head = head.replace("2026-11-29", TODAY)
    lang_counts = Counter(r["lang"] for r in records)
    other_count = sum(lang_counts[k] for k in ("ar", "ru", "sv", "th", "tr"))
    head = head.replace(
        "REVIEW WORKSPACE · 461 FILES · 148 EN / 313 TRANSLATIONS",
        f"REVIEW WORKSPACE · {len(records)} FILES · {lang_counts['en']} EN / {len(records) - lang_counts['en']} TRANSLATIONS",
    )
    head = head.replace('<i id="nav-review">461</i>', f'<i id="nav-review">{len(records)}</i>')
    head = head.replace("0 / 461", f"0 / {len(records)}")
    head = head.replace("全部语言 · 461", f"全部语言 · {len(records)}")
    head = head.replace("English · 148", f"English · {lang_counts['en']}")
    head = head.replace("简体中文 · 150", f"简体中文 · {lang_counts['zh-CN']}")
    head = head.replace("Deutsch · 148", f"Deutsch · {lang_counts['de']}")
    head = head.replace("其他语种 · 15", f"其他语种 · {other_count}")

    loader = """
<style>
#atlas-status{max-width:1180px;margin:18px auto;padding:10px 16px;border:1px solid #2b3a44;border-radius:8px;color:#9fb3bd;font:13px/1.6 system-ui,sans-serif}
#atlas-status b{color:#e8eef1}
</style>
<div id="atlas-status">正在读取 <b>atlas-data.json</b> …</div>
<script type="application/json" id="atlas-fallback">__COMPACT__</script>
<script id="atlas-app" type="text/plain">__APP__</script>
<script>
(async function () {
  const status = document.getElementById('atlas-status');
  let data = null;
  let live = false;
  try {
    const res = await fetch('atlas-data.json?v=__VERSION__', { cache: 'force-cache' });
    if (res.ok) { data = await res.json(); live = true; }
  } catch (e) {}
  if (!data) {
    try { data = JSON.parse(document.getElementById('atlas-fallback').textContent); } catch (e) {}
  }
  if (!data) { status.textContent = '读取失败：atlas-data.json 与离线快照均不可用'; return; }
  window.__ATLAS_DATA__ = data;
  if (status) {
    status.textContent = live ? '数据：atlas-data.json（索引；正文按需读取）'
                              : '数据：内置索引快照（用本地服务器打开可读取正文）';
    setTimeout(() => status.remove(), live ? 2500 : 6000);
  }
  const s = document.createElement('script');
  s.textContent = document.getElementById('atlas-app').textContent;
  document.body.appendChild(s);
})();
</script>
</body>
</html>
"""
    body = loader
    body = body.replace("__VERSION__", BUILD_ID)
    body = body.replace("__COMPACT__", json.dumps(compact, ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/"))
    body = body.replace("__APP__", app.replace("</script", "<\\/script"))
    HTML.write_text(head + body, encoding="utf-8")

    print(f"docs {len(docs)} canonical {len(canonical)} translations {len(docs)-len(canonical)}")
    print(f"files {len(records)} stale {payload['reviewMeta']['stale']} baseline {len(baseline)}")
    print(f"drift {len(drift_items)} "
          f"({payload['drift']['stats']['paths']} paths, {payload['drift']['stats']['symbols']} symbols)")
    print(f"index {DATA.stat().st_size/1048576:.2f} MB, html {HTML.stat().st_size/1048576:.2f} MB, "
          f"search {SEARCH.stat().st_size/1024/1024:.2f} MB, "
          f"bodies {sum(p.stat().st_size for p in CONTENT_DIR.glob('*.json'))/1024/1024:.2f} MB")
    c = Counter(d["pillar"] for d in docs)
    print(dict(c))
    unmapped = [d["path"] for d in docs if d["pillar"] == "misc" and d["path"] != "index.md"]
    print("misc:", len(unmapped), unmapped[:10])


if __name__ == "__main__":
    main()
