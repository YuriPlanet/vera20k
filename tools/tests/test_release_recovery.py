"""Simulate GitHub at the API boundary. No credentials, dispatches or checkouts."""
import base64
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools import release_recovery as recovery

OLD, FIX, HEAD, SHELL = (letter * 40 for letter in "abcd")
ARTIFACT = "Run actions/upload-artifact@" + HEAD


def job(number, *failures, name="build (macos-arm64)"):
    return {"id": number, "name": name, "conclusion": "failure" if failures else "cancelled",
            "steps": [{"name": step, "conclusion": "failure"} for step in failures]}


class ApiTests(unittest.TestCase):
    @patch.object(recovery.subprocess, "check_output", return_value=b"{}")
    def test_merge_identity_and_dispatch_use_their_own_response_versions(self, request):
        recovery.api("pulls/23")
        self.assertIn("X-GitHub-Api-Version: 2022-11-28", request.call_args.args[0])
        recovery.api("actions/workflows/release.yml/dispatches", data={"ref": "main"})
        self.assertIn("X-GitHub-Api-Version: 2026-03-10", request.call_args.args[0])


class RecoveryTests(unittest.TestCase):
    def setUp(self):
        self.common = self.enterContext(tempfile.TemporaryDirectory())
        self.run_info = dict(id=17, run_attempt=1, head_sha=OLD, display_title="Release draft",
                             status="completed", conclusion="failure", head_branch="main",
                             actor={"login": "owner"}, path=recovery.WORKFLOW, event="workflow_dispatch",
                             repository={"full_name": recovery.REPO}, head_repository={"full_name": recovery.REPO})
        self.pr = dict(merged=True, merge_commit_sha=FIX, base={"ref": "main"}, user={"login": "owner"},
                       head={"ref": "feature/release-fix-17", "repo": {"full_name": recovery.REPO}, "sha": HEAD})
        self.checks = {"Plan checks": "success", "Quick checks": "success", "Rust gate": "success"}
        self.jobs = [job(1, "Library tests")]
        self.errors = {1: ["test failed"]}
        self.main = FIX
        self.new_version = "1.2.3"
        self.writes = []
        self.enterContext(patch.object(recovery, "api", side_effect=self.api))
        self.enterContext(patch.object(recovery.subprocess, "check_output",
                                       side_effect=lambda cmd, **kw: self.common if cmd[0] == "git" else "owner"))

    def api(self, path, *, pages=False, data=None):
        if data is not None:
            self.writes.append((path, data))
            return {"workflow_run_id": 18}
        if path.startswith("actions/workflows/release.yml/runs?"):
            return {"workflow_runs": [dict(self.run_info)]}
        if path.startswith("actions/runs/17/attempts/"):
            self.assertTrue(pages)
            return [{"jobs": [j]} for j in self.jobs]
        if path.startswith("check-runs/"):
            self.assertTrue(pages)
            return [[{"annotation_level": "failure", "message": s}]
                    for s in self.errors[int(path.split("/")[1])]]
        if path == "pulls/23":
            return self.pr
        if path == f"compare/{OLD}...{FIX}":
            return {"status": "ahead"}
        if path.startswith("contents/Cargo.toml?ref="):
            version = self.new_version if path.endswith(FIX) else "1.2.3"
            return {"content": base64.b64encode(f'[package]\nversion="{version}"'.encode()).decode()}
        if path == f"commits/{HEAD}/check-runs?per_page=100":
            return [{"check_runs": [{"name": k, "conclusion": v, "app": {"slug": "github-actions"}}
                                    for k, v in self.checks.items()]}]
        if path == "commits/main":
            return {"sha": self.main}
        if path == "actions/runs/18":
            values = self.writes[-1][1]["inputs"]
            shell = " shell " + values["test_shell_sha"] if "test_shell_sha" in values else ""
            return dict(self.run_info, id=18, head_sha=FIX, status="queued", conclusion=None,
                        display_title=f"Release {values['publish']}{shell} after 17@{FIX}")
        self.fail(path)

    def test_only_infrastructure_retries_failed_jobs(self):
        self.jobs = [job(1), job(2, ARTIFACT)]
        self.errors = {1: [recovery.DROPPED], 2: ["upload failed: ECONNRESET"]}
        self.assertEqual(recovery.retry(17, 1)["action"], "retried")
        self.assertEqual(self.writes, [("actions/runs/17/rerun-failed-jobs", {})])
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)

    def test_mixed_jobs_or_steps_and_missing_evidence_do_not_retry(self):
        for jobs, errors in [
            ([job(1), job(2, "Library tests")], {1: [recovery.DROPPED], 2: ["failed"]}),
            ([job(1, "Cargo", ARTIFACT)], {1: ["HTTP 503"]}),
            ([job(1, "Cargo")], {1: [recovery.DROPPED]}),
            ([job(1, ARTIFACT)], {1: ["HTTP 403"]}),
            ([job(1, ARTIFACT)], {1: ["HTTP 403 Forbidden after ECONNRESET"]}),
            ([job(1, ARTIFACT)], {1: ["HTTP/2 401 after HTTP 503"]}),
            ([job(1, ARTIFACT)], {1: ["artifact already exists after HTTP 502"]}),
            ([job(1, ARTIFACT)], {1: ["HTTP 502", "artifact already exists"]}),
            ([job(1)], {1: []}),
        ]:
            with self.subTest(jobs=jobs, errors=errors):
                self.jobs, self.errors = jobs, errors
                self.assertEqual(recovery.retry(17, 1)["action"], "diagnose")
        self.assertFalse(self.writes)

    def test_third_attempt_and_stale_or_cancelled_events(self):
        self.jobs, self.errors = [job(1)], {1: [recovery.DROPPED]}
        self.run_info.update(run_attempt=3)
        self.assertEqual(recovery.retry(17, 3)["action"], "exhausted")
        self.assertEqual(recovery.retry(17, 2)["action"], "idle")
        self.assertEqual(recovery.retry(16, 1)["action"], "idle")
        self.run_info.update(run_attempt=1, conclusion="cancelled")
        self.assertEqual(recovery.retry(17, 1)["action"], "idle")
        self.assertEqual(recovery.status()["action"], "idle")
        self.assertFalse(self.writes)

    def test_diagnose_early_but_wait_to_restart(self):
        self.run_info.update(status="in_progress", conclusion=None)
        self.assertEqual(recovery.status()["action"], "diagnose-early")
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertEqual(recovery.retry(17, 1)["action"], "idle")
        self.assertFalse(self.writes)

    def test_fix_restarts_same_plan_on_merged_sha_exactly_once(self):
        self.run_info.update(display_title=f"Release draft shell {SHELL}")
        self.assertEqual(recovery.status()["branch"], self.pr["head"]["ref"])
        self.assertEqual(recovery.retry(17, 1)["action"], "diagnose")
        self.assertFalse(self.writes)
        self.assertEqual(recovery.restart(17, 1, 23)["run"], 18)
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertEqual(self.writes, [("actions/workflows/release.yml/dispatches", {
            "ref": "main", "inputs": {"publish": "draft", "test_shell_sha": SHELL,
                                      "recovery": f"17@{FIX}"}})])
        self.assertTrue((Path(self.common) / "release-recovery/17").is_file())

    @patch.object(recovery.time, "sleep")
    def test_wait_for_the_dispatched_title_without_resubmitting(self, sleep):
        reads = []

        def delayed_title(path, **kw):
            result = self.api(path, **kw)
            if path == "actions/runs/18":
                reads.append(path)
                if len(reads) == 1:
                    result["display_title"] = "Release"
            return result

        with patch.object(recovery, "api", side_effect=delayed_title):
            self.assertEqual(recovery.restart(17, 1, 23)["run"], 18)
        self.assertEqual(len(reads), 2)
        sleep.assert_called_once()
        self.assertEqual(len(self.writes), 1)

    @patch.object(recovery.time, "sleep")
    def test_mismatched_dispatch_stays_reserved(self, sleep):
        def wrong_title(path, **kw):
            result = self.api(path, **kw)
            if path == "actions/runs/18":
                result["display_title"] = f"Release prerelease after 17@{FIX}"
            return result

        with patch.object(recovery, "api", side_effect=wrong_title):
            self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
            self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertEqual(sleep.call_count, 3)
        self.assertEqual(len(self.writes), 1)

    def test_repeated_repair_inherits_artifacts_only_mode(self):
        self.run_info.update(display_title=f"Release none after 16@{OLD}")
        self.assertEqual(recovery.restart(17, 1, 23)["publish"], "none")
        self.assertEqual(self.writes[0][1]["inputs"], {"publish": "none", "recovery": f"17@{FIX}"})

    def test_moved_attempt_during_classification_prevents_retry(self):
        self.jobs, self.errors = [job(1)], {1: [recovery.DROPPED]}
        with patch.object(recovery, "latest", side_effect=[self.run_info, dict(self.run_info, run_attempt=2)]):
            self.assertRaises(recovery.Hold, recovery.retry, 17, 1)
        self.assertFalse(self.writes)

    def test_dispatch_timeout_does_not_send_a_second_request(self):
        def timeout(path, **kw):
            if kw.get("data") is not None:
                self.writes.append(path)
                raise TimeoutError
            return self.api(path, **kw)

        with patch.object(recovery, "api", side_effect=timeout):
            self.assertRaises(TimeoutError, recovery.restart, 17, 1, 23)
            self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertEqual(self.writes, ["actions/workflows/release.yml/dispatches"])

    def test_candidate_landed_on_wrong_commit(self):
        self.run_info.update(display_title=f"Release draft after 16@{FIX}")
        self.assertRaises(recovery.Hold, recovery.status)
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertFalse(self.writes)

    def test_unknown_or_unrelated_candidates_never_dispatch(self):
        for change in (dict(display_title="Release"), dict(display_title="Release promotion"),
                       dict(display_title="Release custom"), dict(actor={"login": "other"}),
                       dict(head_branch="feature/other"), dict(event="pull_request"),
                       dict(head_repository={"full_name": "other/repo"})):
            with self.subTest(change=change), patch.dict(self.run_info, change):
                self.assertEqual(recovery.status()["action"], "idle")
                self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertFalse(self.writes)

    def test_publication_requires_reconciliation_even_with_transfer_error(self):
        self.jobs, self.errors = [job(1, ARTIFACT, name="publish")], {1: ["HTTP 503"]}
        self.assertEqual(recovery.retry(17, 1)["action"], "inspect-publication")
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertFalse(self.writes)

    def test_absent_or_null_merge_commit_holds_without_reserving_a_dispatch(self):
        del self.pr["merge_commit_sha"]
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.pr["merge_commit_sha"] = None
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertFalse(self.writes)
        self.assertFalse((Path(self.common) / "release-recovery/17").exists())

    def test_wrong_pr_checks_attempt_version_or_main_prevent_restart(self):
        for change in (dict(merged=False), dict(merge_commit_sha=OLD), dict(base={"ref": "elsewhere"}),
                       dict(user={"login": "someone"}), dict(head={**self.pr["head"], "ref": "unrelated"})):
            with self.subTest(change=change), patch.dict(self.pr, change):
                self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        with patch.dict(self.checks, {"Rust gate": "failure"}):
            self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertRaises(recovery.Hold, recovery.restart, 17, 2, 23)
        self.new_version = "1.2.4"
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.new_version = "1.2.3"
        self.main = HEAD
        self.assertRaises(recovery.Hold, recovery.restart, 17, 1, 23)
        self.assertFalse(self.writes)
