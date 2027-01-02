"""Unit and synthetic-git tests for tools.code_index."""
from __future__ import annotations

import io
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest import mock

from tools import code_index

def _git(repo: Path, *args: str) -> None:
    subprocess.run(
        ["git", "-C", str(repo), *args],
        check=True,
        capture_output=True,
        text=True,
    )


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def _build_fixture_repo(root: Path) -> None:
    _write(
        root / "Cargo.toml",
        """[package]
name = "vera20k"
version = "0.0.1"
edition = "2024"

[workspace]
members = ["src/sim", "src/rules"]

[dependencies]
vera20k-sim = { path = "src/sim" }
vera20k-rules = { path = "src/rules" }
""",
    )
    _write(
        root / "src/rules/Cargo.toml",
        """[package]
name = "vera20k-rules"
version = "0.0.1"
edition = "2024"
""",
    )
    _write(
        root / "src/sim/Cargo.toml",
        """[package]
name = "vera20k-sim"
version = "0.0.1"
edition = "2024"

[dependencies]
vera20k-rules = { path = "../rules" }
""",
    )
    _write(
        root / "src/rules/types.rs",
        """//! Unit rule definitions.
/// Native VA 0x006F7CE0 reader for weapon damage.
pub fn read_weapon_damage(id: u32) -> i32 {
    let _ = id;
    10
}
""",
    )
    _write(
        root / "src/sim/combat/fire.rs",
        """//! Combat firing pipeline.
use crate::rules::types::read_weapon_damage;

// sim-scale deviation: batched target evaluation for 20k units
/// Resolves a projectile shot against its target (0x00701122).
pub fn resolve_shot(weapon_id: u32) -> i32 {
    read_weapon_damage(weapon_id)
}
""",
    )
    _write(
        root / "src/sim/combat/fire_tests.rs",
        """#[test]
fn smoke() {
    assert_eq!(1, 1);
}
""",
    )
    _write(
        root / "src/app/main.rs",
        """use vera20k_sim::combat::fire::resolve_shot;

pub fn tick_frame() -> i32 {
    resolve_shot(1)
}
""",
    )


class TestCodeIndex(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        _build_fixture_repo(self.root)
        _git(self.root, "init", "-b", "main")
        _git(self.root, "config", "user.email", "test@example.com")
        _git(self.root, "config", "user.name", "Test")
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "base")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_workspace_graph_and_transitive_downstream(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        self.assertEqual(set(graph.crates.keys()), {"vera20k", "vera20k-sim", "vera20k-rules"})
        self.assertEqual(graph.crate_of("src/rules/types.rs"), "vera20k-rules")
        self.assertEqual(graph.crate_of("src/sim/combat/fire.rs"), "vera20k-sim")
        self.assertEqual(graph.crate_of("src/app/main.rs"), "vera20k")
        self.assertEqual(
            graph.transitive_downstream({"vera20k-rules"}),
            ["vera20k", "vera20k-sim"],
        )

    def test_parse_extracts_symbols_uses_vas_and_sim_scale(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        data = (self.root / "src/sim/combat/fire.rs").read_bytes()
        pf = code_index.parse_rust_bytes("src/sim/combat/fire.rs", data, graph)
        self.assertEqual([s.name for s in pf.symbols], ["resolve_shot"])
        self.assertIn("crate::rules::types::read_weapon_damage", pf.uses)
        self.assertEqual([v.va for v in pf.vas], ["0x00701122"])
        self.assertEqual(pf.vas[0].item_name, "resolve_shot")
        self.assertEqual(pf.sim_scale_lines, (4,))
        self.assertEqual(pf.layer_violations, ())

    def test_incremental_sqlite_cache_and_fts_search(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        con, updated1 = code_index.open_and_sync_index(self.root, graph, use_cache=True)
        con.close()
        self.assertGreaterEqual(updated1, 4)

        con, updated2 = code_index.open_and_sync_index(self.root, graph, use_cache=True)
        con.close()
        self.assertEqual(updated2, 0)

        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = code_index.main(["--root", str(self.root), "search", "projectile", "--json"])
        self.assertEqual(rc, 0)
        rows = json.loads(buf.getvalue())
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["rel_path"], "src/sim/combat/fire.rs")

    def test_pr_assess_low_risk_private_edit(self) -> None:
        _git(self.root, "checkout", "-b", "feat-low")
        _write(
            self.root / "src/sim/combat/fire.rs",
            """//! Combat firing pipeline.
use crate::rules::types::read_weapon_damage;

// sim-scale deviation: batched target evaluation for 20k units
/// Resolves a projectile shot against its target (0x00701122).
pub fn resolve_shot(weapon_id: u32) -> i32 {
    let base = read_weapon_damage(weapon_id);
    base + 1
}
""",
        )
        _write(
            self.root / "src/sim/combat/fire_tests.rs",
            """#[test]
fn smoke() {
    assert_eq!(2, 2);
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "private tweak")
        a = code_index.assess_changes(
            self.root,
            ["src/sim/combat/fire.rs", "src/sim/combat/fire_tests.rs"],
            "main",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertEqual(a.pub_changed, [])
        self.assertEqual(a.pub_removed, [])
        self.assertEqual(a.alerts, [])
        self.assertIn(a.tier, ("TRIVIAL", "LOW"))

    def test_pr_assess_detects_canon_drift_and_layer_violation(self) -> None:
        _git(self.root, "checkout", "-b", "feat-drift")
        _write(
            self.root / "src/sim/combat/fire.rs",
            """//! Combat firing pipeline.
use crate::rules::types::read_weapon_damage;
use crate::render::draw_sprite;

/// Competing VA 0x006F7CE0 port and changed pub signature.
pub fn resolve_shot(weapon_id: u32, bonus: i32) -> i32 {
    let _ = draw_sprite;
    read_weapon_damage(weapon_id) + bonus
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "drift")
        a = code_index.assess_changes(
            self.root,
            ["src/sim/combat/fire.rs"],
            "main",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        alert_kinds = {x["kind"] for x in a.alerts}
        self.assertIn("layer-rule", alert_kinds)
        self.assertIn("sim-scale", alert_kinds)
        self.assertIn("competing-va", alert_kinds)
        self.assertIn("missing-tests", alert_kinds)
        self.assertEqual(a.tier, "CRITICAL")
        self.assertEqual(len(a.pub_changed), 1)
        self.assertIn("vera20k", a.downstream_crates)

        md = code_index.format_assessment_markdown(a)
        self.assertIn("CRITICAL", md)
        self.assertIn("layer-rule", md)
        self.assertIn("competing-va", md)

    def test_pr_assess_flags_protected_path(self) -> None:
        _git(self.root, "checkout", "-b", "feat-prot")
        _write(self.root / "AGENTS.md", "# edited\n")
        _write(self.root / "tools/code_index.py", "# edited\n")
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "agents edit")
        a = code_index.assess_changes(
            self.root,
            ["AGENTS.md", "tools/code_index.py"],
            "main",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertIn("protected-path", {x["kind"] for x in a.alerts})
        self.assertEqual(a.protected_paths, ["AGENTS.md", "tools/code_index.py"])

    def test_inline_test_blocks_excluded_from_prod_anchors(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        src = '''//! Production doc.
use crate::rules::types::read_weapon_damage;

/// Resolves a shot (0x00701122).
pub fn resolve_shot() -> i32 {
    read_weapon_damage(1)
}

#[cfg(test)]
mod tests {
    use crate::render::draw_sprite;

    // sim-scale deviation: test-only marker
    /// Test helper (0x006F7CE0).
    pub fn test_helper() {
        let _ = draw_sprite;
    }
}
'''
        pf = code_index.parse_rust_bytes("src/sim/combat/fire.rs", src.encode(), graph)
        self.assertEqual([s.name for s in pf.symbols], ["resolve_shot"])
        self.assertEqual(pf.uses, ("crate::rules::types::read_weapon_damage",))
        self.assertEqual([v.va for v in pf.vas], ["0x00701122"])
        self.assertEqual(pf.sim_scale_lines, ())
        self.assertEqual(pf.layer_violations, ())

    def test_inline_test_only_change_counts_as_test_and_trivial(self) -> None:
        _git(self.root, "checkout", "-b", "feat-inline-test")
        base_text = (self.root / "src/sim/combat/fire.rs").read_text(encoding="utf-8")
        _write(
            self.root / "src/sim/combat/fire.rs",
            base_text
            + "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn inline() {\n        assert_eq!(1, 1);\n    }\n}\n",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "inline test")
        a = code_index.assess_changes(
            self.root,
            ["src/sim/combat/fire.rs"],
            "main",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertEqual(a.prod_files, 0)
        self.assertEqual(a.test_files, 1)
        self.assertEqual(a.prod_sloc_delta, 0)
        self.assertEqual(a.downstream_crates, [])
        self.assertEqual(a.direct_importers, [])
        self.assertEqual(a.alerts, [])
        self.assertEqual(a.tier, "TRIVIAL")

    def test_duplicate_pub_methods_across_impls_do_not_collide(self) -> None:
        _git(self.root, "checkout", "-b", "feat-dup")
        _write(
            self.root / "src/rules/dup.rs",
            """pub struct A;
pub struct B;

impl A {
    pub fn new(x: u32) -> Self {
        let _ = x;
        Self
    }
}

impl B {
    pub fn new() -> Self {
        Self
    }
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "dup base")
        _write(
            self.root / "src/rules/dup.rs",
            """pub struct A;
pub struct B;

impl A {
    pub fn new(x: u32, y: u32) -> Self {
        let _ = (x, y);
        Self
    }
}

impl B {
    pub fn new() -> Self {
        Self
    }
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "dup change")
        a = code_index.assess_changes(
            self.root,
            ["src/rules/dup.rs"],
            "HEAD^",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertEqual(a.pub_added, [])
        self.assertEqual(a.pub_removed, [])
        self.assertEqual(len(a.pub_changed), 1)
        self.assertEqual(a.pub_changed[0]["name"], "new")
        self.assertIn("y: u32", a.pub_changed[0]["after"])

    def test_super_path_ref_is_not_a_layer_violation(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        safe = "use super::render::draw_sprite;\npub fn use_it() {}\n"
        pf = code_index.parse_rust_bytes("src/sim/combat/fire.rs", safe.encode(), graph)
        self.assertEqual(pf.layer_violations, ())
        bad = "use crate::render::draw_sprite;\npub fn use_it() {}\n"
        pf_bad = code_index.parse_rust_bytes("src/sim/combat/fire.rs", bad.encode(), graph)
        self.assertEqual(pf_bad.layer_violations, ("sim->render",))

    def test_c_raw_strings_are_masked(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        src = '''pub fn real_fn() -> &'static core::ffi::CStr {
    cr#"
    use crate::render::fake_import;
    pub fn fake_fn() {}
    "#
}
'''
        pf = code_index.parse_rust_bytes("src/sim/combat/fire.rs", src.encode(), graph)
        self.assertEqual([s.name for s in pf.symbols], ["real_fn"])
        self.assertEqual(pf.uses, ())
        self.assertEqual(pf.layer_violations, ())

    def test_reverse_importers_match_on_path_boundaries(self) -> None:
        _write(
            self.root / "src/sim/combat/backfire.rs",
            "use crate::sim::combat::backfire::boom;\n",
        )
        _write(
            self.root / "src/sim/combat/uses_fire.rs",
            "use crate::sim::combat::fire::resolve_shot;\n",
        )
        graph = code_index.load_workspace_graph(self.root)
        con, _ = code_index.open_and_sync_index(self.root, graph, use_cache=False)
        try:
            importers = code_index.find_reverse_importers(con, ["src/sim/combat/fire.rs"])
        finally:
            con.close()
        self.assertIn("src/sim/combat/uses_fire.rs", importers)
        self.assertNotIn("src/sim/combat/backfire.rs", importers)

    def test_files_worktree_catches_touched_sim_scale_marker(self) -> None:
        _write(
            self.root / "src/sim/combat/fire.rs",
            """//! Combat firing pipeline.
use crate::rules::types::read_weapon_damage;

// sim-scale deviation: batched target evaluation for 21k units
/// Resolves a projectile shot against its target (0x00701122).
pub fn resolve_shot(weapon_id: u32) -> i32 {
    read_weapon_damage(weapon_id)
}
""",
        )
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = code_index.main([
                "--root",
                str(self.root),
                "--no-cache",
                "pr-assess",
                "--files",
                "src/sim/combat/fire.rs",
                "--json",
            ])
        self.assertEqual(rc, 0)
        payload = json.loads(buf.getvalue())
        self.assertIn("sim-scale", {a["kind"] for a in payload["alerts"]})

    def test_markdown_notes_truncated_api_and_downstream_lists(self) -> None:
        a = code_index.Assessment(
            base_ref="main",
            head_ref="HEAD",
            tier="HIGH",
            score=50,
            files_touched=1,
            prod_files=1,
            test_files=0,
            prod_sloc_delta=1,
            test_sloc_delta=0,
            touched_crates=["vera20k"],
            downstream_crates=[f"dep-{i}" for i in range(38)],
            touched_subsystems=[],
            pub_added=[],
            pub_removed=[],
            pub_changed=[
                {
                    "file": "src/lib.rs",
                    "crate": "vera20k",
                    "kind": "fn",
                    "name": f"changed_{i}",
                    "line": i + 1,
                    "before": "pub fn old()",
                    "after": "pub fn new()",
                }
                for i in range(25)
            ],
            direct_importers=[],
            unsafe_delta=0,
            unwrap_delta=0,
            clone_delta=0,
            monoliths_touched=[],
            alerts=[],
            top_targets=[],
            protected_paths=[],
            clean_checks=[],
        )
        md = code_index.format_assessment_markdown(a)
        self.assertIn("(+18 more)", md)
        self.assertIn("(+5 more API changes)", md)

    def test_scanner_handles_nested_block_comments_and_raw_strings(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        src = '''/* outer comment
/* nested comment */
use crate::render::fake_import;
pub fn fake_commented_fn() {}
*/
pub fn real_fn() -> &'static str {
    r#"
    use crate::audio::not_an_import;
    pub fn fake_raw_fn() {}
    /* not a comment
    "#
}
'''
        pf = code_index.parse_rust_bytes("src/sim/combat/fire.rs", src.encode("utf-8"), graph)
        self.assertEqual([s.name for s in pf.symbols], ["real_fn"])
        self.assertEqual(pf.uses, ())
        self.assertEqual(pf.layer_violations, ())

    def test_generic_leaf_stems_are_excluded(self) -> None:
        stems = code_index._file_stem_tokens("src/sim/combat/state.rs")
        self.assertIn("sim::combat::state", stems)
        self.assertIn("combat::state", stems)
        self.assertNotIn("state", stems)

    def test_group_tests_file_owner_and_explicit_targets_override_src_prefix(self) -> None:
        _write(
            self.root / "Cargo.toml",
            """[package]
name = "vera20k"
version = "0.0.1"
edition = "2024"

[workspace]
members = ["src", "src/app/leaf"]

[lib]
path = "src/lib.rs"

[[bin]]
name = "asset"
path = "src/bin/asset.rs"

[dependencies]
vera20k-core = { path = "src" }
vera20k-app-leaf = { path = "src/app/leaf" }
""",
        )
        _write(
            self.root / "src/Cargo.toml",
            """[package]
name = "vera20k-core"
version = "0.0.1"
edition = "2024"

[lib]
path = "core_lib.rs"
""",
        )
        _write(
            self.root / "src/app/leaf/Cargo.toml",
            """[package]
name = "vera20k-app-leaf"
version = "0.0.1"
edition = "2024"

[lib]
path = "lib.rs"

[package.metadata.test-groups]
leaf = ["app_bundle"]
""",
        )
        _write(self.root / "src/lib.rs", "pub mod app;\n")
        _write(self.root / "src/core_lib.rs", "pub fn core() {}\n")
        _write(self.root / "src/bin/asset.rs", "fn main() {}\n")
        _write(
            self.root / "src/app/leaf/lib.rs",
            '#[path = "../app_bundle.rs"]\npub mod app_bundle;\n',
        )
        _write(self.root / "src/app/app_bundle.rs", "pub struct Bundle;\n")

        graph = code_index.load_workspace_graph(self.root)
        self.assertEqual(graph.crate_of("src/app/app_bundle.rs"), "vera20k-app-leaf")
        self.assertEqual(graph.crate_of("src/bin/asset.rs"), "vera20k")
        self.assertEqual(graph.crate_of("src/lib.rs"), "vera20k")
        self.assertEqual(graph.crate_of("src/core_lib.rs"), "vera20k-core")

    def test_cfg_test_support_mod_is_excluded_from_prod(self) -> None:
        graph = code_index.load_workspace_graph(self.root)
        src = '''pub fn real_prod() -> i32 {
    1
}

#[cfg(any(test, feature = "test-support"))]
mod test_support {
    use crate::render::draw_sprite;

    pub fn fake_support_fn() {
        let _ = draw_sprite;
    }
}
'''
        pf = code_index.parse_rust_bytes("src/sim/combat/fire.rs", src.encode("utf-8"), graph)
        self.assertEqual([s.name for s in pf.symbols], ["real_prod"])
        self.assertEqual(pf.uses, ())
        self.assertEqual(pf.layer_violations, ())
        self.assertGreater(pf.test_sloc, 0)

    def test_pure_test_pub_changes_do_not_inflate_api_churn_or_score(self) -> None:
        _git(self.root, "checkout", "-b", "feat-test-pub")
        _write(
            self.root / "src/sim/combat/fire_tests.rs",
            """pub fn helper(a: i32) -> i32 { a }
#[test]
fn smoke() {
    assert_eq!(helper(1), 1);
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "add test pub helper")
        _write(
            self.root / "src/sim/combat/fire_tests.rs",
            """pub fn helper(a: i32, b: i32) -> i32 { a + b }
#[test]
fn smoke() {
    assert_eq!(helper(1, 2), 3);
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "change test pub helper")

        a = code_index.assess_changes(
            self.root,
            ["src/sim/combat/fire_tests.rs"],
            "HEAD^",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertEqual(a.pub_added, [])
        self.assertEqual(a.pub_changed, [])
        self.assertEqual(a.pub_removed, [])
        self.assertEqual(a.score, 0)
        self.assertEqual(a.tier, "TRIVIAL")

    def test_base_diff_uses_merge_base_when_main_advances(self) -> None:
        _git(self.root, "checkout", "-b", "feat-branch")
        _write(
            self.root / "src/sim/combat/fire.rs",
            """//! Combat firing pipeline.
use crate::rules::types::read_weapon_damage;

// sim-scale deviation: batched target evaluation for 20k units
/// Resolves a projectile shot against its target (0x00701122).
pub fn resolve_shot(weapon_id: u32) -> i32 {
    read_weapon_damage(weapon_id) + 2
}
""",
        )
        _write(
            self.root / "src/sim/combat/fire_tests.rs",
            """#[test]
fn smoke() {
    assert_eq!(3, 3);
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "branch edit")

        # Advance main with an unrelated breaking change on the same file.
        _git(self.root, "checkout", "main")
        _write(
            self.root / "src/sim/combat/fire.rs",
            """//! Combat firing pipeline.
use crate::rules::types::read_weapon_damage;
use crate::render::draw_sprite;

pub fn resolve_shot(weapon_id: u32, extra: i32) -> i32 {
    let _ = draw_sprite;
    read_weapon_damage(weapon_id) + extra
}
""",
        )
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "main advanced")
        _git(self.root, "checkout", "feat-branch")

        a = code_index.assess_changes(
            self.root,
            ["src/sim/combat/fire.rs", "src/sim/combat/fire_tests.rs"],
            "main",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertEqual(a.pub_changed, [])
        self.assertEqual(a.alerts, [])
        self.assertIn(a.tier, ("TRIVIAL", "LOW"))

    def test_non_rust_diff_skips_rust_index_scan(self) -> None:
        with mock.patch.object(
            code_index,
            "open_and_sync_index",
            side_effect=AssertionError("non-Rust PR should not scan Rust workspace"),
        ):
            a = code_index.assess_changes(
                self.root,
                ["AGENTS.md"],
                "main",
                "HEAD",
                use_cache=False,
                head_from_git=True,
            )
        self.assertEqual(a.protected_paths, ["AGENTS.md"])
        self.assertEqual(a.prod_files, 0)
        self.assertEqual(a.test_files, 0)

    def test_nested_protected_files_are_included(self) -> None:
        for path in (
            "src/AGENTS.md", "Crate/agents.override.md", "nested/CLAUDE.local.md",
            "src/render/build.rs", "crates/child/Cargo.toml", ".cargo/config.toml",
            ".codex/hooks.json", ".vscode/settings.json", "tools/cargo_run.py",
            "android/gradle/wrapper/gradle-wrapper.jar", "tools/task.ps1",
        ):
            with self.subTest(path=path):
                self.assertTrue(code_index._is_protected_path(path))
        self.assertFalse(code_index._is_protected_path("src/sim/rebuild.rs"))

    def test_export_eva_topology_and_binary_roundtrip(self) -> None:
        out_dir = self.root / "eva_out"
        rc = code_index.main([
            "--root", str(self.root),
            "--no-cache",
            "export-eva",
            "--out", str(out_dir),
            "--generated-utc", "2026-12-29T00:00:00Z",
        ])
        self.assertEqual(rc, 0)
        topo = json.loads((out_dir / "topology.json").read_text(encoding="utf-8"))
        self.assertEqual(len(topo["meta"]["commit_sha"]), 40)
        self.assertEqual(topo["meta"]["crate_count"], 3)
        self.assertEqual(topo["meta"]["prod_file_count"], 3)
        self.assertEqual(topo["meta"]["test_file_count"], 1)
        rel_paths = [f[0] for f in topo["files"]]
        self.assertNotIn("src/sim/combat/fire_tests.rs", rel_paths)
        self.assertEqual(topo["crates"][0]["package"], "vera20k-rules")
        self.assertEqual(topo["crates"][0]["transitive_rdeps"], 2)
        fire_entry = next(f for f in topo["files"] if f[0] == "src/sim/combat/fire.rs")
        self.assertEqual(fire_entry[5], [4])

        buf = (out_dir / "code-index.bin").read_bytes()
        self.assertEqual(len(buf) % 4, 0)
        magic, ver, flags, prod_cnt, *dirs = struct.unpack_from("<8sHHI" + "III" * 4, buf, 0)
        self.assertEqual(magic, b"EVACOD01")
        self.assertEqual((ver, flags, prod_cnt), (1, 0, 3))
        fts_off, fts_cnt, fts_pay, sym_off, sym_cnt, sym_pay, va_off, va_cnt, va_pay, rev_off, rev_cnt, rev_pay = dirs

        def _read_str_postings(sec_off: int, sec_cnt: int, pay_off: int) -> dict[str, list[int]]:
            str_base = sec_off + sec_cnt * 12
            res: dict[str, list[int]] = {}
            for i in range(sec_cnt):
                so, sl, pc, pi = struct.unpack_from("<IHHI", buf, sec_off + i * 12)
                key = buf[str_base + so : str_base + so + sl].decode("utf-8")
                res[key] = list(struct.unpack_from(f"<{pc}H", buf, pay_off + pi * 2))
            return res

        fts = _read_str_postings(fts_off, fts_cnt, fts_pay)
        self.assertIn("weapon", fts)
        self.assertTrue(any(k.startswith("resolv") for k in fts))
        rev = _read_str_postings(rev_off, rev_cnt, rev_pay)
        self.assertNotIn("types", rev)
        self.assertIn("src/sim/combat/fire.rs", [rel_paths[i] for i in rev["read_weapon_damage"]])
        self.assertIn("src/app/main.rs", [rel_paths[i] for i in rev["fire"]])

        sym_str_base = sym_off + sym_cnt * 12
        syms: dict[str, list[tuple[str, int]]] = {}
        for i in range(sym_cnt):
            so, sl, dc, di = struct.unpack_from("<IHHI", buf, sym_off + i * 12)
            name = buf[sym_str_base + so : sym_str_base + so + sl].decode("utf-8")
            syms[name] = [
                (rel_paths[struct.unpack_from("<HBBI", buf, sym_pay + (di + j) * 8)[0]],
                 struct.unpack_from("<HBBI", buf, sym_pay + (di + j) * 8)[3])
                for j in range(dc)
            ]
        self.assertIn("resolve_shot", syms)
        self.assertEqual(syms["resolve_shot"][0][0], "src/sim/combat/fire.rs")

        vas: dict[int, list[str]] = {}
        for i in range(va_cnt):
            va_u32, rc_cnt, _, ri = struct.unpack_from("<IHHI", buf, va_off + i * 12)
            vas[va_u32] = [
                rel_paths[struct.unpack_from("<HHI", buf, va_pay + (ri + j) * 8)[0]]
                for j in range(rc_cnt)
            ]
        self.assertEqual(vas[0x006F7CE0], ["src/rules/types.rs"])
        self.assertEqual(vas[0x00701122], ["src/sim/combat/fire.rs"])

    def test_export_eva_is_byte_deterministic(self) -> None:
        d1 = self.root / "eva_1"
        d2 = self.root / "eva_2"
        for d in (d1, d2):
            code_index.main([
                "--root", str(self.root),
                "--no-cache",
                "export-eva",
                "--out", str(d),
                "--generated-utc", "2026-12-29T00:00:00Z",
            ])
        self.assertEqual((d1 / "topology.json").read_bytes(), (d2 / "topology.json").read_bytes())
        self.assertEqual((d1 / "code-index.bin").read_bytes(), (d2 / "code-index.bin").read_bytes())


if __name__ == "__main__":
    unittest.main()
