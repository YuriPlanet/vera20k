"""Unit and synthetic-run tests for the unified acceptance orchestrator.

All gate processes are injected fakes; no Cargo, GUI or performance command is
executed. Temporary Git repositories are used for preflight and patch replay.
"""
from contextlib import redirect_stderr, redirect_stdout
import copy
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from tools.spatial_federation import accept_all


def gate(gate_id="gate-a", **overrides):
    base = {
        "id": gate_id,
        "title": "fake gate " + gate_id,
        "phase": "baseline",
        "kind": "python",
        "full_test_name": ["fake.module.FakeTests.test_" + gate_id.replace("-", "_")],
        "crate": "tools.spatial_federation",
        "features": [],
        "fixture": "synthetic fixture",
        "expected": "exact expected tests pass",
        "negative": "missing or failing tests fail",
        "entry": "synthetic entry",
        "implemented": True,
        "run_status": "ready",
        "log_path": "logs/" + gate_id + ".log",
        "required": True,
        "depends_on": [],
        "command": ["{python}", "-m", "unittest", "-v", "fake." + gate_id.replace("-", "_")],
    }
    base.update(overrides)
    return base


def plan_document(gates):
    return {
        "schema": 1,
        "tool": "tools/spatial_federation/accept_all.py",
        "description": "synthetic acceptance plan for accept_all tests",
        "phases": list(accept_all.PHASES),
        "gates": gates,
    }


def unittest_pass(*names):
    lines = []
    for name in names:
        display = name.rsplit(".", 1)[-1]
        lines.append(display + " (" + name + ") ... ok")
    lines.append("----------------------------------------------------------------------")
    lines.append("Ran " + str(len(names)) + " test" + ("" if len(names) == 1 else "s") + " in 0.001s")
    lines.append("")
    lines.append("OK")
    return ("\n".join(lines) + "\n").encode("utf-8")


class FakeRunner:
    def __init__(self, outputs=None, default_rc=0):
        self.outputs = outputs or {}
        self.default_rc = default_rc
        self.calls = []
        self.envs = []
        self.kwargs = []

    def __call__(self, argv, **kwargs):
        argv = [str(x) for x in argv]
        self.calls.append(argv)
        self.envs.append(kwargs.get("env"))
        self.kwargs.append(kwargs)
        key = argv[-1] if len(argv) > 1 else argv[0]
        payload = b""
        rc = self.default_rc
        value = self.outputs.get(key, self.outputs.get("__default__"))
        if callable(value):
            value = value(argv)
        if isinstance(value, tuple):
            payload, rc = value
        elif value is not None:
            payload = value
        if isinstance(payload, str):
            payload = payload.encode("utf-8")
        stream = kwargs.get("stdout")
        if stream is not None:
            stream.write(payload)
        runner = self

        class Process:
            def wait(self_inner):
                return rc

        return Process()


class RepoFixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self.write("src/sim/movement/parallel_pass.rs", "// marker\n")
        self.write("spatial/Cargo.toml", "[workspace]\n")
        self.write("tools/__init__.py", "")
        self.write("tools/spatial_federation/__init__.py", "")
        self.write("tools/spatial_federation/verify.py", "# marker\n")
        self.write(".gitignore", "**/__pycache__/\n*.pyc\n")
        self.git("init", "-q")
        self.git("config", "user.name", "Accept Test")
        self.git("config", "user.email", "accept@example.invalid")
        self.git("config", "core.autocrlf", "false")
        self.git("add", ".")
        self.git("commit", "-qm", "upstream")
        self.write("src/spatial-change.txt", "candidate\n")
        self.git("add", "src/spatial-change.txt")
        self.upstream = self.git("rev-parse", "HEAD")
        self.tree = self.git("write-tree")

    def write(self, relative, text):
        path = self.repo / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def git(self, *args):
        return subprocess.check_output(["git", "-C", str(self.repo), *args]).decode().strip()

    def write_plan(self, gates):
        plan_path = self.repo / "tools/spatial_federation/acceptance_plan.json"
        plan_path.write_text(json.dumps(plan_document(gates), indent=2), encoding="utf-8", newline="\n")
        self.git("add", "tools/spatial_federation/acceptance_plan.json")
        self.tree = self.git("write-tree")
        return plan_path

    def run_accept(self, gates=None, out=None, phase="all", extra=(), plan_path=None):
        if plan_path is None:
            plan_path = self.write_plan(gates)
        if out is None:
            out = self.root / "out"
        argv = ["--repo", str(self.repo), "--expected-tree", self.tree,
                "--upstream-sha", self.upstream, "--out", str(out), "--phase", phase]
        argv += list(extra)
        if plan_path is not None:
            argv += ["--plan", str(plan_path)]
        stdout, stderr = io.StringIO(), io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            rc = accept_all.main(argv)
        report_path = Path(out) / "report.json"
        report = json.loads(report_path.read_text(encoding="utf-8")) if report_path.is_file() else None
        return rc, stdout.getvalue(), stderr.getvalue(), report


class PlanValidationTests(unittest.TestCase):
    def test_minimal_valid_plan_and_full_names_list_normalization(self):
        gates, order = accept_all.validate_plan(plan_document([gate()]))
        self.assertEqual(len(gates), 1)
        self.assertEqual(order[0]["id"], "gate-a")
        self.assertEqual(gates[0]["full_test_name"], ["fake.module.FakeTests.test_gate_a"])

    def test_every_required_gate_field_is_validated(self):
        for key in accept_all.REQUIRED_GATE_KEYS:
            bad = gate()
            del bad[key]
            with self.assertRaises(accept_all.PlanError, msg=key):
                accept_all.validate_plan(plan_document([bad]))

    def test_rejects_bad_phase_kind_status_and_duplicate_keys(self):
        for field, value in (("phase", "unknown"), ("kind", "shell"),
                             ("run_status", "passed"), ("implemented", "yes"),
                             ("required", "yes"), ("features", "x"),
                             ("crate", ""), ("fixture", ""), ("expected", ""),
                             ("negative", ""), ("entry", "")):
            bad = gate()
            bad[field] = value
            with self.assertRaises(accept_all.PlanError, msg=field):
                accept_all.validate_plan(plan_document([bad]))
        with self.assertRaises(accept_all.PlanError):
            accept_all.load_plan(self._write_json('{"schema":1,"schema":1}'))

    def _write_json(self, text):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        path = Path(temp.name) / "plan.json"
        path.write_text(text, encoding="utf-8")
        return path

    def test_ready_gate_must_be_implemented(self):
        bad = gate("ready-unimplemented", implemented=False)
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([bad]))

    def test_not_run_requires_reason_and_ready_forbids_it(self):
        bad = gate("unrun", run_status="not_run")
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([bad]))
        bad["not_run_reason"] = "not implemented"
        gates, _ = accept_all.validate_plan(plan_document([bad]))
        self.assertEqual(gates[0]["not_run_reason"], "not implemented")
        bad_ready = gate("ready-with-reason", not_run_reason="stale reason")
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([bad_ready]))

    def test_log_path_and_identity_uniqueness(self):
        for path in ("logs/../escape.log", "/logs/a.log", "logs\\a.log",
                     "other/a.log", "logs/a.txt", "logs/sub/../a.log", "../a.log"):
            bad = gate()
            bad["log_path"] = path
            with self.assertRaises(accept_all.PlanError, msg=path):
                accept_all.validate_plan(plan_document([bad]))
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([gate(), gate()]))
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([
                gate("a", full_test_name=["same::name"]),
                gate("b", full_test_name=["same::name"], log_path="logs/b.log"),
            ]))
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([
                gate("a"), gate("b", log_path="logs/a.log"),
            ]))

    def test_command_and_kind_specific_validation(self):
        bad = gate()
        del bad["command"]
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([bad]))
        for command in (["python", "-m", "unittest"], ["{python}", "/abs/path.py"],
                        ["{python}", "{bad}"], [], ["{python}", ""]):
            bad = gate(command=command)
            with self.assertRaises(accept_all.PlanError, msg=repr(command)):
                accept_all.validate_plan(plan_document([bad]))
        static = gate(kind="static", check="unknown")
        del static["command"]
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([static]))
        patch = gate(kind="patch-rebuild", check="unknown")
        del patch["command"]
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([patch]))
        cargo = gate(kind="cargo", command=["{cargo}", "test"], requires=[])
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([cargo]))

    def test_dependencies_are_checked_and_ordered(self):
        g1 = gate("dep", phase="baseline")
        g2 = gate("child", phase="runtime", depends_on=["dep"])
        gates, order = accept_all.validate_plan(plan_document([g2, g1]))
        self.assertEqual([g["id"] for g in order], ["dep", "child"])
        self.assertEqual(accept_all.selected_gate_ids(gates, "runtime"), {"dep", "child"})
        self.assertEqual(accept_all.selected_gate_ids(gates, "baseline"), {"dep"})
        bad = gate("bad", depends_on=["missing"])
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([bad]))
        self_cycle = gate("self", depends_on=["self"])
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([self_cycle]))
        cycle_a = gate("cycle-a", depends_on=["cycle-b"])
        cycle_b = gate("cycle-b", depends_on=["cycle-a"], log_path="logs/cycle-b.log")
        with self.assertRaises(accept_all.PlanError):
            accept_all.validate_plan(plan_document([cycle_a, cycle_b]))

    def test_real_repository_plan_is_valid_and_source_only_ready(self):
        path = Path(__file__).with_name("acceptance_plan.json")
        gates, order = accept_all.load_plan(path)
        self.assertGreater(len(gates), 20)
        self.assertEqual({g["phase"] for g in gates}, set(accept_all.PHASES))
        for item in gates:
            if item["run_status"] == "ready":
                # NEXT-02 grants Cargo execution; GUI/perf remain explicit
                # opt-in capabilities that no default-ready gate may demand.
                for capability in ("gui", "perf"):
                    self.assertNotIn(capability, item["requires"], item["id"])
            else:
                self.assertTrue(item["not_run_reason"].strip(), item["id"])
        self.assertTrue(any(g["kind"] == "static" for g in gates))
        self.assertTrue(any(g["kind"] == "patch-rebuild" for g in gates))
        self.assertTrue(any(g["kind"] == "python" for g in gates))
        self.assertTrue(any(g["kind"] == "node" for g in gates))
        self.assertTrue(any(g["kind"] == "cargo" and g["run_status"] == "not_run" for g in gates))
        self.assertTrue(any(g["kind"] == "gui" and g["run_status"] == "not_run" for g in gates))
        self.assertTrue(any(g["kind"] == "perf" and g["run_status"] == "not_run" for g in gates))
        by_id = {g["id"]: g for g in gates}
        self.assertEqual(len(by_id["core-rust-spatial-core"]["full_test_name"]), 45)
        self.assertIn("45 named spatial_ core gates", by_id["core-rust-spatial-core"]["expected"])
        for gate_id, name in (
            ("runtime-retail-air-flight-history",
             "sim::world::jumpjet_cruise::native_tests::spatial_air_slot_receiver_native_flight_history"),
            ("runtime-retail-world-three-way",
             "play_cli::tests::spatial_world_retail_three_way_gameplay_chain"),
        ):
            retail_gate = by_id[gate_id]
            self.assertEqual(retail_gate["kind"], "cargo")
            self.assertEqual(retail_gate["run_status"], "ready")
            self.assertEqual(retail_gate["full_test_name"], [name])
            self.assertIn("--ignored", retail_gate["command"])
            self.assertIn("--format=pretty", retail_gate["command"])
            self.assertIn("retail", retail_gate["requires"])
        for item in gates:
            if item["kind"] == "python" and item["run_status"] == "ready":
                command = item["command"]
                if command[:3] == ["{python}", "-m", "unittest"]:
                    suite = unittest.defaultTestLoader.loadTestsFromName(command[-1])
                    actual = set()
                    pending = [suite]
                    while pending:
                        entry = pending.pop()
                        if isinstance(entry, unittest.TestSuite):
                            pending.extend(entry)
                        else:
                            actual.add(entry.id())
                    self.assertEqual(actual, set(item["full_test_name"]), item["id"])
        self.assertEqual([g["id"] for g in order], [g["id"] for g in gates])


class ParserTests(unittest.TestCase):
    def test_python_unittest_exact_pass_and_failures(self):
        ok = accept_all.parse_python_unittest(
            unittest_pass("pkg.T.test_a", "pkg.T.test_b").decode(), ["pkg.T.test_b", "pkg.T.test_a"])
        self.assertTrue(ok["ok"])
        self.assertEqual(ok["passed"], 2)
        cases = {
            "zero": ("--------------------------------------------------------------\nRan 0 tests in 0.000s\n\nOK\n", ["pkg.T.test_a"]),
            "missing": (unittest_pass("pkg.T.test_other").decode(), ["pkg.T.test_a"]),
            "extra": (unittest_pass("pkg.T.test_a", "pkg.T.test_extra").decode(), ["pkg.T.test_a"]),
            "skipped": ("test_a (pkg.T.test_a) ... skipped 'retail'\nRan 1 test in 0.001s\n\nOK (skipped=1)\n", ["pkg.T.test_a"]),
            "failed": ("test_a (pkg.T.test_a) ... FAIL\nRan 1 test in 0.001s\n\nFAILED (failures=1)\n", ["pkg.T.test_a"]),
            "error": ("test_a (pkg.T.test_a) ... ERROR\nRan 1 test in 0.001s\n\nFAILED (errors=1)\n", ["pkg.T.test_a"]),
            "duplicate": ("test_a (pkg.T.test_a) ... ok\ntest_a (pkg.T.test_a) ... ok\nRan 2 tests in 0.001s\n\nOK\n", ["pkg.T.test_a"]),
            "summary_mismatch": ("test_a (pkg.T.test_a) ... ok\nRan 2 tests in 0.001s\n\nOK\n", ["pkg.T.test_a"]),
        }
        for label, (text, expected) in cases.items():
            with self.subTest(label):
                parsed = accept_all.parse_python_unittest(text, expected)
                self.assertFalse(parsed["ok"], label)
                self.assertTrue(parsed["error"])

    def test_node_tap_exact_pass_and_failures(self):
        def tap(lines, tests, passed, fail=0, skipped=0, todo=0, cancelled=0):
            body = ["TAP version 13"] + lines + ["1.." + str(tests), "# tests " + str(tests),
                    "# suites 0", "# pass " + str(passed), "# fail " + str(fail),
                    "# cancelled " + str(cancelled), "# skipped " + str(skipped), "# todo " + str(todo)]
            return "\n".join(body) + "\n"

        ok = accept_all.parse_node_tap(tap(["ok 1 - alpha", "ok 2 - beta"], 2, 2), ["beta", "alpha"])
        self.assertTrue(ok["ok"])
        cases = {
            "zero": (tap([], 0, 0), ["alpha"]),
            "missing": (tap(["ok 1 - beta"], 1, 1), ["alpha"]),
            "extra": (tap(["ok 1 - alpha", "ok 2 - beta"], 2, 2), ["alpha"]),
            "failed": (tap(["ok 1 - alpha", "not ok 2 - beta"], 2, 1, fail=1), ["alpha", "beta"]),
            "skipped": (tap(["ok 1 - alpha # SKIP"], 1, 1, skipped=1), ["alpha"]),
            "duplicate": (tap(["ok 1 - alpha", "ok 2 - alpha"], 2, 2), ["alpha"]),
            "count": (tap(["ok 1 - alpha"], 2, 2), ["alpha"]),
        }
        for label, (text, expected) in cases.items():
            with self.subTest(label):
                parsed = accept_all.parse_node_tap(text, expected)
                self.assertFalse(parsed["ok"], label)
                self.assertTrue(parsed["error"])

    def test_cargo_ignored_selection_still_requires_tests_to_run_ok(self):
        name = "sim::world::jumpjet_cruise::native_tests::spatial_air_slot_receiver_native_flight_history"
        run_gate = gate(
            "retail-cargo", kind="cargo", crate="vera20k-sim-runtime",
            command=["{cargo}", "test", "-p", "vera20k-sim-runtime", name,
                     "--", "--ignored", "--format=pretty"],
            full_test_name=[name], requires=["cargo"],
        )
        ordinary = gate(
            "ordinary-cargo", kind="cargo", crate="vera20k-sim-runtime",
            command=["{cargo}", "test", "-p", "vera20k-sim-runtime", name,
                     "--", "--format=pretty"],
            full_test_name=[name], requires=["cargo"],
        )
        passed = ("running 1 test\ntest " + name + " ... ok\n"
                  "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 0.00s\n")
        remaining_ignored = ("running 1 test\ntest " + name + " ... ignored\n"
                             "test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 3 filtered out; finished in 0.00s\n")
        parsed = accept_all.parse_gate_output(run_gate, passed)
        self.assertTrue(parsed["ok"], parsed.get("error"))
        parsed = accept_all.parse_gate_output(run_gate, remaining_ignored)
        self.assertFalse(parsed["ok"])
        self.assertIn("--ignored", parsed["error"])
        parsed = accept_all.parse_gate_output(ordinary, remaining_ignored)
        self.assertFalse(parsed["ok"])
        self.assertIn("ignored cargo tests are not allowed", parsed["error"])

    def test_cargo_libtest_exact_pass_and_failures(self):
        def output(names, passed=None, failed=0, ignored=0, status="ok"):
            lines = ["running " + str(len(names)) + " tests"]
            for name in names:
                state = "ignored" if name.startswith("ignored::") else ("FAILED" if name.startswith("fail::") else "ok")
                lines.append("test " + name + " ... " + state)
            total = len(names)
            passed = total - ignored - failed if passed is None else passed
            lines.append("test result: " + status + ". " + str(passed) + " passed; " + str(failed) +
                         " failed; " + str(ignored) + " ignored; 0 measured; 0 filtered out; finished in 0.00s")
            return "\n".join(lines) + "\n"

        ok = accept_all.parse_cargo_libtest(output(["mod::test_a", "mod::test_b"]), ["mod::test_a", "mod::test_b"])
        self.assertTrue(ok["ok"])
        cases = {
            "zero": ("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n", ["mod::test_a"]),
            "missing": (output(["mod::test_other"]), ["mod::test_a"]),
            "extra": (output(["mod::test_a", "mod::test_extra"]), ["mod::test_a"]),
            "ignored": (output(["mod::test_a", "ignored::test_b"], ignored=1), ["mod::test_a"]),
            "failed": (output(["fail::test_a"], failed=1, status="FAILED"), ["fail::test_a"]),
            "duplicate": ("running 2 tests\ntest a ... ok\ntest a ... ok\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n", ["a"]),
            "count": (output(["a"], passed=2), ["a"]),
        }
        for label, (text, expected) in cases.items():
            with self.subTest(label):
                parsed = accept_all.parse_cargo_libtest(text, expected)
                self.assertFalse(parsed["ok"], label)
                self.assertTrue(parsed["error"])


class IntegrityTests(unittest.TestCase):
    def test_r1e_baseline_check_accepts_real_manifest_and_rejects_truncation(self):
        repo = Path(__file__).resolve().parents[2]
        text = accept_all._check_r1e_baseline(repo)
        self.assertIn("100 passed, 1 ignored", text)
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            target = root / "tools/spatial_federation/r1e_rust_baseline.json"
            target.parent.mkdir(parents=True)
            data = json.loads((repo / "tools/spatial_federation/r1e_rust_baseline.json").read_text(encoding="utf-8"))
            data["passed"] = data["passed"][:-1]
            target.write_text(json.dumps(data), encoding="utf-8")
            with self.assertRaises(ValueError):
                accept_all._check_r1e_baseline(root)

    def test_summarize_excludes_unimplemented_passed_gate(self):
        results = [{"id": "not-real", "required": True, "outcome": "passed",
                    "implemented": False}]
        status, code, counts = accept_all.summarize(results)
        self.assertNotEqual(status, "PASS")
        self.assertEqual(code, accept_all.EXIT_BLOCKED)
        self.assertEqual(counts["passed"], 0)
        self.assertEqual(counts["blocked"], 1)

    def test_retained_log_tamper_flips_gate_to_failed(self):
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp)
            (out / "logs").mkdir()
            log = out / "logs/a.log"
            log.write_bytes(b"original\n")
            results = [{"id": "a", "log_path": "logs/a.log", "outcome": "passed",
                        "log_sha256": accept_all.file_digest(log), "log_bytes": len(b"original\n")}]
            self.assertEqual(accept_all.verify_retained_logs(out, results), [])
            self.assertEqual(results[0]["outcome"], "passed")
            log.write_bytes(b"tampered\n")
            errors = accept_all.verify_retained_logs(out, results)
            self.assertTrue(errors)
            self.assertIn("tamper", results[0]["error"])
            self.assertEqual(results[0]["outcome"], "failed")


class SyntheticRunTests(RepoFixture):
    def test_pass_retains_command_cwd_versions_timings_logs_and_meta(self):
        names = ["pkg.FakeTests.test_gate_a"]
        runner = FakeRunner({"fake.gate_a": unittest_pass(*names)})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept([gate("gate-a", full_test_name=names)])
        self.assertEqual(rc, accept_all.EXIT_PASS, stderr)
        self.assertIn("PASS", stdout)
        self.assertEqual(report["status"], "PASS")
        self.assertEqual(report["exit_code"], 0)
        gate_report = report["gates"][0]
        self.assertEqual(gate_report["outcome"], "passed")
        self.assertEqual(gate_report["command"], [sys.executable, "-m", "unittest", "-v", "fake.gate_a"])
        self.assertEqual(gate_report["cwd"], str(self.repo.resolve()))
        self.assertEqual(gate_report["exit_code"], 0)
        self.assertTrue(gate_report["started_at"].endswith("Z"))
        self.assertTrue(gate_report["finished_at"].endswith("Z"))
        self.assertIsInstance(gate_report["duration_ms"], int)
        self.assertIn("python", report["tool_versions"])
        self.assertIn("git", report["tool_versions"])
        log = self.root / "out" / gate_report["log_path"]
        data = log.read_bytes()
        self.assertEqual(accept_all.sha256_bytes(data), gate_report["log_sha256"])
        self.assertEqual(len(data), gate_report["log_bytes"])
        self.assertIn(b"test_gate_a", data)
        self.assertTrue((self.root / "out" / "logs" / "gate-a.meta.json").is_file())
        self.assertTrue((self.root / "out" / "preflight.json").is_file())
        self.assertTrue((self.root / "out" / "preflight.log").is_file())
        self.assertEqual(len(runner.calls), 1)
        self.assertEqual(runner.calls[0][-1], "fake.gate_a")
        self.assertTrue(runner.envs[0]["PYTHONUTF8"] == "1")

    def test_failed_exit_and_parse_failures(self):
        full = "fake.module.FakeTests.test_gate_a"
        scenarios = [
            ("exit", {"fake.gate_a": (unittest_pass(full), 7)}, "exit"),
            ("missing", {"fake.gate_a": unittest_pass("pkg.T.other")}, "missing"),
            ("zero", {"fake.gate_a": b"Ran 0 tests in 0.000s\n\nOK\n"}, "0 tests"),
            ("ignored", {"fake.gate_a": ("test_test_gate_a (" + full + ") ... skipped 'x'\nRan 1 test in 0.001s\n\nOK (skipped=1)\n").encode()}, "ignored"),
            ("error", {"fake.gate_a": ("test_test_gate_a (" + full + ") ... ERROR\nRan 1 test in 0.001s\n\nFAILED (errors=1)\n").encode()}, "clean ok summary"),
            ("extra", {"fake.gate_a": unittest_pass(full, "pkg.T.extra")}, "unexpected"),
        ]
        for label, outputs, expected_error in scenarios:
            with self.subTest(label):
                runner = FakeRunner(outputs)
                out = self.root / ("out-" + label)
                with mock.patch.object(accept_all, "POPEN", runner):
                    rc, stdout, stderr, report = self.run_accept([gate("gate-a")], out=out)
                self.assertEqual(rc, accept_all.EXIT_FAILED, label)
                self.assertEqual(report["status"], "FAILED")
                self.assertEqual(report["gates"][0]["outcome"], "failed")
                self.assertIn(expected_error, report["gates"][0]["error"].lower())

    def test_not_run_reason_and_partial_status(self):
        passing = gate("ok-gate", full_test_name=["pkg.T.test_ok"])
        unrun = gate("future-gate", run_status="not_run", not_run_reason="unimplemented future gate",
                     full_test_name=["future::test"], log_path="logs/future-gate.log")
        runner = FakeRunner({"fake.ok_gate": unittest_pass("pkg.T.test_ok")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept([passing, unrun])
        self.assertEqual(rc, accept_all.EXIT_PARTIAL, stderr)
        self.assertEqual(report["status"], "PARTIAL")
        outcomes = {g["id"]: g for g in report["gates"]}
        self.assertEqual(outcomes["ok-gate"]["outcome"], "passed")
        self.assertEqual(outcomes["future-gate"]["outcome"], "not_run")
        self.assertIn("unimplemented future gate", outcomes["future-gate"]["reason"])
        self.assertEqual(len(runner.calls), 1)
        log = (self.root / "out" / "logs/future-gate.log").read_text(encoding="utf-8")
        self.assertTrue(log.startswith("NOT_RUN: unimplemented future gate"))
        self.assertTrue(outcomes["future-gate"]["log_sha256"])

    def test_default_never_launches_cargo_gui_or_perf(self):
        ok = gate("ok-gate", full_test_name=["pkg.T.test_ok"])
        cargo = gate("cargo-gate", kind="cargo", command=["{cargo}", "test", "--lib"],
                     requires=["cargo"], crate="vera20k-spatial-core",
                     full_test_name=["tests::cargo_gate"], log_path="logs/cargo-gate.log",
                     entry="cargo test")
        gui = gate("gui-gate", kind="gui", command=["{python}", "-m", "unittest", "-v", "fake.gui_gate"],
                   requires=["gui", "retail"], full_test_name=["gui::workflow"],
                   log_path="logs/gui-gate.log", entry="gui workflow")
        perf = gate("perf-gate", kind="perf", command=["{python}", "-m", "unittest", "-v", "fake.perf_gate"],
                    requires=["perf", "retail"], full_test_name=["perf::20k"],
                    log_path="logs/perf-gate.log", entry="perf run")
        runner = FakeRunner({"fake.ok_gate": unittest_pass("pkg.T.test_ok")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept([ok, cargo, gui, perf])
        self.assertEqual(rc, accept_all.EXIT_PARTIAL, stderr)
        outcomes = {g["id"]: g for g in report["gates"]}
        for gate_id in ("cargo-gate", "gui-gate", "perf-gate"):
            self.assertEqual(outcomes[gate_id]["outcome"], "not_run", gate_id)
            self.assertIn("not authorized", outcomes[gate_id]["reason"])
            self.assertIsNone(outcomes[gate_id]["command"])
        self.assertEqual(len(runner.calls), 1)
        self.assertFalse(any("cargo" in " ".join(call) for call in runner.calls))
        self.assertEqual(report["permissions"], {"gui": False, "perf": False, "cargo": False})
        self.assertIsNone(report["tool_versions"]["cargo"])

    def test_retail_requirement_without_retail_dir_is_not_run(self):
        g = gate("retail-gate", requires=["retail"], full_test_name=["pkg.T.test_ok"])
        runner = FakeRunner({"fake.retail_gate": unittest_pass("pkg.T.test_ok")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept([g])
        self.assertEqual(rc, accept_all.EXIT_BLOCKED, stderr)
        self.assertEqual(report["gates"][0]["outcome"], "not_run")
        self.assertIn("retail assets not provided", report["gates"][0]["reason"])
        self.assertEqual(runner.calls, [])
        retail = self.root / "retail"
        retail.mkdir()
        runner2 = FakeRunner({"fake.retail_gate": unittest_pass("pkg.T.test_ok")})
        out2 = self.root / "out2"
        with mock.patch.object(accept_all, "POPEN", runner2):
            rc2, stdout2, stderr2, report2 = self.run_accept([g], out=out2, extra=["--retail-dir", str(retail)])
        self.assertEqual(rc2, accept_all.EXIT_PASS, stderr2)
        self.assertEqual(runner2.calls[0][-1], "fake.retail_gate")
        self.assertEqual(runner2.envs[0]["RA2_DIR"], str(retail.resolve()))
        self.assertEqual(runner2.envs[0]["VERA20K_REQUIRE_RETAIL_ASSETS"], "1")

    def test_dag_failure_skips_dependents_but_independent_gates_continue(self):
        gates = [
            gate("a", full_test_name=["pkg.T.test_a"]),
            gate("b", full_test_name=["pkg.T.test_b"], depends_on=["a"]),
            gate("c", full_test_name=["pkg.T.test_c"], depends_on=["a"]),
            gate("d", full_test_name=["pkg.T.test_d"], depends_on=["b"]),
            gate("e", full_test_name=["pkg.T.test_e"]),
            gate("n", run_status="not_run", not_run_reason="not implemented",
                 full_test_name=["pkg.T.test_n"], depends_on=["a"]),
            gate("f", full_test_name=["pkg.T.test_f"], depends_on=["n"]),
        ]
        runner = FakeRunner({
            "fake.a": unittest_pass("pkg.T.test_a"),
            "fake.b": (unittest_pass("pkg.T.test_b"), 1),
            "fake.c": unittest_pass("pkg.T.test_c"),
            "fake.e": unittest_pass("pkg.T.test_e"),
        })
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(gates)
        self.assertEqual(rc, accept_all.EXIT_FAILED, stderr)
        outcomes = {g["id"]: g for g in report["gates"]}
        self.assertEqual(outcomes["a"]["outcome"], "passed")
        self.assertEqual(outcomes["b"]["outcome"], "failed")
        self.assertEqual(outcomes["c"]["outcome"], "passed")
        self.assertEqual(outcomes["d"]["outcome"], "skipped")
        self.assertIn("b", outcomes["d"]["reason"])
        self.assertEqual(outcomes["e"]["outcome"], "passed")
        self.assertEqual(outcomes["n"]["outcome"], "not_run")
        self.assertEqual(outcomes["f"]["outcome"], "skipped")
        self.assertIn("n", outcomes["f"]["reason"])
        called_tokens = [call[-1] for call in runner.calls]
        self.assertEqual(called_tokens, ["fake.a", "fake.b", "fake.c", "fake.e"])
        self.assertTrue((self.root / "out/logs/d.log").read_text(encoding="utf-8").startswith("SKIPPED:"))

    def test_dependency_listed_later_runs_first_and_phase_pulls_dependencies(self):
        dep = gate("dep", phase="baseline", full_test_name=["pkg.T.test_dep"])
        child = gate("child", phase="runtime", depends_on=["dep"],
                     full_test_name=["pkg.T.test_child"])
        runner = FakeRunner({
            "fake.dep": unittest_pass("pkg.T.test_dep"),
            "fake.child": unittest_pass("pkg.T.test_child"),
        })
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept([child, dep], phase="runtime")
        self.assertEqual(rc, accept_all.EXIT_PASS, stderr)
        self.assertEqual([g["id"] for g in report["gates"]], ["dep", "child"])
        self.assertEqual([call[-1] for call in runner.calls], ["fake.dep", "fake.child"])
        self.assertEqual(report["phase"], "runtime")

    def test_tampered_log_fails_even_when_output_looks_passing(self):
        names = ["pkg.T.test_gate_a"]
        runner = FakeRunner({"fake.gate_a": unittest_pass(*names)})
        original = accept_all.parse_gate_output
        out = self.root / "out"

        def tampering_parser(gate_obj, text):
            parsed = original(gate_obj, text)
            log_path = out / "logs" / "gate-a.log"
            log_path.write_bytes(log_path.read_bytes() + b"tampered\n")
            return parsed

        with mock.patch.object(accept_all, "POPEN", runner), \
             mock.patch.object(accept_all, "parse_gate_output", side_effect=tampering_parser):
            rc, stdout, stderr, report = self.run_accept([gate("gate-a", full_test_name=names)])
        self.assertEqual(rc, accept_all.EXIT_FAILED, stderr)
        self.assertEqual(report["status"], "FAILED")
        self.assertEqual(report["gates"][0]["outcome"], "failed")
        self.assertIn("tamper", report["gates"][0]["error"])

    def test_preflight_fresh_out_external_and_no_overwrite(self):
        gates = [gate("gate-a", full_test_name=["pkg.T.test_a"])]
        existing = self.root / "existing"
        existing.mkdir()
        sentinel = existing / "keep.txt"
        sentinel.write_text("keep", encoding="utf-8")
        rc, stdout, stderr, report = self.run_accept(gates, out=existing)
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("fresh directory", stderr)
        self.assertEqual(sentinel.read_text(encoding="utf-8"), "keep")
        self.assertFalse((existing / "logs").exists())
        inside = self.repo / "inside-out"
        rc2, _, stderr2, report2 = self.run_accept(gates, out=inside)
        self.assertEqual(rc2, accept_all.EXIT_BLOCKED)
        self.assertIn("outside the source checkout", stderr2)
        self.assertFalse(inside.exists())
        ok_out = self.root / "fresh-out"
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc3, _, stderr3, report3 = self.run_accept(gates, out=ok_out)
        self.assertEqual(rc3, accept_all.EXIT_PASS, stderr3)
        self.assertTrue((ok_out / "report.json").is_file())
        rc4, _, stderr4, report4 = self.run_accept(gates, out=ok_out)
        self.assertEqual(rc4, accept_all.EXIT_BLOCKED)
        self.assertIn("fresh directory", stderr4)
        self.assertEqual(json.loads((ok_out / "report.json").read_text(encoding="utf-8"))["status"], "PASS")

    def test_preflight_tree_upstream_dirty_marker_and_disk(self):
        gates = [gate("gate-a", full_test_name=["pkg.T.test_a"])]
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        with mock.patch.object(accept_all, "POPEN", runner):
            # wrong tree
            out1 = self.root / "o-tree"
            plan_path = self.write_plan(gates)
            argv = ["--repo", str(self.repo), "--expected-tree", "0" * 40,
                    "--upstream-sha", self.upstream, "--out", str(out1), "--phase", "all",
                    "--plan", str(plan_path)]
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()) as err:
                rc_tree = accept_all.main(argv)
            self.assertEqual(rc_tree, accept_all.EXIT_BLOCKED)
            self.assertIn("does not match --expected-tree", err.getvalue())
            self.assertFalse(out1.exists())
            # wrong upstream
            out2 = self.root / "o-upstream"
            argv = ["--repo", str(self.repo), "--expected-tree", self.tree,
                    "--upstream-sha", "1" * 40, "--out", str(out2), "--phase", "all",
                    "--plan", str(plan_path)]
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()) as err:
                rc_up = accept_all.main(argv)
            self.assertEqual(rc_up, accept_all.EXIT_BLOCKED)
            self.assertIn("does not match --upstream-sha", err.getvalue())
            self.assertFalse(out2.exists())
        # dirty tracked edit
        (self.repo / "src/sim/movement/parallel_pass.rs").write_text("// dirty\n", encoding="utf-8")
        with mock.patch.object(accept_all, "POPEN", runner):
            rc_dirty, _, stderr_dirty, _ = self.run_accept(gates, out=self.root / "o-dirty")
        self.assertEqual(rc_dirty, accept_all.EXIT_BLOCKED)
        self.assertIn("unstaged tracked changes", stderr_dirty)
        self.assertFalse((self.root / "o-dirty").exists())
        # restore then missing marker
        self.git("checkout", "--", "src/sim/movement/parallel_pass.rs")
        (self.repo / "spatial/Cargo.toml").unlink()
        with mock.patch.object(accept_all, "POPEN", runner):
            rc_mark, _, stderr_mark, _ = self.run_accept(gates, out=self.root / "o-marker")
        self.assertEqual(rc_mark, accept_all.EXIT_BLOCKED)
        self.assertIn("missing repository marker", stderr_mark)
        self.write("spatial/Cargo.toml", "[workspace]\n")
        # low disk space
        with mock.patch.object(accept_all.shutil, "disk_usage",
                               return_value=type("U", (), {"free": 1})()):
            with mock.patch.object(accept_all, "POPEN", runner):
                rc_disk, _, stderr_disk, _ = self.run_accept(gates, out=self.root / "o-disk")
        self.assertEqual(rc_disk, accept_all.EXIT_BLOCKED)
        self.assertIn("insufficient free disk space", stderr_disk)
        self.assertFalse((self.root / "o-disk").exists())

    def test_preflight_rejects_invalid_retail_dir_and_plan_error(self):
        gates = [gate("gate-a", full_test_name=["pkg.T.test_a"])]
        with mock.patch.object(accept_all, "POPEN", FakeRunner()):
            rc, _, stderr, _ = self.run_accept(gates, out=self.root / "o-retail",
                                               extra=["--retail-dir", str(self.root / "missing")])
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("--retail-dir must be an existing directory", stderr)
        bad_plan = self.repo / "tools/spatial_federation/acceptance_plan.json"
        bad_plan.write_text('{"schema": 1}', encoding="utf-8", newline="\n")
        self.git("add", "tools/spatial_federation/acceptance_plan.json")
        self.tree = self.git("write-tree")
        rc2, _, stderr2, _ = self.run_accept(gates, out=self.root / "o-plan", plan_path=bad_plan)
        self.assertEqual(rc2, accept_all.EXIT_BLOCKED)
        self.assertIn("BLOCKED:", stderr2)
        self.assertIn("missing top-level plan key", stderr2)

    def test_real_python_unittest_subprocess_is_executed(self):
        self.write("tools/accept_fixture_test.py",
                   "import unittest\n\nclass FixtureTests(unittest.TestCase):\n"
                   "    def test_ok(self):\n        self.assertEqual(1 + 1, 2)\n\n"
                   "if __name__ == '__main__':\n    unittest.main()\n")
        self.git("add", "tools/accept_fixture_test.py")
        self.tree = self.git("write-tree")
        full_name = "tools.accept_fixture_test.FixtureTests.test_ok"
        g = gate("real-py", command=["{python}", "-m", "unittest", "-v", "tools.accept_fixture_test"],
                 full_test_name=[full_name])
        rc, stdout, stderr, report = self.run_accept([g])
        self.assertEqual(rc, accept_all.EXIT_PASS, stderr)
        gate_report = report["gates"][0]
        self.assertEqual(gate_report["outcome"], "passed")
        self.assertEqual(gate_report["exit_code"], 0)
        self.assertTrue(Path(gate_report["command"][0]).is_file())
        self.assertIn("Ran 1 test", (self.root / "out" / gate_report["log_path"]).read_text(encoding="utf-8"))
        self.assertEqual(gate_report["parser"]["observed_test_names"], [full_name])


    def test_capability_permission_cannot_be_bypassed_by_python_kind(self):
        gates = [
            gate("py-cargo", requires=["cargo"], full_test_name=["pkg.T.test_py_cargo"]),
            gate("py-gui", requires=["gui"], full_test_name=["pkg.T.test_py_gui"]),
            gate("py-perf", requires=["perf"], full_test_name=["pkg.T.test_py_perf"]),
        ]
        runner = FakeRunner()
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(gates, out=self.root / "out-cap")
        self.assertEqual(rc, accept_all.EXIT_BLOCKED, stderr)
        self.assertEqual(runner.calls, [])
        self.assertEqual(report["status"], "BLOCKED")
        self.assertEqual(report["permissions"], {"gui": False, "perf": False, "cargo": False})
        for gate_report in report["gates"]:
            self.assertEqual(gate_report["outcome"], "not_run")
            self.assertIn("not authorized", gate_report["reason"])

    def test_preflight_rejects_untracked_files(self):
        untracked = self.repo / "src/untracked.txt"
        untracked.write_text("not staged\n", encoding="utf-8")
        runner = FakeRunner()
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(
                [gate("gate-a", full_test_name=["pkg.T.test_a"])], out=self.root / "out-untracked")
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("untracked files", stderr)
        self.assertFalse((self.root / "out-untracked").exists())
        self.assertEqual(runner.calls, [])

    def test_post_gate_untracked_file_fails_closed(self):
        names = ["pkg.T.test_gate_a"]

        def create_untracked(argv):
            (self.repo / "postflight-untracked.txt").write_text("created by gate\n", encoding="utf-8")
            return unittest_pass(*names), 0

        runner = FakeRunner({"fake.gate_a": create_untracked})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(
                [gate("gate-a", full_test_name=names)], out=self.root / "out")
        self.assertEqual(rc, accept_all.EXIT_FAILED, stderr)
        self.assertEqual(report["status"], "FAILED")
        self.assertFalse(report["postflight"]["passed"])
        self.assertTrue(any("untracked" in err for err in report["postflight"]["errors"]))
        self.assertEqual(report["gates"][0]["outcome"], "passed")
        self.assertTrue((self.root / "out" / "postflight.json").is_file())

    def test_post_gate_tracked_file_mutation_fails_closed(self):
        names = ["pkg.T.test_gate_a"]

        def dirty_tracked(argv):
            (self.repo / "src/spatial-change.txt").write_text("mutated by gate\n", encoding="utf-8")
            return unittest_pass(*names), 0

        runner = FakeRunner({"fake.gate_a": dirty_tracked})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(
                [gate("gate-a", full_test_name=names)], out=self.root / "out")
        self.assertEqual(rc, accept_all.EXIT_FAILED, stderr)
        self.assertEqual(report["status"], "FAILED")
        self.assertFalse(report["postflight"]["passed"])
        self.assertTrue(any("unstaged tracked changes" in err for err in report["postflight"]["errors"]))

    def test_log_tamper_by_later_gate_fails_final_reverification(self):
        def tamper_earlier(argv):
            path = self.root / "out" / "logs" / "gate-a.log"
            path.write_bytes(path.read_bytes() + b"tampered by later gate\n")
            return unittest_pass("pkg.T.test_b"), 0

        gates = [
            gate("gate-a", full_test_name=["pkg.T.test_a"]),
            gate("gate-b", full_test_name=["pkg.T.test_b"]),
        ]
        runner = FakeRunner({
            "fake.gate_a": unittest_pass("pkg.T.test_a"),
            "fake.gate_b": tamper_earlier,
        })
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(gates, out=self.root / "out")
        self.assertEqual(rc, accept_all.EXIT_FAILED, stderr)
        self.assertEqual(report["status"], "FAILED")
        outcomes = {g["id"]: g for g in report["gates"]}
        self.assertEqual(outcomes["gate-a"]["outcome"], "failed")
        self.assertIn("tamper", outcomes["gate-a"]["error"])
        self.assertEqual(outcomes["gate-b"]["outcome"], "passed")


    def test_external_plan_override_is_rejected_even_if_valid(self):
        gates = [gate("gate-a", full_test_name=["pkg.T.test_a"])]
        external = self.root / "external-plan.json"
        external.write_text(json.dumps(plan_document(gates)), encoding="utf-8")
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, stdout, stderr, report = self.run_accept(
                gates, out=self.root / "out-external", plan_path=external)
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("inside the repository checkout", stderr)
        self.assertFalse((self.root / "out-external").exists())
        self.assertEqual(runner.calls, [])
        escape = Path("../external-plan.json")
        with mock.patch.object(accept_all, "POPEN", runner):
            rc2, _, stderr2, _ = self.run_accept(
                gates, out=self.root / "out-escape", plan_path=escape)
        self.assertEqual(rc2, accept_all.EXIT_BLOCKED)
        self.assertIn("inside the repository checkout", stderr2)
        self.assertFalse((self.root / "out-escape").exists())

    def test_untracked_plan_inside_repo_is_rejected(self):
        plan_path = self.repo / "tools/spatial_federation/acceptance_plan.json"
        plan_path.write_text(json.dumps(plan_document(
            [gate("gate-a", full_test_name=["pkg.T.test_a"])]), indent=2), encoding="utf-8")
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, _, stderr, _ = self.run_accept(
                plan_path=plan_path, out=self.root / "out-untracked-plan")
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("must exist as a blob in --expected-tree", stderr)
        self.assertFalse((self.root / "out-untracked-plan").exists())
        self.assertEqual(runner.calls, [])

    def test_modified_plan_inside_repo_is_rejected(self):
        plan_path = self.write_plan([gate("gate-a", full_test_name=["pkg.T.test_a"])])
        plan_path.write_bytes(plan_path.read_bytes() + b"\n")
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, _, stderr, _ = self.run_accept(
                plan_path=plan_path, out=self.root / "out-modified-plan")
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("differs from the blob in --expected-tree", stderr)
        self.assertFalse((self.root / "out-modified-plan").exists())
        self.assertEqual(runner.calls, [])

    def test_internal_staged_plan_relative_override_passes_and_binds_blob(self):
        plan_path = self.write_plan([gate("gate-a", full_test_name=["pkg.T.test_a"])])
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        out = self.root / "out-relative-plan"
        argv = ["--repo", str(self.repo), "--expected-tree", self.tree,
                "--upstream-sha", self.upstream, "--phase", "all", "--out", str(out),
                "--plan", "tools/spatial_federation/acceptance_plan.json"]
        stdout, stderr = io.StringIO(), io.StringIO()
        with mock.patch.object(accept_all, "POPEN", runner), \
             redirect_stdout(stdout), redirect_stderr(stderr):
            rc = accept_all.main(argv)
        self.assertEqual(rc, accept_all.EXIT_PASS, stderr.getvalue())
        report = json.loads((out / "report.json").read_text(encoding="utf-8"))
        self.assertEqual(report["status"], "PASS")
        self.assertEqual(report["plan_rel"], "tools/spatial_federation/acceptance_plan.json")
        blob = subprocess.check_output([
            "git", "-C", str(self.repo), "cat-file", "blob",
            self.tree + ":tools/spatial_federation/acceptance_plan.json",
        ])
        self.assertEqual(report["plan_sha256"], accept_all.sha256_bytes(blob))
        self.assertEqual(report["plan_worktree_sha256"], accept_all.sha256_bytes(plan_path.read_bytes()))
        self.assertFalse(report["plan_eol_normalized"])
        self.assertEqual(len(runner.calls), 1)


    def test_noncanonical_tracked_plan_override_is_rejected(self):
        reduced = self.repo / "tools/spatial_federation/reduced_plan.json"
        reduced.write_text(json.dumps(plan_document(
            [gate("gate-a", full_test_name=["pkg.T.test_a"])]), indent=2),
            encoding="utf-8", newline="\n")
        self.git("add", "tools/spatial_federation/reduced_plan.json")
        self.tree = self.git("write-tree")
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, _, stderr, _ = self.run_accept(
                plan_path=reduced, out=self.root / "out-reduced")
        self.assertEqual(rc, accept_all.EXIT_BLOCKED)
        self.assertIn("canonical acceptance plan path", stderr)
        self.assertIn("reduced_plan.json", stderr)
        self.assertFalse((self.root / "out-reduced").exists())
        self.assertEqual(runner.calls, [])

    def test_crlf_worktree_plan_binds_blob_sha256(self):
        self.git("config", "core.autocrlf", "true")
        plan_path = self.repo / "tools/spatial_federation/acceptance_plan.json"
        text = json.dumps(plan_document(
            [gate("gate-a", full_test_name=["pkg.T.test_a"])]), indent=2) + "\n"
        crlf = text.replace("\n", "\r\n").encode("utf-8")
        plan_path.write_bytes(crlf)
        self.git("add", "tools/spatial_federation/acceptance_plan.json")
        self.tree = self.git("write-tree")
        blob = subprocess.check_output([
            "git", "-C", str(self.repo), "cat-file", "blob",
            self.tree + ":tools/spatial_federation/acceptance_plan.json",
        ])
        self.assertNotIn(b"\r\n", blob)
        blob_sha = accept_all.sha256_bytes(blob)
        worktree_sha = accept_all.sha256_bytes(crlf)
        self.assertNotEqual(blob_sha, worktree_sha)
        runner = FakeRunner({"fake.gate_a": unittest_pass("pkg.T.test_a")})
        out = self.root / "out-crlf"
        with mock.patch.object(accept_all, "POPEN", runner):
            rc, _, stderr, report = self.run_accept(plan_path=plan_path, out=out)
        self.assertEqual(rc, accept_all.EXIT_PASS, stderr)
        self.assertEqual(report["plan_sha256"], blob_sha)
        self.assertEqual(report["plan_worktree_sha256"], worktree_sha)
        self.assertTrue(report["plan_eol_normalized"])
        preflight = json.loads((out / "preflight.json").read_text(encoding="utf-8"))
        self.assertEqual(preflight["plan_sha256"], blob_sha)
        self.assertEqual(preflight["plan_worktree_sha256"], worktree_sha)
        self.assertTrue(preflight["plan_eol_normalized"])

if __name__ == "__main__":
    unittest.main()
