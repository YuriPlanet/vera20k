"""Regression tests for the split Docs Atlas payload."""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent


class BuildDocsAtlasTest(unittest.TestCase):
    def test_support_metadata_is_shared_with_translations(self):
        with tempfile.TemporaryDirectory() as tmp:
            docs = Path(tmp) / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "zh-CN").mkdir()
            (docs / "en" / "feature.md").write_text(
                "---\n"
                "title: Feature\n"
                "updated: 2026-12-07\n"
                "support:\n"
                "  - extension: Phobos\n"
                "    state: implemented\n"
                "    tested: false\n"
                "    optional: true\n"
                "  - extension: npatch\n"
                "    state: partial\n"
                "  - extension: Ares\n"
                "    state: shipped\n"
                "  - extension: Kratos\n"
                "    state: planned\n"
                "    experimental: true\n"
                "  - extension: VeraX\n"
                "    state: in-progress\n"
                "    default-off: true\n"
                "  - extension: NPBug\n"
                "    state: not-applicable\n"
                "---\n\n"
                "# Feature\n\nText.\n",
                encoding="utf-8",
            )
            (docs / "zh-CN" / "feature.md").write_text(
                "# 功能\n\n译文。\n", encoding="utf-8"
            )
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            atlas = docs / "atlas"
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT,
                env=env,
                check=True,
                capture_output=True,
                text=True,
            )
            data = json.loads((atlas / "atlas-data.json").read_text(encoding="utf-8"))
            expected = [
                {
                    "extension": "Phobos", "state": "implemented",
                    "optional": True, "tested": False,
                },
                {"extension": "NPatch", "state": "partial", "optional": False},
                {"extension": "Ares", "state": "unknown", "optional": False},
                {
                    "extension": "Kratos", "state": "planned",
                    "optional": False, "experimental": True,
                },
                {
                    "extension": "VeraX", "state": "in-progress",
                    "optional": False, "default-off": True,
                },
                {"extension": "NPBug", "state": "not-applicable", "optional": False},
            ]
            canonical = next(d for d in data["docs"] if d["path"] == "en/feature.md")
            translation = next(d for d in data["docs"] if d["path"] == "zh-CN/feature.md")
            self.assertEqual(canonical["support"], expected)
            self.assertEqual(translation["support"], expected)
            self.assertEqual(canonical["updated"], "2026-12-07")
            records = {r["path"]: r for r in data["files"]}
            self.assertEqual(records["en/feature.md"]["support"], expected)
            self.assertEqual(records["zh-CN/feature.md"]["support"], expected)
            self.assertEqual(records["en/feature.md"]["updated"], "2026-12-07")
            html = (atlas / "index.html").read_text(encoding="utf-8")
            # A translation keeps the feature tag, but the support facet counts
            # and filters canonical pages only; otherwise one feature appears
            # once per language in the list.
            self.assertIn("const supPool = ctx.filter(d => d.pillar !== 'i18n'", html)
            self.assertIn(
                "(S.supExt !== 'all' || S.supState !== 'all') && d.pillar === 'i18n'",
                html,
            )
            # The default Atlas list is one row per article; translations are
            # reachable from the i18n pillar or an explicit i18n directory.
            self.assertIn("if (S.pillar === 'all' && !S.dir && d.pillar === 'i18n') return false;", html)
            self.assertIn(
                "forPillars.filter(d => d.pillar !== 'i18n' || Boolean(S.dir)).length",
                html,
            )
            self.assertIn("function supportTagHtml", html)
            self.assertIn("data-sup-ext", html)
            self.assertIn("s-implemented", html)
            self.assertIn("s-implemented-untested", html)
            self.assertIn("已实现未测试", html)
            self.assertIn("计划中", html)
            self.assertIn("移植中", html)
            self.assertIn("不适用", html)
            self.assertIn("实验性", html)
            self.assertIn("默认关闭", html)
            self.assertIn(
                "'implemented','implemented-untested','partial','partial-untested',"
                "'planned','in-progress','not-applicable','not-ported'",
                html,
            )
            self.assertIn(".sup-tag .sup-state.s-implemented-untested{color:var(--coral)}", html)
            self.assertIn(".sup-tag .sup-state.s-planned{color:var(--slate)}", html)
            self.assertIn(".sup-tag .sup-state.s-in-progress{color:var(--blue)}", html)
            self.assertIn(".sup-tag .sup-state.s-not-applicable{color:var(--slate)}", html)
            self.assertIn(".sup-tag .sup-flag.experimental{color:var(--coral)}", html)
            self.assertIn("sup-ext-phobos", html)
            self.assertIn("sup-ext-ares", html)
            self.assertIn("--violet:#6f4f8f", html)
            self.assertIn("function updatedOf", html)
            self.assertIn("'drawer.updated'", html)
            self.assertIn("function pendingReviewPaths", html)
            self.assertIn("base: REVIEW_BASE_AT", html)
            self.assertIn('id="rv-export-delta"', html)
            self.assertIn('id="rv-pending"', html)
            self.assertIn("if (pending && !pending.has(f.path)) return false;", html)
            self.assertIn("function renderHealth", html)
            self.assertIn("function renderGaps", html)
            self.assertIn('data-view="health"', html)
            self.assertIn("function applyHash", html)
            self.assertIn("function hashFor", html)
            self.assertIn("'sort.updated'", html)
            self.assertIn('id="d-link"', html)
            # A malformed link must not leave the page unable to follow the address bar.
            self.assertIn("HASH_APPLYING = false;", html)
            self.assertIn("if (window.console) console.warn('atlas: link could not be applied'", html)
            self.assertIn("const oneOf = (value, allowed, fallback)", html)
            self.assertIn("openDrawer(d.id, lang)", html)
            # Review filters must show counts from the loaded data, not the template.
            self.assertIn("healthSel.innerHTML = healthOpts.map", html)
            self.assertIn("langSel.innerHTML = langOpts.map", html)
            self.assertIn('id="rv-clear"', html)
            # "All" clears every filter and never lights beside one.
            self.assertIn("['reset', 'all'", html)
            self.assertIn("class=\"chip-group\"", html)
            self.assertEqual(data["drift"]["items"], [])

    def test_difference_metadata_is_shared_and_kept_out_of_residuals(self):
        with tempfile.TemporaryDirectory() as tmp:
            docs = Path(tmp) / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "zh-CN").mkdir()
            (docs / "en" / "feature.md").write_text(
                "---\n"
                "title: Feature\n"
                "support:\n"
                "  - extension: Phobos\n"
                "    state: implemented\n"
                "differences:\n"
                "  - A `Forces` claim takes over the regroup.\n"
                "    It is deliberate.\n"
                "---\n\n"
                "# Feature\n\nText.\n\n## Residuals\n\nUnported work.\n",
                encoding="utf-8",
            )
            (docs / "zh-CN" / "feature.md").write_text(
                "# 功能\n\n译文。\n", encoding="utf-8"
            )
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            atlas = docs / "atlas"
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT,
                env=env,
                check=True,
                capture_output=True,
                text=True,
            )
            data = json.loads((atlas / "atlas-data.json").read_text(encoding="utf-8"))
            canonical = next(d for d in data["docs"] if d["path"] == "en/feature.md")
            translation = next(d for d in data["docs"] if d["path"] == "zh-CN/feature.md")
            expected = ["A Forces claim takes over the regroup. It is deliberate."]
            self.assertEqual(canonical["differences"], expected)
            self.assertEqual(translation["differences"], expected)
            self.assertEqual(canonical["residuals"], ["Residuals"])
            self.assertEqual(translation["residuals"], ["Residuals"])
            records = {r["path"]: r for r in data["files"]}
            self.assertEqual(records["en/feature.md"]["differences"], expected)
            self.assertEqual(records["zh-CN/feature.md"]["differences"], expected)
            html = (atlas / "index.html").read_text(encoding="utf-8")
            self.assertIn("function differenceTag", html)
            self.assertIn("rv-tag difference", html)
            self.assertIn("差异", html)

    def test_residual_sections_are_shared_with_translations(self):
        with tempfile.TemporaryDirectory() as tmp:
            docs = Path(tmp) / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "zh-CN").mkdir()
            (docs / "en" / "feature.md").write_text(
                "---\ntitle: Feature\nlang: en\n---\n\n"
                "# Feature\n\nText.\n\n"
                "## Residuals\n\nUnported behavior.\n",
                encoding="utf-8",
            )
            (docs / "zh-CN" / "feature.md").write_text(
                "---\ntitle: 功能\nlang: zh-CN\n---\n\n"
                "# 功能\n\n译文。\n\n"
                "## 残留\n\n未移植行为。\n",
                encoding="utf-8",
            )
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            atlas = docs / "atlas"
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT, env=env, check=True, capture_output=True, text=True,
            )
            data = json.loads((atlas / "atlas-data.json").read_text(encoding="utf-8"))
            canonical = next(d for d in data["docs"] if d["path"] == "en/feature.md")
            translation = next(d for d in data["docs"] if d["path"] == "zh-CN/feature.md")
            self.assertEqual(canonical["residuals"], ["Residuals"])
            self.assertEqual(translation["residuals"], ["Residuals"])
            records = {r["path"]: r for r in data["files"]}
            for path in ("en/feature.md", "zh-CN/feature.md"):
                self.assertEqual(records[path]["health"]["residual"], 1)
                self.assertEqual(
                    records[path]["health"]["residualHeadings"], ["Residuals"]
                )
            self.assertEqual(data["reviewMeta"]["residual"], 2)
            html = (atlas / "index.html").read_text(encoding="utf-8")
            self.assertIn("function residualTag", html)
            self.assertIn("data-rv-health=\"residual\"", html)
            self.assertIn("残留 ${healthCount('residual')}", html)
            self.assertIn("'stale', 'residual'", html)

    def test_residual_headings_ignore_code_fences(self):
        from tools.build_docs_atlas import residual_headings

        body = (
            "# RFC draft 尚未提交\n\n"
            "## Residuals\n\n"
            "```text\n# Residuals inside code\n```\n\n"
            "## Not included\n\n"
            "## 未包含\n\n"
            "### Not covered in part 2\n"
        )
        self.assertEqual(
            residual_headings(body),
            ["Residuals", "Not included", "未包含", "Not covered in part 2"],
        )

    def test_detail_view_uses_selected_translation_health(self):
        with tempfile.TemporaryDirectory() as tmp:
            docs = Path(tmp) / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "zh-CN").mkdir()
            (docs / "atlas").mkdir()
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            (docs / "en" / "page.md").write_text(
                "# Page\n\nText.\n", encoding="utf-8"
            )
            (docs / "zh-CN" / "page.md").write_text(
                "# 页面\n\n译文。\n", encoding="utf-8"
            )
            (docs / "atlas" / "translation-baseline.json").write_text(
                json.dumps({"translations": {"zh-CN/page.md": {
                    "source": "en/page.md", "sourceHash": "0" * 64,
                }}}),
                encoding="utf-8",
            )
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT, env=env, check=True, capture_output=True, text=True,
            )
            data = json.loads(
                (docs / "atlas" / "atlas-data.json").read_text(encoding="utf-8")
            )
            record = next(f for f in data["files"] if f["path"] == "zh-CN/page.md")
            self.assertTrue(record["health"]["stale"])
            html = (docs / "atlas" / "index.html").read_text(encoding="utf-8")
            self.assertIn("function staleTranslationTag", html)
            self.assertIn("const selected = FILE_BY_PATH.get(view.path)", html)
            self.assertIn("${selected ? selected.lines : d.lines}", html)
            self.assertIn('data-doc-health="stale"', html)

    def test_drift_reports_only_unresolved_references(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            docs = tmp / "docs"
            (docs / "en").mkdir(parents=True)
            (tmp / "src" / "sim").mkdir(parents=True)
            (tmp / "src" / "sim" / "combat.rs").write_text(
                "fn apply_damage() {}\n", encoding="utf-8"
            )
            (docs / "en" / "drift.md").write_text(
                "# Drift\n\n"
                "See `src/sim/combat.rs`, `src/sim/gone.rs`, "
                "`sim::combat::apply_damage`, `sim::combat::missing_step`, "
                "`std::fmt::Debug`, and `src/Ext/Techno/Hooks.cpp`.\n",
                encoding="utf-8",
            )
            (docs / "en" / "quiet.md").write_text("# Quiet\n", encoding="utf-8")
            (docs / "de").mkdir()
            (docs / "de" / "quiet.md").write_text("# Ruhig\n", encoding="utf-8")
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            atlas = docs / "atlas"
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT, env=env, check=True, capture_output=True, text=True,
            )
            data = json.loads((atlas / "atlas-data.json").read_text(encoding="utf-8"))
            refs = {(i["kind"], i["ref"]) for i in data["drift"]["items"]}
            self.assertIn(("path", "src/sim/gone.rs"), refs)
            self.assertIn(("symbol", "sim::combat::missing_step"), refs)
            self.assertNotIn(("path", "src/sim/combat.rs"), refs)
            self.assertNotIn(("symbol", "sim::combat::apply_damage"), refs)
            self.assertNotIn(("symbol", "std::fmt::Debug"), refs)
            # A C++ path from another project tree is not this repo's file.
            self.assertNotIn(("path", "src/Ext/Techno/Hooks.cpp"), refs)
            stats = data["drift"]["stats"]
            self.assertEqual(stats["paths"], 1)
            self.assertEqual(stats["symbols"], 1)
            self.assertEqual(stats["docs"], 1)
            # A review row for a translation opens that translation.
            de = next(f for f in data["files"] if f["path"] == "de/quiet.md")
            self.assertEqual(de["docLang"], "de")
            en = next(f for f in data["files"] if f["path"] == "en/quiet.md")
            self.assertIsNone(en["docLang"])

    def test_drift_is_quiet_without_a_src_tree(self):
        """A docs-only checkout cannot resolve code, so it must report nothing."""
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            docs = tmp / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "en" / "drift.md").write_text(
                "# Drift\n\nSee `src/sim/gone.rs` and `sim::combat::missing_step`.\n",
                encoding="utf-8",
            )
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            atlas = docs / "atlas"
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT, env=env, check=True, capture_output=True, text=True,
            )
            data = json.loads((atlas / "atlas-data.json").read_text(encoding="utf-8"))
            self.assertEqual(data["drift"]["items"], [])
            self.assertEqual(
                {k: v for k, v in data["drift"]["stats"].items() if k != "srcIdentifiers"},
                {"paths": 0, "symbols": 0, "docs": 0},
            )

    def test_legacy_untested_states_split_into_state_and_tested(self):
        from tools.build_docs_atlas import parse_support

        text = (
            "---\n"
            "support:\n"
            "  - extension: Phobos\n"
            "    state: implemented-untested\n"
            "  - extension: Ares\n"
            "    state: implemented_untested\n"
            "  - extension: NPatch\n"
            "    state: untested\n"
            "  - extension: Kratos\n"
            "    state: partial-untested\n"
            "---\n\n"
        )
        self.assertEqual(
            parse_support(text),
            [
                {
                    "extension": "Phobos", "state": "implemented",
                    "optional": False, "tested": False,
                },
                {
                    "extension": "Ares", "state": "implemented",
                    "optional": False, "tested": False,
                },
                {
                    "extension": "NPatch", "state": "implemented",
                    "optional": False, "tested": False,
                },
                {
                    "extension": "Kratos", "state": "partial",
                    "optional": False, "tested": False,
                },
            ],
        )

    def test_updated_metadata_and_git_log_parser(self):
        from tools.build_docs_atlas import analyse, parse_git_log

        log = (
            "\x002026-12-07\ndocs/en/new.md\n"
            "\x002026-12-06\ndocs/en/old.md\ndocs/de/old.md\nother/readme.md\n"
        )
        self.assertEqual(
            parse_git_log(log, "docs"),
            {
                "en/new.md": "2026-12-07",
                "en/old.md": "2026-12-06",
                "de/old.md": "2026-12-06",
            },
        )
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "page.md"
            page.write_text(
                "---\ntitle: Page\nupdated: 2026-12-07\n---\n\n# Page\n",
                encoding="utf-8",
            )
            self.assertEqual(analyse(page)["updated"], "2026-12-07")

    def test_index_and_bodies_are_split_and_stable(self):
        with tempfile.TemporaryDirectory() as tmp:
            docs = Path(tmp) / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "zh-CN").mkdir()
            (docs / "en" / "aarch64-linux.md").write_text(
                "# Building on arm64\n\nBuild with cargo.\n\n## Build\n\nRun cargo.\n",
                encoding="utf-8",
            )
            (docs / "zh-CN" / "aarch64-linux.md").write_text(
                "# 在 arm64 上构建\n\n用 cargo 构建。\n\n## 构建\n\n运行 cargo。\n",
                encoding="utf-8",
            )
            for lang in ("de", "ar", "ru", "sv", "th", "tr"):
                (docs / lang).mkdir()
                (docs / lang / "aarch64-linux.md").write_text(
                    f"# {lang}\n\nText {lang}.\n", encoding="utf-8"
                )
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            # Translated READMEs are not docs pages, though their names look
            # like translations of a docs/readme/README.md.
            (docs / "readme").mkdir()
            (docs / "readme" / "README.de.md").write_text("# VERA20k\n", encoding="utf-8")
            atlas = docs / "atlas"
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)

            def build():
                subprocess.run(
                    [sys.executable, "-m", "tools.build_docs_atlas"],
                    cwd=ROOT,
                    env=env,
                    check=True,
                    capture_output=True,
                    text=True,
                )
                data = json.loads((atlas / "atlas-data.json").read_text(encoding="utf-8"))
                return data, (atlas / "atlas-data.json").read_bytes()

            data, first_index = build()
            canonical = next(d for d in data["docs"] if d["path"] == "en/aarch64-linux.md")
            translation = next(d for d in data["docs"] if d["path"] == "zh-CN/aarch64-linux.md")
            self.assertNotIn("content", canonical)
            self.assertNotIn("langContent", data)
            self.assertEqual(translation["contentId"], canonical["id"])
            self.assertIn("zh-CN/aarch64-linux.md", data["langMeta"])
            self.assertFalse(any(d["path"].startswith("readme/") for d in data["docs"]))
            self.assertEqual(data["stats"]["enFlat"], 1)
            self.assertEqual(data["stats"]["entryPages"], 1)

            pack = json.loads(
                (atlas / "atlas-content" / f"{canonical['contentId']}.json").read_text(
                    encoding="utf-8"
                )
            )
            self.assertIn("en/aarch64-linux.md", pack["contents"])
            self.assertIn("zh-CN/aarch64-linux.md", pack["contents"])
            self.assertIn("Build with cargo.", pack["contents"]["en/aarch64-linux.md"])
            self.assertIn("用 cargo 构建。", pack["contents"]["zh-CN/aarch64-linux.md"])
            self.assertTrue(canonical["contentHash"])
            self.assertEqual(canonical["contentHash"], pack["version"])
            self.assertNotEqual(pack["version"], data["version"])

            langs = {"en", "de", "zh-CN", "ar", "ru", "sv", "th", "tr"}
            self.assertEqual(set(data["searchPacks"]), langs)
            for lang in langs:
                spec = data["searchPacks"][lang]
                self.assertEqual(spec["count"], 1)
                name = "atlas-search.json" if lang == "en" else f"atlas-search.{lang}.json"
                self.assertTrue((atlas / name).is_file())

            search = json.loads((atlas / "atlas-search.json").read_text(encoding="utf-8"))
            self.assertEqual([doc_id for doc_id, _ in search["docs"]], [canonical["id"]])
            self.assertIn("Build with cargo.", search["docs"][0][1])
            self.assertEqual(search["version"], data["searchPacks"]["en"]["hash"])
            self.assertNotEqual(search["version"], data["version"])

            data, second_index = build()
            self.assertEqual(first_index, second_index)
            self.assertEqual(data["version"], json.loads(first_index)["version"])

            html = (atlas / "index.html").read_text(encoding="utf-8")
            self.assertIn('id="rail-toggle"', html)
            self.assertIn('id="rail-scrim"', html)
            self.assertIn("body.rail-open .rail", html)
            self.assertIn('id="theme-toggle"', html)
            self.assertIn('html[data-theme="dark"]', html)
            self.assertIn("vera20k.atlas.theme", html)
            self.assertIn("en/ 平铺", html)
            self.assertIn('id="search-lang"', html)
            for lang in langs:
                self.assertIn(f'value="{lang}"', html)
            self.assertIn('id="atlas-tip"', html)
            self.assertIn("function showAtlasTip", html)
            self.assertIn('data-tip="${MONO(label)}"', html)
            self.assertIn(".d-outline button{flex:0 0 auto", html)
            self.assertIn(".d-outline{padding:10px 30px;max-height:74px;flex-wrap:wrap", html)
            self.assertNotIn("h1 .cursor{display:none}", html)
            self.assertIn("h1 .cursor{display:inline-block", html)
            self.assertIn("line-height:1.35;min-height:0", html)
            self.assertIn("const RV_MARK", html)
            self.assertIn('data-rv-mark="ai"', html)
            self.assertIn('data-rv-mark="human"', html)
            self.assertIn("AI 已审", html)
            self.assertIn("人工已审", html)

            (atlas / "review-state.json").write_text(
                json.dumps(
                    {
                        "version": 2,
                        "files": {
                            "en/aarch64-linux.md": {"status": "ok"},
                            "zh-CN/aarch64-linux.md": {"status": "todo", "ai": True},
                        },
                    }
                ),
                encoding="utf-8",
            )
            data, _ = build()
            self.assertEqual(data["review"]["version"], 2)
            english = data["review"]["files"]["en/aarch64-linux.md"]
            chinese = data["review"]["files"]["zh-CN/aarch64-linux.md"]
            self.assertEqual(english["status"], "ok")
            self.assertTrue(english["human"])
            self.assertFalse(english["ai"])
            self.assertEqual(chinese["status"], "ok")
            self.assertTrue(chinese["ai"])
            self.assertFalse(chinese["human"])


    def test_page_order_and_sizes_do_not_depend_on_the_host(self):
        """The Atlas numbers its documents by path, so the order may not follow
        the host: Windows compares paths case-folded, POSIX compares them byte
        by byte, and a CRLF checkout must not change a page's published size."""
        with tempfile.TemporaryDirectory() as tmp:
            docs = Path(tmp) / "docs"
            (docs / "en").mkdir(parents=True)
            (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
            (docs / "en" / "Networking.md").write_text(
                "# Networking\n\nText.\n", encoding="utf-8"
            )
            (docs / "en" / "aarch64-linux.md").write_text(
                "# arm64\n\nText.\n", encoding="utf-8"
            )
            page = "# Windows\n\nOne paragraph.\n\nAnother paragraph.\n"
            (docs / "en" / "crlf.md").write_bytes(
                page.replace("\n", "\r\n").encode("utf-8")
            )
            (docs / "en" / "lf.md").write_bytes(page.encode("utf-8"))
            env = os.environ.copy()
            env["VERA_DOCS_ROOT"] = str(docs)
            subprocess.run(
                [sys.executable, "-m", "tools.build_docs_atlas"],
                cwd=ROOT,
                env=env,
                check=True,
                capture_output=True,
                text=True,
            )
            data = json.loads(
                (docs / "atlas" / "atlas-data.json").read_text(encoding="utf-8")
            )
            self.assertEqual(
                [d["path"] for d in data["docs"]],
                ["en/Networking.md", "en/aarch64-linux.md", "en/crlf.md", "en/lf.md"],
            )
            crlf = next(d for d in data["docs"] if d["path"] == "en/crlf.md")
            lf = next(d for d in data["docs"] if d["path"] == "en/lf.md")
            self.assertEqual(crlf["bytes"], lf["bytes"])
            self.assertEqual(lf["bytes"], len(page.encode("utf-8")))

    def test_a_translation_is_not_stale_on_a_checkout_with_other_line_endings(self):
        """The baseline holds the English page's hash as the recording host
        read it: an LF checkout must accept a CRLF hash and the reverse, and a
        real edit still makes the translation stale."""
        import hashlib

        page = "# Page\n\nText.\n"
        lf_hash = hashlib.sha256(page.encode("utf-8")).hexdigest()
        crlf_hash = hashlib.sha256(page.replace("\n", "\r\n").encode("utf-8")).hexdigest()
        for checkout, recorded, edited, stale in [
            ("\n", crlf_hash, False, False),
            ("\r\n", lf_hash, False, False),
            ("\n", lf_hash, True, True),
            ("\n", crlf_hash, True, True),
        ]:
            with self.subTest(checkout=repr(checkout), edited=edited), \
                    tempfile.TemporaryDirectory() as tmp:
                docs = Path(tmp) / "docs"
                (docs / "en").mkdir(parents=True)
                (docs / "de").mkdir()
                (docs / "atlas").mkdir()
                (docs / "index.md").write_text("# Docs\n", encoding="utf-8")
                text = page + ("More.\n" if edited else "")
                (docs / "en" / "page.md").write_bytes(
                    text.replace("\n", checkout).encode("utf-8")
                )
                (docs / "de" / "page.md").write_text("# Seite\n\nText.\n", encoding="utf-8")
                (docs / "atlas" / "translation-baseline.json").write_text(
                    json.dumps({"translations": {"de/page.md": {
                        "source": "en/page.md", "sourceHash": recorded,
                    }}}),
                    encoding="utf-8",
                )
                env = os.environ.copy()
                env["VERA_DOCS_ROOT"] = str(docs)
                subprocess.run(
                    [sys.executable, "-m", "tools.build_docs_atlas"],
                    cwd=ROOT,
                    env=env,
                    check=True,
                    capture_output=True,
                    text=True,
                )
                data = json.loads(
                    (docs / "atlas" / "atlas-data.json").read_text(encoding="utf-8")
                )
                german = next(f for f in data["files"] if f["path"] == "de/page.md")
                self.assertTrue(german["health"]["baseline"])
                self.assertEqual(german["health"]["stale"], stale)


if __name__ == "__main__":
    unittest.main()
