"""Unit and synthetic-git tests for tools.code_index."""
from __future__ import annotations

import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout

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
        _git(self.root, "add", "-A")
        _git(self.root, "commit", "-m", "agents edit")
        a = code_index.assess_changes(
            self.root,
            ["AGENTS.md"],
            "main",
            "HEAD",
            use_cache=False,
            head_from_git=True,
        )
        self.assertIn("protected-path", {x["kind"] for x in a.alerts})
        self.assertEqual(a.protected_paths, ["AGENTS.md"])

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


if __name__ == "__main__":
    unittest.main()
