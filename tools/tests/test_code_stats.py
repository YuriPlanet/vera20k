"""Unit tests for tools.code_stats."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from tools import code_stats


class CodeStatsTests(unittest.TestCase):
    def test_analyze_rust_bytes_handles_line_continuations_multiline_strings_and_char_quotes(self) -> None:
        src = br"""// Header comment with TODO marker
/* multi-line
   block comment with .unwrap() and unsafe {} */
pub fn tick(x: Option<i32>) -> i32 {
    let quote_ch = '"';
    let cont = "line continued \
        still inside string with r\"";
    let after = "invalid_cursor";
    let shader = r#"
        fn main() {}
        let inner = 1;
    "#;
    let _ = (quote_ch, cont, after, shader.clone());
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
        # Only the 3 genuine comment lines at top must count as comments (multiline strings are SLOC).
        self.assertEqual(m.comment_lines, 3)
        self.assertEqual(m.prod_sloc, 12)
        self.assertEqual(m.test_sloc, 8)
        self.assertEqual(m.unsafe_blocks, 1)
        self.assertEqual(m.prod_unwraps, 1)
        self.assertEqual(m.prod_clones, 1)
        self.assertEqual(m.todo_markers, 1)
        self.assertEqual(m.test_fns, 1)

    def test_vera_test_group_cfgs_and_external_test_mod_declarations(self) -> None:
        src = b"""\
#[cfg(test)]
mod external_tests;

pub fn real_prod_after_external_mod(v: Option<u32>) -> u32 {
    unsafe { v.unwrap() }
}

#[cfg(
    all(
        test,
        tests_combat_group
    )
)]
mod grouped_inline_tests {
    #[test]
    fn grouped() {
        let a: Option<u32> = Some(7);
        assert_eq!(a.unwrap(), 7);
    }
}

#[cfg(any(test, feature = "test-support"))]
mod test_support_helpers {
    pub fn helper(v: Option<u32>) -> u32 {
        v.unwrap()
    }
}

pub fn trailing_prod() -> u32 {
    42
}
"""
        m = code_stats.analyze_rust_bytes("src/sim/world/aircraft_move.rs", src)
        # Both production functions (before and after grouped_inline_tests, and after mod external_tests;)
        # must stay in prod_sloc; grouped_inline_tests and test-support unwraps must NOT pollute prod_unwraps.
        self.assertEqual(m.prod_sloc, 6)
        self.assertGreaterEqual(m.test_sloc, 17)
        self.assertEqual(m.unsafe_blocks, 1)
        self.assertEqual(m.prod_unwraps, 1)

    def test_subsystem_routing_covers_current_and_legacy_layouts(self) -> None:
        self.assertEqual(code_stats.subsystem_of("src/sim/combat/warhead.rs"), "sim/combat")
        self.assertEqual(code_stats.subsystem_of("src/sim/team_script_vm/mod.rs"), "sim/ai-and-scripts")
        self.assertEqual(code_stats.subsystem_of("src/sim/infantry.rs"), "sim/entities")
        self.assertEqual(code_stats.subsystem_of("src/app/presentation/state.rs"), "app/presentation")
        self.assertEqual(code_stats.subsystem_of("src/app_instances/foo.rs"), "app/presentation")
        self.assertEqual(code_stats.subsystem_of("crates/wasm-ext/src/lib.rs"), "crates/wasm-ext")
        self.assertEqual(code_stats.subsystem_of("services/relay/src/main.rs"), "services/relay")
        self.assertEqual(code_stats.subsystem_of("src/map_in_core/load.rs"), "map")
        self.assertEqual(code_stats.subsystem_of("src/values/target_kind.rs"), "values")
        self.assertIn("values", code_stats.SUBSYSTEM_CATALOG)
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
        outside_rs = """
        const PANIC_PINS: &[(&str, &str, usize, &str)] = &[
            // ("commented.rs", "unwrap", 99, "ignored"),
            ("rules/a.rs", "unwrap", 12, "types 1, 2, 3 are admitted before match"),
            ("map/b.rs", "index", 30, "reason"),
        ];
        """
        r = code_stats.parse_arch_ratchets(mod_rs, owners_rs, outside_rs)
        self.assertEqual(r["layer_exceptions"], 0)
        self.assertEqual(r["hot_knots"], 459)
        self.assertEqual(r["cold_knots"], 130)
        self.assertEqual(r["legacy_ini_reads"], 15)
        self.assertEqual(r["cells_to_remove"], 8)
        self.assertEqual(r["statics_to_remove"], 4)
        self.assertEqual(r["outside_panic_pins"], 42)

    def test_repo_stats_svg_clamps_150_days_and_scales_by_calendar_date(self) -> None:
        import xml.etree.ElementTree as ET

        payload = {
            "summary": {
                "total_sloc": 1_000_000,
                "prod_sloc": 600_000,
                "test_sloc": 400_000,
                "test_share_pct": 40.0,
                "test_fns": 5000,
                "files": 1000,
                "subsystems_count": 10,
                "workspace_crates": 33,
                "retail_captures": 867,
                "unsafe_blocks": 50,
                "safe_files_pct": 98.0,
                "prod_unwraps": 100,
                "large_files_1500": 20,
                "large_files_3000": 5,
                "ratchets": {
                    "layer_exceptions": 0,
                    "hot_knots": 100,
                    "cold_knots": 20,
                    "outside_panic_pins": 957,
                },
            },
            "daily_metrics": [
            # Make a side commit between the first commit and its merge.
                {"date": "2026-01-01", "prod_sloc": 10_000, "test_sloc": 5_000, "total_sloc": 15_000},
                {"date": "2026-08-01", "prod_sloc": 200_000, "test_sloc": 100_000, "total_sloc": 300_000},
                {"date": "2026-10-01", "prod_sloc": 400_000, "test_sloc": 200_000, "total_sloc": 600_000},
                {"date": "2026-12-11", "prod_sloc": 600_000, "test_sloc": 400_000, "total_sloc": 1_000_000},
            ],
        }
        svg = code_stats.render_repo_stats_svg(payload)
        ET.fromstring(svg)
        self.assertNotIn(">Feb<", svg)
        self.assertIn(">Sep<", svg)
        self.assertIn(">Oct<", svg)
        self.assertIn(">Nov<", svg)
        self.assertIn(">Dec<", svg)
        self.assertIn("33 crates", svg)
        self.assertIn("957", svg)

    def test_end_to_end_crlf_parity_first_parent_and_drifted_rollup(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.email", "test@example.com"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.name", "Test"], cwd=repo, check=True)

            (repo / "Cargo.toml").write_text(
                '[package]\nname = "root-pkg"\n[workspace]\nmembers = ["src/a", "src/b"]\n',
                encoding="utf-8",
                newline="\n",
            )
            (repo / "src" / "util").mkdir(parents=True)
            # Keep all three commits inside the rolling history window.
            today = datetime.now(timezone.utc).date()
            base_day, side_day, merge_day = [
                (today - timedelta(days=offset)).isoformat() for offset in (3, 2, 1)
            ]
            lib_rs = repo / "src" / "util" / "lib.rs"
            lib_rs.write_bytes(b"pub fn clamp_val(x: i32) -> i32 { x.max(0) }\n")
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(
                ["git", "commit", "-q", "-m", "main day 1"],
                cwd=repo,
                env={
                    **subprocess.os.environ,
                    "GIT_AUTHOR_DATE": f"{base_day}T10:00:00Z",
                    "GIT_COMMITTER_DATE": f"{base_day}T10:00:00Z",
                },
                check=True,
            )

            # Make a side commit between the first commit and its merge.
            subprocess.run(["git", "checkout", "-q", "-b", "side"], cwd=repo, check=True)
            (repo / "src" / "util" / "side.rs").write_bytes(b"pub fn side() {}\n")
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(
                ["git", "commit", "-q", "-m", "side branch commit"],
                cwd=repo,
                env={
                    **subprocess.os.environ,
                    "GIT_AUTHOR_DATE": f"{side_day}T15:00:00Z",
                    "GIT_COMMITTER_DATE": f"{side_day}T15:00:00Z",
                },
                check=True,
            )
            subprocess.run(["git", "checkout", "-q", "main"], cwd=repo, check=True)
            subprocess.run(
                ["git", "merge", "--no-ff", "-q", "side", "-m", "merge side"],
                cwd=repo,
                env={
                    **subprocess.os.environ,
                    "GIT_AUTHOR_DATE": f"{merge_day}T12:00:00Z",
                    "GIT_COMMITTER_DATE": f"{merge_day}T12:00:00Z",
                },
                check=True,
            )

            # The side commit must not appear in the first-parent history of main.
            days = [d for d, _ in code_stats.daily_commits(repo, 30, "HEAD")]
            self.assertIn(base_day, days)
            self.assertIn(merge_day, days)
            self.assertNotIn(side_day, days)

            # Simulate Windows CRLF working-tree checkout bytes while Git stores LF blobs.
            lib_rs.write_bytes(b"pub fn clamp_val(x: i32) -> i32 { x.max(0) }\r\n")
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
                                        "file": "./src/util/lib.rs:1-5",
                                        "issue": "Guard <!-- <script> and </script> tokens",
                                        "impact": "low",
                                    }
                                ],
                            }
                        }
                    }
                ),
                encoding="utf-8",
                newline="\n",
            )
            rc = code_stats.main(
                ["--repo", str(repo), "record", "--input", str(grade_input), "--ledger", str(ledger_path)]
            )
            self.assertEqual(rc, 0)

            payload = code_stats.build_stats_site(repo)
            self.assertEqual(payload["summary"]["workspace_crates"], 3)
            self.assertEqual(payload["health"]["verified_sloc_pct"], 100.0)
            self.assertEqual(payload["health"]["grade"], "A-")
            self.assertEqual(
                payload["subsystems"][0]["ai"]["debt_items"][0]["file"],
                "src/util/lib.rs#L1-L5",
            )
            self.assertTrue(
                payload["history_checkpoints"][-1]["note"].startswith("Full 1-subsystem AI audit")
            )

            html_text = (repo / "docs" / "stats" / "index.html").read_text(encoding="utf-8")
            self.assertNotIn("</script> tokens", html_text)
            self.assertNotIn("<!-- <script>", html_text)
            self.assertTrue((repo / "docs" / "stats" / "repo-stats.svg").is_file())

            # Now mutate src/util/lib.rs so it drifts, and ensure HEAD checkpoint note does NOT claim full audit.
            lib_rs.write_bytes(b"pub fn clamp_val(x: i32) -> i32 { x.max(1) }\n")
            drifted_payload = code_stats.build_stats_site(repo)
            self.assertEqual(drifted_payload["health"]["subsystems_verified"], 0)
            self.assertTrue(
                drifted_payload["history_checkpoints"][-1]["note"].startswith("Live rollup at HEAD")
            )


if __name__ == "__main__":
    unittest.main()
