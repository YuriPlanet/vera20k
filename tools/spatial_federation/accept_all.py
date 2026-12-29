"""Unified source-acceptance orchestrator for the Spatial Federation gates.

This tool is deliberately source-only by default: it never launches Cargo,
the native GUI or performance runs unless an external gate is marked ready in
acceptance_plan.json and the explicit permission flag is supplied. The current
plan marks every Rust/GUI/scale/perf gate not_run with an explicit reason.
"""
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile
import time

from tools.spatial_federation import console_io

SCHEMA = 1
PHASES = ("baseline", "core", "runtime", "client", "topology", "scale", "perf")
KINDS = ("static", "python", "node", "patch-rebuild", "cargo", "gui", "perf")
RUN_STATUSES = ("ready", "not_run")
STATIC_CHECKS = ("repo-preflight", "r1e-baseline")
PATCH_CHECKS = ("upstream-tree-diff-replay",)
REQUIREMENTS = ("retail", "gui", "perf", "cargo")
EXIT_PASS, EXIT_FAILED, EXIT_PARTIAL, EXIT_BLOCKED = 0, 1, 2, 3
MIN_FREE_BYTES = 16 * 1024 * 1024
# Kept as a module-level seam so unit tests can inject fake child processes.
POPEN = subprocess.Popen
PLAN_REL = "tools/spatial_federation/acceptance_plan.json"
REPO_MARKERS = (
    "src/sim/movement/parallel_pass.rs",
    "spatial/Cargo.toml",
    "tools/spatial_federation/verify.py",
)
SHA = re.compile(r"^[0-9a-f]{40}$")
ID_RE = re.compile(r"^[a-z0-9][a-z0-9._-]{0,79}$")
KIND_PERMISSION = {"cargo": "cargo", "gui": "gui", "perf": "perf"}
PLACEHOLDERS = {
    "python": {"{python}"},
    "node": {"{node}"},
    "cargo": {"{cargo}"},
    "gui": {"{python}", "{node}", "{cargo}"},
    "perf": {"{python}", "{node}", "{cargo}"},
}
REQUIRED_GATE_KEYS = (
    "id", "title", "phase", "kind", "full_test_name", "crate", "features",
    "fixture", "expected", "negative", "entry", "implemented", "run_status",
    "log_path", "required", "depends_on",
)
OPTIONAL_GATE_KEYS = ("not_run_reason", "requires", "command", "check")
TOP_KEYS = ("schema", "tool", "description", "phases", "gates")


class PlanError(ValueError):
    """The acceptance plan is malformed or internally inconsistent."""


class PreflightError(ValueError):
    """Repository, patch, tools, disk or output-path preflight failed."""


def now_utc():
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")


def sha256_bytes(data):
    return hashlib.sha256(data).hexdigest()


def file_digest(path):
    digest = hashlib.sha256()
    with open(path, "rb") as stream:
        for chunk in iter(lambda: stream.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _nonzero_string(value, label):
    if not isinstance(value, str) or not value.strip():
        raise PlanError(label + " must be a nonempty string")
    return value


def _string_list(value, label, allow_empty=True):
    if not isinstance(value, list):
        raise PlanError(label + " must be a list")
    if not allow_empty and not value:
        raise PlanError(label + " must not be empty")
    for item in value:
        if not isinstance(item, str) or not item.strip():
            raise PlanError(label + " must contain nonempty strings")
    return value


def _normalize_names(value, label):
    if isinstance(value, str):
        names = [value]
    elif isinstance(value, list):
        names = value
    else:
        raise PlanError(label + " must be a string or list of strings")
    if not names:
        raise PlanError(label + " must not be empty")
    seen = set()
    for name in names:
        if not isinstance(name, str) or not name.strip():
            raise PlanError(label + " must contain nonempty strings")
        if name in seen:
            raise PlanError(label + " contains duplicate name: " + name)
        seen.add(name)
    return names


def _validate_command(gate):
    kind = gate["kind"]
    command = gate.get("command")
    if command is None:
        if gate["run_status"] == "ready":
            raise PlanError(gate["id"] + ": ready executable gate requires command")
        return None
    if not isinstance(command, list) or not command:
        raise PlanError(gate["id"] + ": command must be a nonempty list")
    for token in command:
        if not isinstance(token, str) or not token.strip() or any(c in token for c in "\r\n\x00"):
            raise PlanError(gate["id"] + ": command tokens must be nonempty single-line strings")
    if command[0] not in PLACEHOLDERS[kind]:
        raise PlanError(gate["id"] + ": command executable placeholder is not allowed for kind " + kind)
    for token in command[1:]:
        if "{" in token or "}" in token:
            raise PlanError(gate["id"] + ": placeholders are only allowed as the first command token")
        if token.startswith("/") or token.startswith("\\") or re.match(r"^[A-Za-z]:[\\/]", token):
            raise PlanError(gate["id"] + ": command arguments must stay repository-relative")
    return list(command)


def validate_plan(data):
    if not isinstance(data, dict):
        raise PlanError("plan must be a JSON object")
    extra = set(data) - set(TOP_KEYS)
    if extra:
        raise PlanError("unknown top-level plan keys: " + ", ".join(sorted(extra)))
    for key in TOP_KEYS:
        if key not in data:
            raise PlanError("missing top-level plan key: " + key)
    if data["schema"] != SCHEMA:
        raise PlanError("unsupported plan schema")
    if data["tool"] != "tools/spatial_federation/accept_all.py":
        raise PlanError("plan tool must be tools/spatial_federation/accept_all.py")
    _nonzero_string(data["description"], "description")
    if data["phases"] != list(PHASES):
        raise PlanError("plan phases must match the supported phase order")
    raw_gates = data["gates"]
    if not isinstance(raw_gates, list) or not raw_gates:
        raise PlanError("plan gates must be a nonempty list")
    gates = []
    ids = set()
    logs = set()
    names = set()
    for index, raw in enumerate(raw_gates):
        where = "gate[" + str(index) + "]"
        if not isinstance(raw, dict):
            raise PlanError(where + " must be an object")
        extra = set(raw) - set(REQUIRED_GATE_KEYS) - set(OPTIONAL_GATE_KEYS)
        if extra:
            raise PlanError(where + " has unknown keys: " + ", ".join(sorted(extra)))
        for key in REQUIRED_GATE_KEYS:
            if key not in raw:
                raise PlanError(where + " missing required key: " + key)
        gate = dict(raw)
        gate["id"] = _nonzero_string(gate["id"], where + ".id")
        if not ID_RE.fullmatch(gate["id"]):
            raise PlanError(where + ".id is not a valid gate slug: " + gate["id"])
        if gate["id"] in ids:
            raise PlanError("duplicate gate id: " + gate["id"])
        ids.add(gate["id"])
        where = "gate " + gate["id"]
        gate["title"] = _nonzero_string(gate["title"], where + ".title")
        if gate["phase"] not in PHASES:
            raise PlanError(where + ": invalid phase " + repr(gate["phase"]))
        if gate["kind"] not in KINDS:
            raise PlanError(where + ": invalid kind " + repr(gate["kind"]))
        gate["full_test_name"] = _normalize_names(gate["full_test_name"], where + ".full_test_name")
        for name in gate["full_test_name"]:
            if name in names:
                raise PlanError(where + ": duplicate full_test_name across plan: " + name)
            names.add(name)
        gate["crate"] = _nonzero_string(gate["crate"], where + ".crate")
        gate["features"] = _string_list(gate["features"], where + ".features")
        for key in ("fixture", "expected", "negative", "entry"):
            gate[key] = _nonzero_string(gate[key], where + "." + key)
        if not isinstance(gate["implemented"], bool):
            raise PlanError(where + ".implemented must be a boolean")
        if gate["run_status"] not in RUN_STATUSES:
            raise PlanError(where + ": invalid run_status " + repr(gate["run_status"]))
        reason = gate.get("not_run_reason")
        if gate["run_status"] == "not_run":
            gate["not_run_reason"] = _nonzero_string(reason, where + ".not_run_reason")
        elif reason is not None:
            raise PlanError(where + ": ready gate must not declare not_run_reason")
        if gate["run_status"] == "ready" and not gate["implemented"]:
            raise PlanError(where + ": ready gate must be implemented")
        log_path = _nonzero_string(gate["log_path"], where + ".log_path")
        if "\\" in log_path or log_path.startswith("/") or ":" in log_path:
            raise PlanError(where + ".log_path must be a relative POSIX path")
        posix = PurePosixPath(log_path)
        if str(posix) != log_path or len(posix.parts) < 2 or posix.parts[0] != "logs":
            raise PlanError(where + ".log_path must be a normalized path under logs/")
        if any(part in ("", ".", "..") for part in posix.parts) or posix.suffix != ".log":
            raise PlanError(where + ".log_path must name a .log file under logs/")
        if log_path in logs:
            raise PlanError("duplicate log_path: " + log_path)
        logs.add(log_path)
        if not isinstance(gate["required"], bool):
            raise PlanError(where + ".required must be a boolean")
        gate["depends_on"] = _string_list(gate["depends_on"], where + ".depends_on")
        if len(set(gate["depends_on"])) != len(gate["depends_on"]):
            raise PlanError(where + ".depends_on contains duplicates")
        requires = gate.get("requires", [])
        requires = _string_list(requires, where + ".requires")
        if any(tag not in REQUIREMENTS for tag in requires):
            raise PlanError(where + ".requires contains an unknown capability")
        if len(set(requires)) != len(requires):
            raise PlanError(where + ".requires contains duplicates")
        gate["requires"] = list(requires)
        needed = KIND_PERMISSION.get(gate["kind"])
        if needed is not None and needed not in gate["requires"]:
            raise PlanError(where + ": kind " + gate["kind"] + " requires capability " + needed)
        if gate["kind"] == "static":
            if gate.get("check") not in STATIC_CHECKS:
                raise PlanError(where + ": static gate requires a known check")
            if "command" in gate:
                raise PlanError(where + ": static gate must not declare command")
        elif gate["kind"] == "patch-rebuild":
            if gate.get("check") not in PATCH_CHECKS:
                raise PlanError(where + ": patch-rebuild gate requires a known check")
            if "command" in gate:
                raise PlanError(where + ": patch-rebuild gate must not declare command")
        else:
            if "check" in gate:
                raise PlanError(where + ": only static/patch-rebuild gates use check")
            gate["command"] = _validate_command(gate)
        gates.append(gate)
    for gate in gates:
        for dep in gate["depends_on"]:
            if dep == gate["id"]:
                raise PlanError(gate["id"] + ": gate cannot depend on itself")
            if dep not in ids:
                raise PlanError(gate["id"] + ": unknown dependency " + dep)
    order = _topological_order(gates)
    return gates, order


def _topological_order(gates):
    by_id = {gate["id"]: gate for gate in gates}
    state = {}
    stack = []
    ordered = []

    def visit(gate_id):
        status = state.get(gate_id, 0)
        if status == 2:
            return
        if status == 1:
            start = stack.index(gate_id)
            raise PlanError("dependency cycle: " + " -> ".join(stack[start:] + [gate_id]))
        state[gate_id] = 1
        stack.append(gate_id)
        for dep in by_id[gate_id]["depends_on"]:
            visit(dep)
        stack.pop()
        state[gate_id] = 2
        ordered.append(by_id[gate_id])

    for gate in gates:
        visit(gate["id"])
    return ordered


def _reject_duplicate_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise PlanError("duplicate JSON key: " + key)
        result[key] = value
    return result


def load_plan(path):
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as exc:
        raise PlanError("cannot read acceptance plan: " + str(exc)) from exc
    try:
        data = json.loads(text, object_pairs_hook=_reject_duplicate_keys)
    except json.JSONDecodeError as exc:
        raise PlanError("acceptance plan is not valid JSON: " + str(exc)) from exc
    return validate_plan(data)


def selected_gate_ids(gates, phase):
    wanted = {gate["id"] for gate in gates if phase == "all" or gate["phase"] == phase}
    by_id = {gate["id"]: gate for gate in gates}
    closure = set(wanted)
    pending = list(wanted)
    while pending:
        gate_id = pending.pop()
        for dep in by_id[gate_id]["depends_on"]:
            if dep not in closure:
                closure.add(dep)
                pending.append(dep)
    return closure


class Transcript:
    def __init__(self):
        self.commands = []
        self.lines = []

    def add(self, argv, cwd, returncode, started, finished, duration_ms,
            stdout=None, stderr=None, include_stdout=True, input_bytes=None):
        text_out = "" if stdout is None else stdout.decode("utf-8", errors="replace")
        text_err = "" if stderr is None else stderr.decode("utf-8", errors="replace")
        record = {
            "command": [str(x) for x in argv],
            "cwd": str(cwd),
            "exit_code": returncode,
            "started_at": started,
            "finished_at": finished,
            "duration_ms": duration_ms,
        }
        if stdout is not None:
            record["stdout_sha256"] = sha256_bytes(stdout)
            record["stdout_bytes"] = len(stdout)
        if stderr is not None:
            record["stderr_sha256"] = sha256_bytes(stderr)
            record["stderr_bytes"] = len(stderr)
        if input_bytes is not None:
            record["stdin_sha256"] = sha256_bytes(input_bytes)
            record["stdin_bytes"] = len(input_bytes)
        self.commands.append(record)
        self.lines.append("$ " + subprocess.list2cmdline(record["command"]))
        self.lines.append("cwd: " + record["cwd"])
        self.lines.append("exit: " + str(returncode) + "  start: " + started +
                          "  end: " + finished + "  duration_ms: " + str(duration_ms))
        if input_bytes is not None:
            self.lines.append("stdin: " + str(len(input_bytes)) + " bytes sha256=" +
                              record["stdin_sha256"])
        if include_stdout and text_out:
            self.lines.append("stdout:")
            self.lines.append(text_out.rstrip("\n"))
        if include_stdout and text_err:
            self.lines.append("stderr:")
            self.lines.append(text_err.rstrip("\n"))
        if not include_stdout:
            self.lines.append("stdout: " + str(record.get("stdout_bytes", 0)) +
                              " bytes sha256=" + str(record.get("stdout_sha256", "")))
        self.lines.append("")


def _run_preflight_command(transcript, argv, cwd, env=None, input_bytes=None, include_stdout=True):
    started = now_utc()
    t0 = time.perf_counter()
    try:
        proc = subprocess.run(argv, cwd=cwd, env=env, input=input_bytes,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    except OSError as exc:
        finished = now_utc()
        transcript.add(argv, cwd, None, started, finished,
                       int((time.perf_counter() - t0) * 1000),
                       stdout=str(exc).encode("utf-8"), stderr=b"",
                       include_stdout=include_stdout, input_bytes=input_bytes)
        raise PreflightError("cannot run " + argv[0] + ": " + str(exc)) from exc
    finished = now_utc()
    transcript.add(argv, cwd, proc.returncode, started, finished,
                   int((time.perf_counter() - t0) * 1000),
                   stdout=proc.stdout, stderr=proc.stderr,
                   include_stdout=include_stdout, input_bytes=input_bytes)
    return proc


def _git(transcript, repo, args, env=None, input_bytes=None, include_stdout=True, check=True):
    proc = _run_preflight_command(transcript, ["git", *args], repo, env=env,
                                  input_bytes=input_bytes, include_stdout=include_stdout)
    if check and proc.returncode != 0:
        detail = (proc.stderr or proc.stdout or b"").decode("utf-8", errors="replace").strip()
        raise PreflightError("git " + " ".join(args[:2]) + " failed: " + detail)
    return proc


def _tool_version(transcript, argv, cwd):
    proc = _run_preflight_command(transcript, argv, cwd)
    if proc.returncode != 0:
        raise PreflightError("tool version check failed: " + " ".join(argv))
    text = (proc.stdout + proc.stderr).decode("utf-8", errors="replace").strip()
    return text


def _needed_tools(selected_gates, permissions):
    needs = {"python": False, "node": False, "cargo": False}
    for gate in selected_gates:
        if gate["run_status"] != "ready":
            continue
        command = gate.get("command") or []
        first = command[0] if command else None
        if gate["kind"] == "python" or first == "{python}":
            needs["python"] = True
        if gate["kind"] == "node" or first == "{node}":
            needs["node"] = True
        if first == "{cargo}":
            if permissions["cargo"]:
                needs["cargo"] = True
            else:
                continue
    return needs


def _disk_check(out_path, repo):
    def ancestor(path):
        current = path.resolve()
        while not current.exists():
            parent = current.parent
            if parent == current:
                break
            current = parent
        return current

    anchors = {"output directory": ancestor(out_path), "checkout": ancestor(repo)}
    measured = {}
    volumes = {}
    for label, anchor in anchors.items():
        key = os.path.splitdrive(str(anchor))[0].lower() or str(anchor)
        volumes.setdefault(key, []).append((label, anchor))
    for key, entries in volumes.items():
        anchor = entries[0][1]
        try:
            usage = shutil.disk_usage(anchor)
        except OSError as exc:
            raise PreflightError("cannot measure free disk space for " + str(anchor) + ": " + str(exc)) from exc
        measured[key] = {
            "volume": key or anchor.anchor or os.sep,
            "anchor": str(anchor),
            "free_bytes": usage.free,
            "required_bytes": MIN_FREE_BYTES,
            "labels": [label for label, _ in entries],
        }
    short = [entry for entry in measured.values() if entry["free_bytes"] < MIN_FREE_BYTES]
    if short:
        detail = "; ".join(str(e["anchor"]) + " has " + str(e["free_bytes"]) + " bytes free" for e in short)
        raise PreflightError("insufficient free disk space (require " + str(MIN_FREE_BYTES) +
                             " bytes): " + detail)
    return list(measured.values())


def _patch_replay(transcript, repo, upstream_tree, expected_tree):
    def run_git(args, env=None, input_bytes=None, include_stdout=True):
        return _git(transcript, repo, args, env=env, input_bytes=input_bytes,
                    include_stdout=include_stdout)

    forward = _git(transcript, repo,
                   ["diff", "--binary", "--full-index", "--no-renames",
                    upstream_tree, expected_tree, "--"], include_stdout=False).stdout
    reverse = _git(transcript, repo,
                   ["diff", "--binary", "--full-index", "--no-renames",
                    expected_tree, upstream_tree, "--"], include_stdout=False).stdout
    if not forward:
        raise PreflightError("candidate patch diff is empty; upstream and expected trees are identical")
    with tempfile.TemporaryDirectory(prefix="vera20k-accept-index-") as temp:
        env = dict(os.environ, GIT_INDEX_FILE=str(Path(temp) / "index"))
        run_git(["read-tree", upstream_tree], env=env)
        run_git(["apply", "--cached", "--whitespace=nowarn", "-"], env=env, input_bytes=forward)
        rebuilt = run_git(["write-tree"], env=env).stdout.decode().strip()
        if rebuilt != expected_tree:
            raise PreflightError("forward patch replay produced " + rebuilt +
                                 ", expected " + expected_tree)
        run_git(["read-tree", expected_tree], env=env)
        run_git(["apply", "--cached", "--whitespace=nowarn", "-"], env=env, input_bytes=reverse)
        reverted = run_git(["write-tree"], env=env).stdout.decode().strip()
        if reverted != upstream_tree:
            raise PreflightError("reverse patch replay produced " + reverted +
                                 ", expected " + upstream_tree)
    return {
        "forward_diff_sha256": sha256_bytes(forward),
        "forward_diff_bytes": len(forward),
        "reverse_diff_sha256": sha256_bytes(reverse),
        "reverse_diff_bytes": len(reverse),
        "forward_tree": rebuilt,
        "reverse_tree": reverted,
    }


def _resolve_plan_binding(repo, plan_arg):
    repo_res = repo.resolve()
    if plan_arg is None:
        candidate = (repo_res / PLAN_REL).resolve()
    else:
        raw = Path(plan_arg)
        candidate = (raw if raw.is_absolute() else (repo_res / raw)).resolve()
    if candidate == repo_res or not candidate.is_relative_to(repo_res):
        raise PreflightError("--plan must be inside the repository checkout: " + repr(str(plan_arg)))
    plan_rel = candidate.relative_to(repo_res).as_posix()
    if plan_rel != PLAN_REL:
        raise PreflightError("--plan must be the canonical acceptance plan path " + PLAN_REL +
                             "; other paths are rejected even if tracked in --expected-tree: " + plan_rel)
    if not candidate.is_file():
        raise PreflightError("acceptance plan file does not exist inside repository: " + plan_rel)
    return candidate, plan_rel


def _bind_plan_to_tree(transcript, repo, expected_tree, plan_path, plan_rel):
    spec = expected_tree + ":" + plan_rel
    kind = _git(transcript, repo, ["cat-file", "-t", spec], check=False)
    if kind.returncode != 0 or kind.stdout.decode("utf-8", errors="replace").strip() != "blob":
        raise PreflightError("--plan must exist as a blob in --expected-tree: " + plan_rel)
    try:
        data = plan_path.read_bytes()
    except OSError as exc:
        raise PreflightError("cannot read acceptance plan from checkout: " + str(exc)) from exc
    blob_bytes = _git(transcript, repo, ["cat-file", "blob", spec], include_stdout=False).stdout
    expected_blob = _git(transcript, repo, ["rev-parse", spec]).stdout.decode().strip()
    # ``git hash-object --path`` applies the checkout's documented clean/eol
    # filters, so a Windows worktree checked out with CRLF matches its LF blob
    # while any real content modification or untracked plan still differs.
    actual_blob = _git(transcript, repo, ["hash-object", "--path=" + plan_rel, str(plan_path)])
    if actual_blob.stdout.decode().strip() != expected_blob:
        raise PreflightError("--plan file differs from the blob in --expected-tree "
                             "(modified or untracked plan rejected): " + plan_rel)
    return {
        "plan_sha256": sha256_bytes(blob_bytes),
        "plan_worktree_sha256": sha256_bytes(data),
        "plan_eol_normalized": data != blob_bytes,
    }


def perform_preflight(args, phase):
    repo = Path(args.repo).resolve()
    if not repo.is_dir():
        raise PreflightError("--repo must be an existing directory: " + str(repo))
    for marker in REPO_MARKERS:
        if not (repo / marker).exists():
            raise PreflightError("missing repository marker: " + marker)
    expected_tree = args.expected_tree
    upstream_sha = args.upstream_sha
    if not isinstance(expected_tree, str) or not SHA.fullmatch(expected_tree):
        raise PreflightError("--expected-tree must be a full 40-hex tree SHA")
    if not isinstance(upstream_sha, str) or not SHA.fullmatch(upstream_sha):
        raise PreflightError("--upstream-sha must be a full 40-hex commit SHA")
    out_path = Path(args.out).resolve()
    if out_path.exists() or out_path.is_symlink():
        raise PreflightError("--out must not already exist (fresh directory required): " + str(out_path))
    if out_path == repo or out_path.is_relative_to(repo):
        raise PreflightError("--out must be outside the source checkout: " + str(out_path))
    retail = None
    if args.retail_dir is not None:
        retail = Path(args.retail_dir).resolve()
        if not retail.is_dir():
            raise PreflightError("--retail-dir must be an existing directory: " + str(retail))
    permissions = {
        "gui": bool(args.allow_gui),
        "perf": bool(args.allow_perf),
        "cargo": bool(getattr(args, "allow_cargo", False)),
    }
    transcript = Transcript()
    tools = {}
    git_exe = shutil.which("git")
    if not git_exe:
        raise PreflightError("git executable not found")
    tools["git"] = _tool_version(transcript, [git_exe, "--version"], repo)
    python_exe = sys.executable
    if not python_exe or not Path(python_exe).is_file():
        raise PreflightError("python executable not found")
    tools["python"] = _tool_version(transcript, [python_exe, "--version"], repo)
    node_exe = shutil.which("node")
    if node_exe:
        tools["node"] = _tool_version(transcript, [node_exe, "--version"], repo)
    else:
        tools["node"] = None
    cargo_exe = shutil.which("cargo")
    tools["cargo"] = None
    head = _git(transcript, repo, ["rev-parse", "--verify", "HEAD^{commit}"], include_stdout=True).stdout.decode().strip()
    if head != upstream_sha:
        # NEXT-02 candidates are committed descendants of the fixed upstream
        # commit (N1/N2 checkpoints). Keep rejecting unrelated histories while
        # accepting a clean candidate HEAD whose ancestry contains upstream.
        ancestor = _git(transcript, repo, ["merge-base", "--is-ancestor", upstream_sha, head], check=False)
        if ancestor.returncode != 0:
            raise PreflightError("HEAD " + head + " does not match --upstream-sha " + upstream_sha
                                 + " or descend from it")
    upstream_type = _git(transcript, repo, ["cat-file", "-t", upstream_sha]).stdout.decode().strip()
    if upstream_type != "commit":
        raise PreflightError("--upstream-sha is not a commit object: " + upstream_type)
    upstream_tree = _git(transcript, repo,
                         ["rev-parse", "--verify", upstream_sha + "^{tree}"]).stdout.decode().strip()
    index_tree = _git(transcript, repo, ["write-tree"]).stdout.decode().strip()
    if index_tree != expected_tree:
        raise PreflightError("staged index tree " + index_tree + " does not match --expected-tree " + expected_tree)
    expected_type = _git(transcript, repo, ["cat-file", "-t", expected_tree]).stdout.decode().strip()
    if expected_type != "tree":
        raise PreflightError("--expected-tree is not a tree object: " + expected_type)
    plan_path, plan_rel = _resolve_plan_binding(repo, getattr(args, "plan", None))
    plan_binding = _bind_plan_to_tree(transcript, repo, expected_tree, plan_path, plan_rel)
    gates, order = load_plan(plan_path)
    selected_ids = selected_gate_ids(gates, phase)
    if not selected_ids:
        raise PreflightError("no gates selected for phase " + phase)
    selected = [gate for gate in order if gate["id"] in selected_ids]
    for gate in selected:
        log_path = out_path.joinpath(*PurePosixPath(gate["log_path"]).parts)
        if not log_path.is_relative_to(out_path):
            raise PreflightError("log path escapes output directory: " + gate["log_path"])
    needs = _needed_tools(selected, permissions)
    if needs["node"] and not node_exe:
        raise PreflightError("node executable not found but a ready node gate is selected")
    if needs["cargo"]:
        if not cargo_exe:
            raise PreflightError("cargo executable not found but an authorized ready cargo gate is selected")
        tools["cargo"] = _tool_version(transcript, [cargo_exe, "--version"], repo)
    diff_check = _git(transcript, repo, ["diff", "--quiet"], check=False)
    if diff_check.returncode == 1:
        names = _git(transcript, repo, ["diff", "--name-only"]).stdout.decode("utf-8", errors="replace").strip()
        raise PreflightError("checkout has unstaged tracked changes: " + names)
    if diff_check.returncode != 0:
        raise PreflightError("git diff --quiet failed with exit " + str(diff_check.returncode))
    untracked = _git(transcript, repo, ["ls-files", "--others", "--exclude-standard"]).stdout.decode("utf-8", errors="replace").splitlines()
    if untracked:
        shown = ", ".join(untracked[:12]) + (" ..." if len(untracked) > 12 else "")
        raise PreflightError("checkout has untracked files (stage or remove them before acceptance): " + shown)
    patch = _patch_replay(transcript, repo, upstream_tree, expected_tree)
    disk = _disk_check(out_path, repo)
    return {
        "repo": repo,
        "out": out_path,
        "plan_path": plan_path,
        "plan_rel": plan_rel,
        "plan_sha256": plan_binding["plan_sha256"],
        "plan_worktree_sha256": plan_binding["plan_worktree_sha256"],
        "plan_eol_normalized": plan_binding["plan_eol_normalized"],
        "retail": retail,
        "gates": gates,
        "order": order,
        "selected_ids": selected_ids,
        "selected": selected,
        "permissions": permissions,
        "python_exe": python_exe,
        "node_exe": node_exe,
        "cargo_exe": cargo_exe,
        "git_exe": git_exe,
        "tools": tools,
        "transcript": transcript,
        "upstream_tree": upstream_tree,
        "upstream_sha": upstream_sha,
        "expected_tree": expected_tree,
        "head": head,
        "patch": patch,
        "disk": disk,
        "untracked": untracked,
    }


def verify_repository_state(repo, upstream_sha, expected_tree, expected_head=None):
    """Re-check exact checkout/index/untracked state after gates, before report."""
    transcript = Transcript()
    errors = []
    head = None
    index_tree = None
    try:
        head = _git(transcript, repo, ["rev-parse", "--verify", "HEAD^{commit}"]).stdout.decode().strip()
        if expected_head is not None:
            if head != expected_head:
                errors.append("post-gate HEAD " + head + " does not match pre-gate HEAD " + expected_head)
        elif head != upstream_sha:
            errors.append("post-gate HEAD " + head + " does not match --upstream-sha " + upstream_sha)
        index_tree = _git(transcript, repo, ["write-tree"]).stdout.decode().strip()
        if index_tree != expected_tree:
            errors.append("post-gate index tree " + index_tree + " does not match --expected-tree " + expected_tree)
        diff_check = _git(transcript, repo, ["diff", "--quiet"], check=False)
        if diff_check.returncode == 1:
            names = _git(transcript, repo, ["diff", "--name-only"]).stdout.decode("utf-8", errors="replace").strip()
            errors.append("post-gate checkout has unstaged tracked changes: " + names)
        elif diff_check.returncode != 0:
            errors.append("post-gate git diff --quiet failed with exit " + str(diff_check.returncode))
        untracked_raw = _git(transcript, repo, ["ls-files", "--others", "--exclude-standard"]).stdout.decode("utf-8", errors="replace")
        untracked = [line for line in untracked_raw.splitlines() if line]
        if untracked:
            shown = ", ".join(untracked[:12]) + (" ..." if len(untracked) > 12 else "")
            errors.append("post-gate checkout has untracked files: " + shown)
    except PreflightError as exc:
        errors.append("post-gate repository check failed: " + str(exc))
    return {
        "passed": not errors,
        "errors": errors,
        "head": head,
        "index_tree": index_tree,
        "commands": transcript.commands,
        "output": "\n".join(transcript.lines) + "\n",
    }


UNITTEST_RECORD = re.compile(r"^([A-Za-z_][\w.]*) \(([\w.:-]+)\) \.\.\. (.+)$")
UNITTEST_RAN = re.compile(r"^Ran (\d+) tests? in [\d.]+s$")
UNITTEST_OK = re.compile(r"^OK(?: \((.*)\))?$")
TAP_ASSERT = re.compile(r"^(ok|not ok) (\d+) - (.*?)(?: # (.*))?$")
TAP_SUMMARY = re.compile(r"^# (tests|pass|fail|cancelled|skipped|todo) (\d+)$")
LIBTEST_RECORD = re.compile(r"^test (.+?) \.\.\. (ok|FAILED|ignored)(?:, .*)?$")
LIBTEST_SUMMARY = re.compile(
    r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out(?:;.*)?$")
LIBTEST_RUNNING = re.compile(r"^running (\d+) tests?$")


def parse_python_unittest(text, expected):
    expected = list(expected)
    records = []
    seen = set()
    errors = []
    ran = []
    ok_summary = []
    failed_summary = []
    for raw in text.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = raw.rstrip()
        record = UNITTEST_RECORD.fullmatch(line)
        if record:
            display, full_id, status = record.groups()
            if full_id in seen:
                errors.append("duplicate unittest record: " + full_id)
            seen.add(full_id)
            records.append({"name": full_id, "status": status.strip()})
            continue
        ran_match = UNITTEST_RAN.fullmatch(line)
        if ran_match:
            ran.append(int(ran_match.group(1)))
        if UNITTEST_OK.fullmatch(line):
            ok_summary.append(line)
        if line.startswith("FAILED ("):
            failed_summary.append(line)
    if errors:
        return {"ok": False, "error": "; ".join(errors), "records": records}
    if not records:
        return {"ok": False, "error": "no unittest terminal records observed (0 tests)", "records": []}
    if len(ran) != 1 or ran[0] != len(records):
        return {"ok": False, "error": "unittest Ran count does not match " + str(len(records)) + " records", "records": records}
    if failed_summary or not ok_summary:
        return {"ok": False, "error": "unittest did not end with a clean OK summary", "records": records}
    if any("skipped" in line for line in ok_summary):
        return {"ok": False, "error": "unittest skipped/ignored tests are not allowed", "records": records}
    non_ok = [r for r in records if r["status"] != "ok"]
    if non_ok:
        return {"ok": False, "error": "unittest non-passing records: " + ", ".join(r["name"] + "=" + r["status"] for r in non_ok), "records": records}
    observed = [r["name"] for r in records]
    missing = sorted(set(expected) - set(observed))
    unexpected = sorted(set(observed) - set(expected))
    if missing:
        return {"ok": False, "error": "missing expected unittest names: " + ", ".join(missing), "records": records}
    if unexpected:
        return {"ok": False, "error": "unexpected executed unittest names: " + ", ".join(unexpected), "records": records}
    return {"ok": True, "error": None, "records": records, "passed": len(observed),
            "failed": 0, "ignored": 0, "summary": ok_summary[0], "observed_test_names": observed}


def parse_node_tap(text, expected):
    expected = list(expected)
    assertions = []
    seen = set()
    errors = []
    summaries = {}
    plan_line = None
    tap_header = False
    for raw in text.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = raw.rstrip()
        if line == "TAP version 13":
            tap_header = True
            continue
        if line.startswith((" ", "\t")):
            continue
        match = TAP_ASSERT.fullmatch(line)
        if match:
            status, number, name, directive = match.groups()
            name = name.strip()
            if directive:
                errors.append("node TAP directive/skip not allowed: " + directive)
            if not name:
                errors.append("node TAP assertion without a name")
            if name in seen:
                errors.append("duplicate node TAP test name: " + name)
            seen.add(name)
            assertions.append({"number": int(number), "name": name,
                               "status": status, "directive": directive})
            continue
        summary = TAP_SUMMARY.fullmatch(line)
        if summary:
            summaries[summary.group(1)] = int(summary.group(2))
        if line.startswith("1.."):
            plan_line = line
    if errors:
        return {"ok": False, "error": "; ".join(errors), "records": assertions}
    if not tap_header:
        return {"ok": False, "error": "missing TAP version 13 header", "records": assertions}
    if not assertions:
        return {"ok": False, "error": "no TAP assertions observed (0 tests)", "records": assertions}
    for key in ("tests", "pass", "fail", "cancelled", "skipped", "todo"):
        if key not in summaries:
            return {"ok": False, "error": "missing TAP summary field: " + key, "records": assertions}
    total = summaries["tests"]
    if total <= 0:
        return {"ok": False, "error": "node TAP reported 0 tests", "records": assertions}
    if summaries["fail"] or summaries["cancelled"] or summaries["skipped"] or summaries["todo"]:
        return {"ok": False, "error": "node TAP reported failed/skipped/cancelled/todo tests", "records": assertions}
    if summaries["pass"] != total or len(assertions) != total:
        return {"ok": False, "error": "node TAP counts do not match assertions", "records": assertions}
    if plan_line is not None and plan_line != "1.." + str(total):
        return {"ok": False, "error": "node TAP plan line does not match test count", "records": assertions}
    non_ok = [a for a in assertions if a["status"] != "ok"]
    if non_ok:
        return {"ok": False, "error": "node TAP non-passing tests: " + ", ".join(a["name"] for a in non_ok), "records": assertions}
    observed = [a["name"] for a in assertions]
    missing = sorted(set(expected) - set(observed))
    unexpected = sorted(set(observed) - set(expected))
    if missing:
        return {"ok": False, "error": "missing expected node test names: " + ", ".join(missing), "records": assertions}
    if unexpected:
        return {"ok": False, "error": "unexpected executed node test names: " + ", ".join(unexpected), "records": assertions}
    return {"ok": True, "error": None, "records": assertions, "passed": total,
            "failed": 0, "ignored": 0, "summary": "# tests " + str(total),
            "observed_test_names": observed}


def parse_cargo_libtest(text, expected, ignored_selection=False):
    expected = list(expected)
    records = []
    seen = set()
    errors = []
    summaries = []
    running = []
    for raw in text.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = raw.rstrip()
        record = LIBTEST_RECORD.fullmatch(line)
        if record:
            name, status = record.groups()
            if name in seen:
                errors.append("duplicate libtest record: " + name)
            seen.add(name)
            records.append({"name": name, "status": status})
            continue
        summary = LIBTEST_SUMMARY.fullmatch(line)
        if summary:
            summaries.append({
                "status": summary.group(1), "passed": int(summary.group(2)),
                "failed": int(summary.group(3)), "ignored": int(summary.group(4)),
                "measured": int(summary.group(5)), "filtered": int(summary.group(6)),
            })
        run = LIBTEST_RUNNING.fullmatch(line)
        if run:
            running.append(int(run.group(1)))
    if errors:
        return {"ok": False, "error": "; ".join(errors), "records": records}
    if not records:
        return {"ok": False, "error": "no cargo libtest terminal records observed (0 tests)", "records": records}
    if not summaries:
        return {"ok": False, "error": "missing cargo libtest summary", "records": records}
    if any(s["status"] != "ok" or s["failed"] for s in summaries):
        return {"ok": False, "error": "cargo libtest reported failure", "records": records}
    total_passed = sum(s["passed"] for s in summaries)
    total_ignored = sum(s["ignored"] for s in summaries)
    if total_ignored or any(r["status"] == "ignored" for r in records):
        if ignored_selection:
            return {"ok": False, "error": "cargo --ignored selection still reported ignored tests (not executed as ok)", "records": records}
        return {"ok": False, "error": "ignored cargo tests are not allowed", "records": records}
    if total_passed != len(records) or total_passed == 0:
        return {"ok": False, "error": "cargo libtest counts do not match observed records", "records": records}
    if running and sum(running) != total_passed:
        return {"ok": False, "error": "cargo running count does not match passed count", "records": records}
    non_ok = [r for r in records if r["status"] != "ok"]
    if non_ok:
        return {"ok": False, "error": "cargo libtest non-passing records: " + ", ".join(r["name"] for r in non_ok), "records": records}
    observed = [r["name"] for r in records]
    missing = sorted(set(expected) - set(observed))
    unexpected = sorted(set(observed) - set(expected))
    if missing:
        return {"ok": False, "error": "missing expected cargo test names: " + ", ".join(missing), "records": records}
    if unexpected:
        return {"ok": False, "error": "unexpected executed cargo test names: " + ", ".join(unexpected), "records": records}
    return {"ok": True, "error": None, "records": records, "passed": total_passed,
            "failed": 0, "ignored": 0, "summary": "test result: ok. " + str(total_passed) + " passed",
            "observed_test_names": observed}


def parser_kind_for_gate(gate):
    if gate["kind"] == "python":
        return "python"
    if gate["kind"] == "node":
        return "node"
    if gate["kind"] == "cargo":
        return "cargo"
    if gate["kind"] in ("gui", "perf"):
        first = gate["command"][0]
        return {"{python}": "python", "{node}": "node", "{cargo}": "cargo"}[first]
    return None


def parse_gate_output(gate, text):
    kind = parser_kind_for_gate(gate)
    if kind == "python":
        return parse_python_unittest(text, gate["full_test_name"])
    if kind == "node":
        return parse_node_tap(text, gate["full_test_name"])
    if kind == "cargo":
        command = gate.get("command") or []
        return parse_cargo_libtest(text, gate["full_test_name"], ignored_selection="--ignored" in command)
    return {"ok": False, "error": "gate has no test-output parser"}


def resolve_command(gate, ctx):
    command = list(gate["command"])
    first = command[0]
    replacements = {
        "{python}": ctx["python_exe"],
        "{node}": ctx["node_exe"],
        "{cargo}": ctx["cargo_exe"],
    }
    exe = replacements[first]
    if not exe:
        raise OSError("tool for placeholder not available: " + first)
    return [str(exe)] + [str(token) for token in command[1:]]


def _write_log(out, gate, payload):
    path = out.joinpath(*PurePosixPath(gate["log_path"]).parts)
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(payload, str):
        payload = payload.encode("utf-8")
    path.write_bytes(payload)
    return path


def _base_result(gate, ctx):
    return {
        "id": gate["id"],
        "title": gate["title"],
        "phase": gate["phase"],
        "kind": gate["kind"],
        "implemented": gate["implemented"],
        "run_status": gate["run_status"],
        "full_test_name": list(gate["full_test_name"]),
        "crate": gate["crate"],
        "features": list(gate["features"]),
        "fixture": gate["fixture"],
        "expected": gate["expected"],
        "negative": gate["negative"],
        "entry": gate["entry"],
        "log_path": gate["log_path"],
        "required": gate["required"],
        "depends_on": list(gate["depends_on"]),
        "requires": list(gate["requires"]),
        "outcome": None,
        "error": None,
        "reason": None,
        "command": None,
        "cwd": str(ctx["repo"]),
        "exit_code": None,
        "started_at": None,
        "finished_at": None,
        "duration_ms": None,
        "tool_versions": dict(ctx["tools"]),
        "log_sha256": None,
        "log_bytes": None,
        "parser": None,
    }


def _finish_logged_result(result, out, gate, payload, started, finished, duration_ms):
    path = _write_log(out, gate, payload)
    data = path.read_bytes()
    result["log_sha256"] = sha256_bytes(data)
    result["log_bytes"] = len(data)
    result["started_at"] = started
    result["finished_at"] = finished
    result["duration_ms"] = duration_ms
    return path


def _not_run_result(gate, ctx, out, reason, outcome="not_run"):
    result = _base_result(gate, ctx)
    started = now_utc()
    t0 = time.perf_counter()
    result["outcome"] = outcome
    result["reason"] = reason
    result["error"] = None if outcome == "not_run" else reason
    finished = now_utc()
    prefix = "NOT_RUN: " if outcome == "not_run" else "SKIPPED: "
    try:
        _finish_logged_result(result, out, gate, prefix + reason + "\n",
                              started, finished, int((time.perf_counter() - t0) * 1000))
    except OSError as exc:
        result["outcome"] = "failed"
        result["error"] = "cannot write gate log: " + str(exc)
    return result


def _check_r1e_baseline(repo):
    path = repo / "tools" / "spatial_federation" / "r1e_rust_baseline.json"
    data = json.loads(path.read_text(encoding="utf-8"))
    if data.get("schema") != 1:
        raise ValueError("r1e baseline schema must be 1")
    passed = data.get("passed")
    ignored = data.get("ignored")
    if not isinstance(passed, list) or not isinstance(ignored, list):
        raise ValueError("r1e baseline passed/ignored must be lists")
    if len(passed) != 100 or len(ignored) != 1:
        raise ValueError("r1e baseline must contain 100 passed and 1 ignored full names")
    names = passed + ignored
    if any(not isinstance(name, str) or not name.strip() for name in names):
        raise ValueError("r1e baseline names must be nonempty strings")
    if len(set(names)) != len(names):
        raise ValueError("r1e baseline contains duplicate names")
    if not isinstance(data.get("rename_map", {}), dict):
        raise ValueError("r1e baseline rename_map must be an object")
    return "r1e baseline valid: 100 passed, 1 ignored, sha256=" + file_digest(path) + "\n"


def _execute_static_gate(gate, ctx, out, preflight):
    result = _base_result(gate, ctx)
    started = now_utc()
    t0 = time.perf_counter()
    check = gate["check"]
    try:
        if check == "repo-preflight":
            payload = preflight["transcript_text"]
            result["outcome"] = "passed"
        elif check == "r1e-baseline":
            payload = _check_r1e_baseline(ctx["repo"])
            result["outcome"] = "passed"
        else:
            raise ValueError("unknown static check: " + check)
    except (OSError, ValueError, KeyError) as exc:
        payload = "FAILED: " + check + ": " + str(exc) + "\n"
        result["outcome"] = "failed"
        result["error"] = check + ": " + str(exc)
    finished = now_utc()
    result["check"] = check
    result["commands"] = preflight["transcript"].commands if check == "repo-preflight" else []
    try:
        _finish_logged_result(result, out, gate, payload, started, finished,
                              int((time.perf_counter() - t0) * 1000))
    except OSError as exc:
        result["outcome"] = "failed"
        result["error"] = "cannot write gate log: " + str(exc)
    return result


def _execute_patch_gate(gate, ctx, out, preflight):
    result = _base_result(gate, ctx)
    started = now_utc()
    t0 = time.perf_counter()
    payload = preflight["patch_transcript_text"]
    result["outcome"] = "passed"
    result["check"] = gate["check"]
    result["commands"] = preflight["patch_transcript"].commands
    result["patch"] = preflight["patch"]
    finished = now_utc()
    try:
        _finish_logged_result(result, out, gate, payload, started, finished,
                              int((time.perf_counter() - t0) * 1000))
    except OSError as exc:
        result["outcome"] = "failed"
        result["error"] = "cannot write gate log: " + str(exc)
    return result


def _gate_env(ctx, gate):
    env = console_io.utf8_child_env()
    env.pop("RUST_TEST_NOCAPTURE", None)
    if "retail" in gate["requires"] and ctx["retail"] is not None:
        env["RA2_DIR"] = str(ctx["retail"])
        env["VERA20K_REQUIRE_RETAIL_ASSETS"] = "1"
    return env


def _execute_command_gate(gate, ctx, out):
    result = _base_result(gate, ctx)
    kind = gate["kind"]
    for capability in ("cargo", "gui", "perf"):
        if (KIND_PERMISSION.get(kind) == capability or capability in gate["requires"]) \
                and not ctx["permissions"][capability]:
            return _not_run_result(
                gate, ctx, out,
                capability + " execution not authorized; pass --allow-" + capability +
                " only after explicit user approval")
    if "retail" in gate["requires"] and ctx["retail"] is None:
        return _not_run_result(
            gate, ctx, out,
            "retail assets not provided; pass --retail-dir pointing to a legal local installation")
    try:
        argv = resolve_command(gate, ctx)
    except OSError as exc:
        result["outcome"] = "failed"
        result["error"] = str(exc)
        try:
            _finish_logged_result(result, out, gate, "FAILED: " + str(exc) + "\n",
                                  now_utc(), now_utc(), 0)
        except OSError:
            pass
        return result
    result["command"] = argv
    env = _gate_env(ctx, gate)
    log_path = out.joinpath(*PurePosixPath(gate["log_path"]).parts)
    log_path.parent.mkdir(parents=True, exist_ok=True)
    started = now_utc()
    t0 = time.perf_counter()
    try:
        with open(log_path, "wb") as stream:
            proc = POPEN(argv, cwd=str(ctx["repo"]), env=env,
                         stdout=stream, stderr=subprocess.STDOUT)
            returncode = proc.wait()
    except OSError as exc:
        finished = now_utc()
        result["outcome"] = "failed"
        result["error"] = "cannot launch or wait for gate command: " + str(exc)
        result["exit_code"] = None
        try:
            with open(log_path, "ab") as stream:
                stream.write(("\nFAILED TO LAUNCH: " + str(exc) + "\n").encode("utf-8"))
            data = log_path.read_bytes()
            result["log_sha256"] = sha256_bytes(data)
            result["log_bytes"] = len(data)
        except OSError:
            pass
        result["started_at"] = started
        result["finished_at"] = finished
        result["duration_ms"] = int((time.perf_counter() - t0) * 1000)
        return result
    finished = now_utc()
    duration_ms = int((time.perf_counter() - t0) * 1000)
    result["exit_code"] = returncode
    result["started_at"] = started
    result["finished_at"] = finished
    result["duration_ms"] = duration_ms
    try:
        data = log_path.read_bytes()
        digest = sha256_bytes(data)
        result["log_sha256"] = digest
        result["log_bytes"] = len(data)
        text = data.decode("utf-8", errors="replace")
        parsed = parse_gate_output(gate, text)
        result["parser"] = {
            "ok": parsed.get("ok"),
            "error": parsed.get("error"),
            "expected_test_names": list(gate["full_test_name"]),
            "observed_test_names": parsed.get("observed_test_names", []),
            "passed": parsed.get("passed", 0),
            "failed": parsed.get("failed", 0),
            "ignored": parsed.get("ignored", 0),
            "summary": parsed.get("summary"),
        }
        after = log_path.read_bytes()
        if sha256_bytes(after) != digest or len(after) != len(data):
            result["outcome"] = "failed"
            result["error"] = "retained log tamper detected immediately after execution"
        elif returncode != 0:
            result["outcome"] = "failed"
            result["error"] = "gate exited with code " + str(returncode)
            if parsed.get("error"):
                result["error"] += ": " + str(parsed.get("error"))
        elif not parsed.get("ok"):
            result["outcome"] = "failed"
            result["error"] = str(parsed.get("error") or "gate output verification failed")
        else:
            result["outcome"] = "passed"
    except OSError as exc:
        result["outcome"] = "failed"
        result["error"] = "cannot read/verify gate log: " + str(exc)
    return result


def run_gate(gate, ctx, out, preflight):
    result = _base_result(gate, ctx)
    if gate["kind"] == "static":
        return _execute_static_gate(gate, ctx, out, preflight)
    if gate["kind"] == "patch-rebuild":
        return _execute_patch_gate(gate, ctx, out, preflight)
    return _execute_command_gate(gate, ctx, out)


def verify_retained_logs(out, results):
    errors = []
    for result in results:
        relative = result["log_path"]
        path = out.joinpath(*PurePosixPath(relative).parts)
        expected_sha = result.get("log_sha256")
        expected_bytes = result.get("log_bytes")
        if expected_sha is None:
            message = "retained log digest missing: " + result["id"]
            result["outcome"] = "failed"
            result["error"] = message
            errors.append(message)
            continue
        if not path.is_file():
            message = "retained log missing or not a file: " + result["id"]
            result["outcome"] = "failed"
            result["error"] = message
            errors.append(message)
            continue
        try:
            data = path.read_bytes()
        except OSError as exc:
            message = "cannot read retained log " + result["id"] + ": " + str(exc)
            result["outcome"] = "failed"
            result["error"] = message
            errors.append(message)
            continue
        actual = sha256_bytes(data)
        if actual != expected_sha or len(data) != expected_bytes:
            message = ("retained log tamper detected for " + result["id"] +
                       ": sha256 " + actual + " != " + expected_sha)
            result["outcome"] = "failed"
            result["error"] = message
            errors.append(message)
    return errors


def _effective_outcome(result):
    outcome = result["outcome"]
    if outcome == "passed" and not result.get("implemented", True):
        return "blocked"
    return outcome


def summarize(results):
    counts = {"total": len(results), "passed": 0, "failed": 0,
              "not_run": 0, "skipped": 0, "blocked": 0, "required": 0,
              "required_passed": 0, "required_not_run": 0, "required_skipped": 0,
              "required_blocked": 0}
    for result in results:
        outcome = _effective_outcome(result)
        counts[outcome] = counts.get(outcome, 0) + 1
        if result["required"]:
            counts["required"] += 1
            counts["required_" + outcome] = counts.get("required_" + outcome, 0) + 1
    required = [r for r in results if r["required"]]
    if any(_effective_outcome(r) == "failed" for r in results):
        status, code = "FAILED", EXIT_FAILED
    elif not required:
        status, code = "BLOCKED", EXIT_BLOCKED
    elif all(_effective_outcome(r) == "passed" for r in required):
        status, code = "PASS", EXIT_PASS
    elif any(_effective_outcome(r) == "passed" for r in required):
        status, code = "PARTIAL", EXIT_PARTIAL
    else:
        status, code = "BLOCKED", EXIT_BLOCKED
    return status, code, counts


def _write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def run(args):
    phase = args.phase
    if phase not in PHASES and phase != "all":
        raise PreflightError("invalid phase: " + str(phase))
    repo = Path(args.repo).resolve()
    preflight = perform_preflight(args, phase)
    out = preflight["out"]
    try:
        out.mkdir(parents=True, exist_ok=False)
        (out / "logs").mkdir()
    except OSError as exc:
        raise PreflightError("cannot create fresh output directory " + str(out) + ": " + str(exc)) from exc

    transcript = preflight["transcript"]
    transcript_text = "\n".join(transcript.lines) + "\n"
    preflight["transcript_text"] = transcript_text
    try:
        (out / "preflight.log").write_text(transcript_text, encoding="utf-8", newline="\n")
    except OSError as exc:
        raise PreflightError("cannot write preflight log: " + str(exc)) from exc
    # Build a patch-only transcript for the patch-rebuild gate log.
    patch_transcript = Transcript()
    for command in transcript.commands:
        argv = command["command"]
        if any(token in argv for token in ("diff", "read-tree", "apply", "write-tree")):
            patch_transcript.commands.append(command)
            patch_transcript.lines.extend([
                "$ " + subprocess.list2cmdline(argv),
                "cwd: " + command["cwd"],
                "exit: " + str(command["exit_code"]) + "  start: " + command["started_at"] +
                "  end: " + command["finished_at"] + "  duration_ms: " + str(command["duration_ms"]),
                "",
            ])
    preflight["patch_transcript"] = patch_transcript
    preflight["patch_transcript_text"] = (
        "PATCH REPLAY VERIFIED\n"
        "upstream_tree=" + preflight["upstream_tree"] + "\n"
        "expected_tree=" + preflight["expected_tree"] + "\n"
        "forward_diff_sha256=" + preflight["patch"]["forward_diff_sha256"] + "\n"
        "reverse_diff_sha256=" + preflight["patch"]["reverse_diff_sha256"] + "\n\n" +
        "\n".join(patch_transcript.lines) + "\n")
    preflight_record = {
        "passed": True,
        "repo": str(repo),
        "plan_path": str(preflight["plan_path"]),
        "plan_rel": preflight["plan_rel"],
        "plan_sha256": preflight["plan_sha256"],
        "plan_worktree_sha256": preflight["plan_worktree_sha256"],
        "plan_eol_normalized": preflight["plan_eol_normalized"],
        "out": str(out),
        "phase": phase,
        "expected_tree": preflight["expected_tree"],
        "upstream_sha": preflight["upstream_sha"],
        "head": preflight["head"],
        "upstream_tree": preflight["upstream_tree"],
        "index_tree": preflight["expected_tree"],
        "retail_dir": str(preflight["retail"]) if preflight["retail"] else None,
        "permissions": preflight["permissions"],
        "tool_versions": preflight["tools"],
        "disk": preflight["disk"],
        "patch": preflight["patch"],
        "untracked_files": preflight["untracked"],
        "commands": transcript.commands,
    }
    try:
        _write_json(out / "preflight.json", preflight_record)
    except OSError as exc:
        raise PreflightError("cannot write preflight.json: " + str(exc)) from exc

    results = []
    by_id = {}
    selected_ids = preflight["selected_ids"]
    for gate in preflight["order"]:
        if gate["id"] not in selected_ids:
            continue
        failed_deps = [dep for dep in gate["depends_on"]
                       if dep not in by_id or by_id[dep]["outcome"] != "passed"]
        if failed_deps:
            gate_result = _not_run_result(
                gate, preflight, out,
                "dependency did not pass: " + ", ".join(failed_deps), outcome="skipped")
        elif gate["run_status"] == "not_run":
            gate_result = _not_run_result(gate, preflight, out, gate["not_run_reason"])
        else:
            gate_result = run_gate(gate, preflight, out, preflight)
        results.append(gate_result)
        by_id[gate["id"]] = gate_result

    verify_retained_logs(out, results)
    postflight = verify_repository_state(repo, preflight["upstream_sha"], preflight["expected_tree"], preflight["head"])
    try:
        (out / "postflight.log").write_text(postflight["output"], encoding="utf-8", newline="\n")
        _write_json(out / "postflight.json", {
            "passed": postflight["passed"],
            "errors": postflight["errors"],
            "head": postflight["head"],
            "index_tree": postflight["index_tree"],
            "commands": postflight["commands"],
        })
    except OSError as exc:
        postflight["passed"] = False
        postflight["errors"].append("cannot write postflight evidence: " + str(exc))
    for result in results:
        meta_path = out.joinpath(*PurePosixPath(result["log_path"]).parts).with_suffix(".meta.json")
        try:
            _write_json(meta_path, result)
        except OSError as exc:
            result["outcome"] = "failed"
            result["error"] = "cannot write gate metadata: " + str(exc)
    # Final log re-verification runs after metadata writes and immediately
    # before the report; a post-gate mutation or log change must fail closed.
    verify_retained_logs(out, results)
    status, exit_code, counts = summarize(results)
    if not postflight["passed"]:
        status, exit_code = "FAILED", EXIT_FAILED
    started = datetime.fromtimestamp(
        min(datetime.fromisoformat(r["started_at"].replace("Z", "+00:00")).timestamp()
            for r in results if r.get("started_at")), tz=timezone.utc
    ).isoformat(timespec="milliseconds").replace("+00:00", "Z") if results else now_utc()
    finished = now_utc()
    report = {
        "schema": SCHEMA,
        "tool": "tools/spatial_federation/accept_all.py",
        "status": status,
        "exit_code": exit_code,
        "phase": phase,
        "repo": str(repo),
        "out": str(out),
        "expected_tree": preflight["expected_tree"],
        "upstream_sha": preflight["upstream_sha"],
        "upstream_tree": preflight["upstream_tree"],
        "retail_dir": str(preflight["retail"]) if preflight["retail"] else None,
        "permissions": preflight["permissions"],
        "tool_versions": preflight["tools"],
        "started_at": started,
        "finished_at": finished,
        "preflight": str((out / "preflight.json").name),
        "plan_rel": preflight["plan_rel"],
        "plan_sha256": preflight["plan_sha256"],
        "plan_worktree_sha256": preflight["plan_worktree_sha256"],
        "plan_eol_normalized": preflight["plan_eol_normalized"],
        "postflight": {
            "passed": postflight["passed"],
            "errors": postflight["errors"],
            "head": postflight["head"],
            "index_tree": postflight["index_tree"],
            "evidence": ["postflight.json", "postflight.log"],
        },
        "summary": counts,
        "gates": results,
    }
    try:
        _write_json(out / "report.json", report)
    except OSError as exc:
        console_io.safe_print("BLOCKED: cannot write report.json: " + str(exc), file=sys.stderr)
        return EXIT_BLOCKED
    console_io.safe_print(status + " | passed=" + str(counts["passed"]) +
                          " failed=" + str(counts["failed"]) +
                          " not_run=" + str(counts["not_run"]) +
                          " skipped=" + str(counts["skipped"]) +
                          " required=" + str(counts["required"]))
    console_io.safe_print("Report: " + str(out / "report.json"))
    return exit_code


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--expected-tree", required=True)
    parser.add_argument("--upstream-sha", required=True)
    parser.add_argument("--phase", choices=PHASES + ("all",), default="baseline")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--retail-dir", type=Path)
    parser.add_argument("--allow-gui", action="store_true")
    parser.add_argument("--allow-perf", action="store_true")
    parser.add_argument("--allow-cargo", action="store_true",
                        help="Explicit user authorization for ready cargo gates only; never implied by other flags")
    parser.add_argument("--plan", type=Path,
                        help="Override acceptance_plan.json (defaults to <repo>/tools/spatial_federation/acceptance_plan.json)")
    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return run(args)
    except (PlanError, PreflightError) as exc:
        console_io.safe_print("BLOCKED: " + str(exc), file=sys.stderr)
        return EXIT_BLOCKED
    except OSError as exc:
        console_io.safe_print("FAILED: " + str(exc), file=sys.stderr)
        return EXIT_FAILED


if __name__ == "__main__":
    raise SystemExit(main())
