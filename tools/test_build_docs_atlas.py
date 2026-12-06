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
                "support:\n"
                "  - extension: Phobos\n"
                "    state: implemented\n"
                "    optional: true\n"
                "  - extension: npatch\n"
                "    state: partial\n"
                "  - extension: Ares\n"
                "    state: shipped\n"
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
                {"extension": "Phobos", "state": "implemented", "optional": True},
                {"extension": "NPatch", "state": "partial", "optional": False},
                {"extension": "Ares", "state": "unknown", "optional": False},
            ]
            canonical = next(d for d in data["docs"] if d["path"] == "en/feature.md")
            translation = next(d for d in data["docs"] if d["path"] == "zh-CN/feature.md")
            self.assertEqual(canonical["support"], expected)
            self.assertEqual(translation["support"], expected)
            records = {r["path"]: r for r in data["files"]}
            self.assertEqual(records["en/feature.md"]["support"], expected)
            self.assertEqual(records["zh-CN/feature.md"]["support"], expected)
            html = (atlas / "index.html").read_text(encoding="utf-8")
            self.assertIn("function supportTagHtml", html)
            self.assertIn("data-sup-ext", html)
            self.assertIn("s-implemented", html)
            self.assertIn("sup-ext-phobos", html)
            self.assertIn("sup-ext-ares", html)
            self.assertIn("--violet:#6f4f8f", html)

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


if __name__ == "__main__":
    unittest.main()
