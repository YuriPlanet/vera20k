"""Classify Release failures and restart a candidate only after its repair PR merges.

The hosted workflow owns same-commit reruns. The maintainer's local Codex
session owns diagnosis, reviewed repairs and fresh dispatches. Neither path
executes log text or uses the failed revision's scripts for recovery.
"""
from __future__ import annotations

import argparse
import base64
import json
from pathlib import Path
import re
import subprocess
import sys
import time
import tomllib

REPO = "YuriPlanet/vera20k"
WORKFLOW = ".github/workflows/release.yml"
MAX_ATTEMPTS = 3
CANDIDATE = re.compile(
    r"Release (draft|prerelease|none)(?: shell ([0-9a-f]{40}))?(?: after ([1-9][0-9]*)@([0-9a-f]{40}))?"
)
DROPPED = "The job was not acquired by Runner of type hosted even after multiple attempts"
TRANSFER = re.compile(r"Run actions/(?:upload-artifact|download-artifact|checkout)@[0-9a-f]{40}")
HTTP_STATUS = re.compile(
    r"\b(?:HTTP(?:/[0-9.]+| error)?|status(?: code)?|server returned)[: =]+([45][0-9]{2})\b", re.I
)
HARD_FAILURE = re.compile(
    r"\b(?:forbidden|unauthorized|denied|permission|conflict|already exists|not found|"
    r"quota|invalid credentials|signature|authentication|rate limit)\b", re.I
)
NETWORK = re.compile(r"\b(?:EAI_AGAIN|ECONNRESET|ETIMEDOUT|ECONNABORTED|ENETUNREACH)\b", re.I)


def transient_transfer(message: str) -> bool:
    statuses = set(HTTP_STATUS.findall(message))
    if HARD_FAILURE.search(message) or statuses - {"502", "503", "504"}:
        return False
    return bool(statuses or NETWORK.search(message))


class Hold(Exception):
    """Stop recovery without authorizing another build."""


def api(path: str, *, pages: bool = False, data: dict | None = None):
    # The 2026 API omits merge_commit_sha from pull requests. Keep its
    # workflow dispatch response, which includes the new run ID.
    version = "2022-11-28" if re.fullmatch(r"pulls/[0-9]+", path) else "2026-03-10"
    command = ["gh", "api", "-H", f"X-GitHub-Api-Version: {version}", f"repos/{REPO}/{path}"]
    if pages:
        command += ["--paginate", "--slurp"]
    if data is not None:
        command += ["--method", "POST", "--input", "-"]
    out = subprocess.check_output(command, input=json.dumps(data).encode() if data is not None else None)
    return json.loads(out) if out.strip() else {}


def latest() -> dict:
    runs = api("actions/workflows/release.yml/runs?branch=main&event=workflow_dispatch&per_page=1")
    return next(iter(runs["workflow_runs"]), {})


def from_main(run: dict) -> bool:
    return (
        run.get("path") == WORKFLOW and run.get("event") == "workflow_dispatch"
        and run.get("head_branch") == "main" and run["head_repository"]["full_name"] == REPO
        and run["repository"]["full_name"] == REPO
    )


def failed(run: dict) -> bool:
    return from_main(run) and run["status"] == "completed" and run["conclusion"] == "failure"


def still_failed(run: dict) -> bool:
    current = latest()
    return failed(current) and all(current[k] == run[k] for k in ("id", "run_attempt", "head_sha"))


def infrastructure(job: dict, errors: list[str]) -> bool:
    """Positive evidence only. A timeout in arbitrary build or test code is not enough."""
    if not job["steps"]:
        return job["conclusion"] in ("failure", "cancelled") and errors == [DROPPED]
    if job["conclusion"] != "failure" or not errors:
        return False
    bad_steps = [s for s in job["steps"] if s["conclusion"] not in ("success", "skipped")]
    return (
        len(bad_steps) == 1 and bad_steps[0]["conclusion"] == "failure"
        and TRANSFER.fullmatch(bad_steps[0]["name"]) is not None
        and all(transient_transfer(error) for error in errors)
    )


def classify(run: dict) -> dict:
    if not from_main(run) or (run["status"] == "completed" and not failed(run)):
        return {"action": "idle"}
    rid, attempt = run["id"], run["run_attempt"]
    jobs = [job for page in api(f"actions/runs/{rid}/attempts/{attempt}/jobs?per_page=100", pages=True)
            for job in page["jobs"] if job["conclusion"] not in (None, "success", "skipped")]
    if not jobs and not failed(run):
        return {"action": "watch", "run": rid, "sha": run["head_sha"], "status": run["status"]}
    if not jobs:
        raise Hold("No failed jobs could be verified")
    transient, investigate = [], []
    for job in jobs:
        errors = [a["message"].strip() for page in api(
            f"check-runs/{job['id']}/annotations?per_page=100", pages=True)
            for a in page if a["annotation_level"] == "failure"]
        (transient if infrastructure(job, errors) else investigate).append(job["id"])
    if not failed(run):
        # Start investigating failed jobs while slower siblings finish.
        action = "diagnose-early" if any(j["conclusion"] == "failure" and j["id"] in investigate
                                        for j in jobs) else "watch"
    elif investigate:
        action = "diagnose"
    elif attempt < MAX_ATTEMPTS:
        action = "infrastructure"
    else:
        action = "exhausted"
    # Publishing may have already created a tag or draft. Promotion must always
    # reuse the bytes of a tested dev build. Neither can be restarted blindly.
    if any(job["name"] in ("publish", "promote") and job["steps"] for job in jobs):
        action = "inspect-publication"
    return dict(action=action, run=rid, attempt=attempt, sha=run["head_sha"],
                infrastructure=transient, investigate=investigate)


def retry(run_id: int, attempt: int) -> dict:
    """Only called by release-rerun.yml on a trusted default-branch checkout."""
    run = latest()
    if run.get("id") != run_id or run["run_attempt"] != attempt or not failed(run):
        return {"action": "idle"}
    result = classify(run)
    if result["action"] == "infrastructure":
        if not still_failed(run):
            raise Hold("Run changed during classification")
        api(f"actions/runs/{run_id}/rerun-failed-jobs", data={})
        result["action"] = "retried"
    return result


def candidate(run: dict) -> tuple[str, str | None] | None:
    """Only the signed-in maintainer's own new, standard candidate runs."""
    match = CANDIDATE.fullmatch(run.get("display_title", ""))
    if not match or not from_main(run):
        return None
    login = subprocess.check_output(["gh", "api", "user", "--jq", ".login"], text=True).strip()
    if run["actor"]["login"] != login:
        return None
    mode, shell, parent, expected = match.groups()
    if parent and expected != run["head_sha"]:
        raise Hold("Recovery dispatch landed on a different commit")
    return mode, shell


def status() -> dict:
    run = latest()
    if not run or (run["status"] == "completed" and not failed(run)):
        return {"action": "idle"}
    plan = candidate(run)
    if not plan:
        return {"action": "idle"}
    result = classify(run)
    result["publish"], result["shell_sha"] = plan
    if result["action"] in ("diagnose", "diagnose-early"):
        result["branch"] = f"feature/release-fix-{run['id']}"
    return result


def version(sha: str) -> str:
    content = api(f"contents/Cargo.toml?ref={sha}")["content"]
    return tomllib.loads(base64.b64decode(content).decode())["package"]["version"]


def repair_sha(run: dict, pr_number: int) -> str:
    pr = api(f"pulls/{pr_number}")
    if not (pr["merged"] and pr["base"]["ref"] == "main"
            and pr["head"]["repo"]["full_name"] == REPO
            and pr["head"]["ref"] == f"feature/release-fix-{run['id']}"
            and pr["user"]["login"] == run["actor"]["login"]):
        raise Hold("Expected a merged repair PR for this run from the initiating maintainer")
    sha = pr.get("merge_commit_sha")
    if not isinstance(sha, str) or not re.fullmatch(r"[a-f0-9]{40}", sha) or sha == run["head_sha"]:
        raise Hold("A new repair commit is required")
    if api(f"compare/{run['head_sha']}...{sha}")["status"] != "ahead":
        raise Hold("The repair does not include the failed revision")
    if version(sha) != version(run["head_sha"]):
        raise Hold("Release version changed")
    checks = {"Plan checks": set(), "Quick checks": set(), "Rust gate": set()}
    for page in api(f"commits/{pr['head']['sha']}/check-runs?per_page=100", pages=True):
        for check in page["check_runs"]:
            if check["name"] in checks and check["app"]["slug"] == "github-actions":
                checks[check["name"]].add(check["conclusion"])
    if (checks["Plan checks"] != {"success"} or checks["Quick checks"] != {"success"}
            or checks["Rust gate"] not in ({"success"}, {"skipped"})):
        raise Hold("Repair PR checks are missing or unsuccessful")
    return sha


def restart(run_id: int, attempt: int, pr_number: int) -> dict:
    run = latest()
    if run.get("id") != run_id or run["run_attempt"] != attempt:
        raise Hold("Another release or attempt superseded this one")
    plan = candidate(run)
    if not plan or not failed(run) or classify(run)["action"] != "diagnose":
        raise Hold("Only a failed candidate with a diagnosed problem can be rebuilt")
    mode, shell = plan
    sha = repair_sha(run, pr_number)
    # Reserve once across linked checkouts before the POST. On an ambiguous
    # network failure reconcile the run manually instead of dispatching twice.
    common = subprocess.check_output(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], text=True).strip()
    folder = Path(common) / "release-recovery"
    folder.mkdir(exist_ok=True)
    marker = folder / str(run_id)
    if not still_failed(run) or api("commits/main")["sha"] != sha:
        raise Hold("The candidate or main moved before dispatch")
    try:
        with marker.open("x") as out:
            json.dump(dict(sha=sha, pr=pr_number, publish=mode), out)
    except FileExistsError:
        raise Hold("Dispatch already reserved. Check the run history before taking further action")
    inputs = {"publish": mode, "recovery": f"{run_id}@{sha}"}
    if shell:
        inputs["test_shell_sha"] = shell
    response = api("actions/workflows/release.yml/dispatches", data={"ref": "main", "inputs": inputs})
    new_id = response.get("workflow_run_id")
    if not new_id:
        raise Hold("Dispatch response had no ID. Reconcile the reserved dispatch in Actions")
    # The first read can precede GitHub filling in the run title. Only
    # reread this dispatch's ID, never submit another workflow request.
    for delay in (0, 2, 5, 10):
        if delay:
            time.sleep(delay)
        new = api(f"actions/runs/{new_id}")
        if new["id"] != new_id or new["head_sha"] != sha:
            raise Hold(f"Dispatch {new_id} returned an unexpected revision. Inspect Actions")
        if candidate(new) == plan and new["display_title"].endswith(f" after {run_id}@{sha}"):
            break
        if new["status"] not in ("queued", "requested", "pending", "in_progress"):
            raise Hold(f"Dispatch {new_id} returned an unexpected candidate. Inspect Actions")
    else:
        raise Hold(f"Could not verify dispatch {new_id}. Inspect Actions")
    return dict(action="dispatched", previous=run_id, sha=sha, publish=mode,
                run=new_id, shell_sha=shell)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("status")
    for name in ("retry", "restart"):
        command = sub.add_parser(name)
        command.add_argument("run", type=int)
        command.add_argument("attempt", type=int)
        if name == "restart":
            command.add_argument("pr", type=int)
    args = parser.parse_args()
    try:
        if args.command == "status":
            result = status()
        elif args.command == "retry":
            result = retry(args.run, args.attempt)
        else:
            result = restart(args.run, args.attempt, args.pr)
    except Hold as exc:
        sys.exit(f"Recovery paused: {exc}")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
