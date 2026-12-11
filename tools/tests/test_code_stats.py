"""Unit tests for tools.code_stats."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from tools import code_stats


class CodeStatsTests(unittest.TestCase):
    def test_analyze_rust_bytes_splits_prod_test_and_comments(self) -> None:
        src = b"""\
// Header comment with TODO marker
/* multi-line
   block comment with .unwrap() and unsafe {} */
pub fn tick(x: Option<i32>) -> i32 {
    let quote_ch = '"';
    let _ = quote_ch;
    let s = "string with .unwrap() and unsafe {}";
    let _ = s.clone();
    unsafe { x.unwrap() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn works() {
        let v: Option<i32> = Some(1);
        assert_eq!(v.unwrap(), 1);
    }
}
"""
        m = code_stats.analyze_rust_bytes("src/sim/combat/fire.rs", src)
        self.assertEqual(m.comment_lines, 3)
        self.assertEqual(m.prod_sloc, 7)
        self.assertGreaterEqual(m.test_sloc, 6)
        self.assertEqual(m.unsafe_blocks, 1)
        # String literal & test module .unwrap() calls must not count as production unwraps.
        self.assertEqual(m.prod_unwraps, 1)
        self.assertEqual(m.prod_clones, 1)
        self.assertEqual(m.todo_markers, 1)

    def test_subsystem_routing_covers_current_and_legacy_layouts(self) -> None:
        self.assertEqual(code_stats.subsystem_of("src/sim/combat/warhead.rs"), "sim/combat")
        self.assertEqual(code_stats.subsystem_of("src/sim/team_script_vm/mod.rs"), "sim/ai-and-scripts")
        self.assertEqual(code_stats.subsystem_of("src/sim/infantry.rs"), "sim/entities")
        self.assertEqual(code_stats.subsystem_of("src/app/presentation/state.rs"), "app/presentation")
        self.assertEqual(code_stats.subsystem_of("src/app_instances/foo.rs"), "app/presentation")
        self.assertEqual(code_stats.subsystem_of("crates/wasm-ext/src/lib.rs"), "crates/wasm-ext")
        self.assertEqual(code_stats.subsystem_of("services/relay/src/main.rs"), "services/relay")
        self.assertEqual(code_stats.subsystem_of("tests/smoke.rs"), "sim/scenario-tests")

    def test_parse_arch_ratchets(self) -> None:
        mod_rs = """
        const FROZEN_EXCEPTIONS: &[(&str, &str)] = &[];
        const LEGACY_READ_COUNT: usize = 15;
        const KNOT_COUNT: usize = 459;
        const COLD_KNOT_COUNT: usize = 130;
        """
        owners_rs = """
        const CELLS_TO_REMOVE: &[(&str, usize, Why)] = &[
            ("app/a.rs", 3, OWNERLESS),
            ("render/b.rs", 5, SHARED_DRAW),
        ];
        const STATICS_TO_REMOVE: &[(&str, &str, usize, Why)] = &[
            ("i18n/mod.rs", "Atomic*", 4, PLAY_STATE),
        ];
        """
        r = code_stats.parse_arch_ratchets(mod_rs, owners_rs)
        self.assertEqual(r["layer_exceptions"], 0)
        self.assertEqual(r["hot_knots"], 459)
        self.assertEqual(r["cold_knots"], 130)
        self.assertEqual(r["legacy_ini_reads"], 15)
        self.assertEqual(r["cells_to_remove"], 8)
        self.assertEqual(r["statics_to_remove"], 4)

    def test_end_to_end_scan_record_and_build_in_temp_repo(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.email", "test@example.com"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.name", "Test"], cwd=repo, check=True)

            (repo / "src" / "util").mkdir(parents=True)
            (repo / "src" / "util" / "lib.rs").write_text(
                "pub fn clamp_val(x: i32) -> i32 { x.max(0) }\n", encoding="utf-8"
            )
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=repo, check=True)

            snap = code_stats.scan_worktree(repo)
            with code_stats.GitBlobScanner(repo) as scanner:
                commit_snap = scanner.scan_commit("HEAD")
            self.assertEqual(
                snap["subsystems"]["util"]["tree_hash"],
                commit_snap["subsystems"]["util"]["tree_hash"],
            )

            ledger_path = repo / "docs" / "stats" / "rust-grades.json"
            grade_input = repo / "grade_in.json"
            grade_input.write_text(
                json.dumps(
                    {
                        "subsystems": {
                            "util": {
                                "tree_hash": snap["subsystems"]["util"]["tree_hash"],
                                "graded_commit": snap["summary"]["commit"],
                                "pillars": {
                                    "idiomatic_rust": 90,
                                    "ownership_modularity": 92,
                                    "safety_resilience": 94,
                                    "engine_craft": 88,
                                    "test_confidence": 86,
                                },
                                "tech_debt_pct": 10,
                                "summary": "Clean pure helper functions.",
                                "strengths": ["Zero unsafe"],
                                "debt_items": [
                                    {
                                        "file": "src/util/lib.rs",
                                        "issue": "Add unit tests for negative boundary</script>",
                                        "impact": "low",
                                    }
                                ],
                            }
                        }
                    }
                ),
                encoding="utf-8",
            )
            rc = code_stats.main(
                ["--repo", str(repo), "record", "--input", str(grade_input), "--ledger", str(ledger_path)]
            )
            self.assertEqual(rc, 0)

            payload = code_stats.build_stats_site(repo)
            self.assertEqual(payload["health"]["verified_sloc_pct"], 100.0)
            self.assertEqual(payload["health"]["grade"], "A-")

            html_text = (repo / "docs" / "stats" / "index.html").read_text(encoding="utf-8")
            # Ensure </script> inside JSON payload is escaped so HTML script block cannot break.
            self.assertNotIn("boundary</script>", html_text)
            self.assertTrue((repo / "docs" / "stats" / "badges" / "rust-loc.svg").is_file())
            self.assertTrue((repo / "docs" / "stats" / "badges" / "rust-health.svg").is_file())
            self.assertTrue((repo / "docs" / "stats" / "badges" / "tech-debt.svg").is_file())


if __name__ == "__main__":
    unittest.main()
