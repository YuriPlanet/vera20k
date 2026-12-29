#!/usr/bin/env python3
"""Launch the actual VERA20K desktop executable with spatial compute opt-in.

No alternate renderer, HTTP attachment, synthetic input, config edit, or
build guessing. The preserved executable path must come from cargo_run.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from datetime import datetime, timezone


def sha256(path: Path) -> str:
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def file_hash_or_none(path: Path) -> str | None:
    return sha256(path) if path.is_file() else None


def child_environment(parent: dict[str, str], game_dir: Path,
                      mode: str, tile: int,
                      settings_dir: Path | None = None,
                      storage: str = "dense", cohorts: str = "fixed") -> dict[str, str]:
    if mode not in {"ordinary", "serial", "parallel"} or not 8 <= tile <= 512:
        raise ValueError("invalid spatial mode or tile size")
    if storage not in {"dense", "regional", "migrating", "regional-world"} or (storage != "dense" and mode == "ordinary"):
        raise ValueError("regional storage requires serial or parallel compute mode")
    if cohorts not in {"fixed", "observed"} or (cohorts == "observed" and storage != "regional-world"):
        raise ValueError("observed cohorts require regional-world storage")
    env = {
        key: value for key, value in parent.items()
        if not key.upper().startswith(("RA2_", "VERA20K_SPATIAL_"))
    }
    # Launch-only overrides; do not edit VERA.INI.
    env["RA2_DIR"] = str(game_dir)
    env["VERA20K_GAME_DIR"] = str(game_dir)
    env["VERA20K_SPATIAL_COMPUTE"] = mode
    env["VERA20K_SPATIAL_TILE"] = str(tile)
    env["VERA20K_SPATIAL_STORAGE"] = storage
    env["VERA20K_SPATIAL_COHORTS"] = cohorts
    if settings_dir is not None:
        env["VERA20K_SETTINGS_DIR"] = str(settings_dir)
    return env


def native_log_summary(text: str) -> dict:
    phases: dict[str, dict] = {}
    for line in text.splitlines():
        if "spatial_compute phase=" not in line:
            continue
        fields = dict(re.findall(r"([A-Za-z_]+)=([^\s]+)", line))
        if fields.get("authority") != "single_world":
            continue
        phase = fields.get("phase")
        if phase not in {"Movement", "Combat", "Projectile"}:
            continue
        try:
            threads = int(fields["threads"])
            regions = int(fields["regions"])
            candidates = int(fields["candidates"])
        except (KeyError, ValueError):
            continue
        if min(threads, regions, candidates) < 0:
            continue
        row = phases.setdefault(phase, {
            "log_samples": 0, "max_regions": 0, "max_threads": 0,
            "cross_region_wall_overlap_samples": 0, "modes": [],
            "grouped_job_samples": 0, "max_coalesced_jobs": 0,
        })
        row["log_samples"] += 1
        row["max_regions"] = max(row["max_regions"], regions)
        row["max_threads"] = max(row["max_threads"], threads)
        row["cross_region_wall_overlap_samples"] += (
            fields.get("cross_region_overlap") == "true")
        try:
            jobs, groups, coalesced = (int(fields[k]) for k in ("jobs","scheduled_groups","coalesced_jobs"))
        except (KeyError, ValueError):
            pass
        else:
            if 0 < groups < jobs and coalesced == jobs - groups:
                row["grouped_job_samples"] += 1
                row["max_coalesced_jobs"] = max(row["max_coalesced_jobs"],coalesced)
        mode = fields.get("mode")
        if mode and mode not in row["modes"]:
            row["modes"].append(mode)
    return phases


def native_storage_summary(text: str) -> dict:
    """Separate actual physical writes from the read-only planner evidence."""
    result = {"installed_modes": [], "max_install_regions": 0,
              "pose": {}, "motion": {}}
    for line in text.splitlines():
        fields = dict(re.findall(r"([A-Za-z_]+)=([^\s]+)", line))
        if "spatial_storage_installed " in line:
            if (fields.get("authoritative_cold_and_hot") != "true"
                    or fields.get("global_slot_abi") != "true"):
                continue
            try:
                regions, actors = int(fields["regions"]), int(fields["actors"])
            except (KeyError, ValueError):
                continue
            mode = fields.get("mode")
            if mode not in {"serial", "parallel"} or min(regions, actors) < 0:
                continue
            if mode not in result["installed_modes"]:
                result["installed_modes"].append(mode)
            result["max_install_regions"] = max(result["max_install_regions"], regions)
        for phase in ("pose", "motion"):
            if ("spatial_regional_" + phase + " ") not in line:
                continue
            if fields.get("physical_columns") != "true":
                continue
            try:
                writes, regions, threads = (int(fields[k]) for k in
                    ("writes", "regions", "threads"))
            except (KeyError, ValueError):
                continue
            mode = fields.get("mode")
            if mode not in {"serial", "parallel"} or min(writes, regions, threads) <= 0:
                continue
            row = result[phase].setdefault(mode, {
                "samples": 0, "max_cumulative_writes": 0, "max_regions": 0,
                "max_threads": 0, "overlap_samples": 0})
            row["samples"] += 1
            row["max_cumulative_writes"] = max(row["max_cumulative_writes"], writes)
            row["max_regions"] = max(row["max_regions"], regions)
            row["max_threads"] = max(row["max_threads"], threads)
            row["overlap_samples"] += fields.get("cross_region_overlap") == "true"
    return result


def native_transfer_summary(text: str) -> dict:
    """Actual committed-boundary relocation and native HP receiver records.
    Neither a plan nor a worker count can certify relocation or damage."""
    result = {"transfer_samples": 0, "max_cumulative_moved": 0,
              "receiver_samples": 0, "max_cross_owner_hp_losses": 0,
              "max_cross_owner_projectile_hp_losses": 0}
    for line in text.splitlines():
        fields = dict(re.findall(r"([A-Za-z_]+)=([^\s]+)", line))
        if ("spatial_regional_transfer " in line
                and fields.get("frame_boundary") == "true"
                and fields.get("actual_rows") == "true"):
            try:
                moved, batches, epoch = (int(fields[k]) for k in ("moved","batches","epoch"))
            except (KeyError, ValueError):
                continue
            if min(moved,batches,epoch)<=0:
                continue
            result["transfer_samples"] += 1
            result["max_cumulative_moved"] = max(result["max_cumulative_moved"],moved)
        if ("spatial_regional_receiver " in line
                and fields.get("native_object_health") == "true"):
            try:
                losses, projectile_losses = (int(fields[k]) for k in ("hp_losses","projectile_hp_losses"))
                commits = int(fields["cross_owner_commits"])
            except (KeyError, ValueError):
                continue
            if not 0<=projectile_losses<=losses<=commits or commits<=0:
                continue
            result["receiver_samples"] += 1
            result["max_cross_owner_hp_losses"] = max(result["max_cross_owner_hp_losses"],losses)
            result["max_cross_owner_projectile_hp_losses"] = max(
                result["max_cross_owner_projectile_hp_losses"],projectile_losses)
    return result


def native_world_summary(text: str) -> dict:
    result={"installed_modes": [], "bullet_transfer_samples": 0,
            "max_bullet_transfers": 0, "pure_flight_samples": 0,
            "max_pure_writes": 0, "max_pure_regions": 0,
            "max_pure_threads": 0, "pure_overlap_samples": 0,
            "dependency_samples": 0, "side_columns_install_samples": 0,
            "ordered_scope_samples": 0,
            "navigation_install_samples": 0, "navigation_physical_samples": 0,
            "max_navigation_plane_writes": 0, "max_navigation_regions": 0,
            "max_navigation_threads": 0, "max_navigation_grouped_jobs": 0,
            "navigation_overlap_samples": 0, "reference_expiry_samples": 0,
            "terrain_install_samples": 0, "terrain_physical_samples": 0,
            "max_terrain_writes": 0, "max_terrain_regions": 0,
            "max_terrain_threads": 0, "max_terrain_grouped_jobs": 0,
            "terrain_overlap_samples": 0,
            "neighbor_topology_install_samples": 0, "max_neighbor_tiles": 0, "max_hierarchy_levels": 0,
            "max_reference_expiry_holders": 0, "max_reference_expiry_regions": 0,
            "max_reference_expiry_threads": 0, "reference_expiry_overlap_samples": 0}
    for line in text.splitlines():
        fields=dict(re.findall(r"([A-Za-z_]+)=([^\s]+)",line))
        if "spatial_world_columns_installed " in line and fields.get("actual_rows")=="true":
            mode=fields.get("mode")
            if mode in {"serial","parallel"} and fields.get("bullets")=="true" and all(
                fields.get(k,"").startswith("Some(") for k in ("cells","raw","hidden","air")
            ) and mode not in result["installed_modes"]:
                result["installed_modes"].append(mode)
        if "spatial_bullet_transfer " in line and fields.get("actual_rows")=="true" and fields.get("frame_boundary")=="true":
            try: moved,total=int(fields["moved"]),int(fields["cumulative"])
            except (KeyError,ValueError): continue
            if 0<moved<=total:
                result["bullet_transfer_samples"]+=1
                result["max_bullet_transfers"]=max(result["max_bullet_transfers"],total)
        if "spatial_owned_bullet_flight " in line and fields.get("actual_rows")=="true":
            try: writes,regions,threads=(int(fields[k]) for k in ("writes","regions","threads"))
            except (KeyError,ValueError): continue
            if min(writes,regions,threads)>0:
                result["pure_flight_samples"]+=1
                result["max_pure_writes"]=max(result["max_pure_writes"],writes)
                result["max_pure_regions"]=max(result["max_pure_regions"],regions)
                result["max_pure_threads"]=max(result["max_pure_threads"],threads)
                result["pure_overlap_samples"]+=fields.get("overlap")=="true"
        if "spatial_native_side_columns_installed " in line and fields.get("actual_rows")=="true":
            if fields.get("authority")=="ordered_coordinator" and re.search(
                r"managers=\[Some\(\(\d+, \d+, \d+, \d+\)\), Some\(\(\d+, \d+, \d+, \d+\)\), Some\(\(\d+, \d+, \d+, \d+\)\)\] reservations=Some\(\(\d+, \d+\)\)",line):
                result["side_columns_install_samples"]+=1
        if fields.get("actual_rows")=="true":
            if ("spatial_regional_navigation_installed " in line
                    and fields.get("global_zone_graph_ordered")=="true"
                    and re.search(r"path=Some\(\(\d+, \d+\)\) retained_zone=Some\(\(\d+, \d+\)\)",line)):
                result["navigation_install_samples"]+=1
            if ("spatial_regional_navigation_rows " in line
                    and fields.get("global_zone_graph_ordered")=="true"):
                try:
                    writes,regions,threads,grouped=(int(fields[k]) for k in
                        ("physical_writes","regions","threads","coalesced_jobs"))
                except (KeyError,ValueError):
                    pass
                else:
                    if min(writes,regions,threads)>0 and grouped>=0:
                        result["navigation_physical_samples"]+=1
                        for key,value in (("max_navigation_plane_writes",writes),("max_navigation_regions",regions),
                                          ("max_navigation_threads",threads),("max_navigation_grouped_jobs",grouped)):
                            result[key]=max(result[key],value)
                        result["navigation_overlap_samples"]+=fields.get("overlap")=="true"
            if ("spatial_regional_terrain_installed " in line
                    and fields.get("global_bridge_ordered") == "true"
                    and re.search(r"terrain=Some\(\(\d+, \d+, \d+\)\) overlay=Some\(\(\d+, \d+, \d+\)\) bridge_flags=Some\(\(\d+, \d+, \d+\)\)", line)):
                result["terrain_install_samples"] += 1
            if ("spatial_regional_neighbor_topology_installed " in line
                    and fields.get("topology_coordinator") == "true"
                    and fields.get("independent_frame_eligible") == "false"):
                try:
                    neighbor, levels = (int(fields[k]) for k in ("neighbor_tiles", "hierarchy_levels"))
                except (KeyError, ValueError):
                    pass
                else:
                    if neighbor >= 0 and levels in (0, 3) and (neighbor or levels):
                        result["neighbor_topology_install_samples"] += 1
                        result["max_neighbor_tiles"] = max(result["max_neighbor_tiles"], neighbor)
                        result["max_hierarchy_levels"] = max(result["max_hierarchy_levels"], levels)
            if ("spatial_regional_terrain_rows " in line
                    and fields.get("global_bridge_ordered") == "true"):
                try:
                    writes, regions, threads, groups, coalesced = (int(fields[k]) for k in
                        ("physical_writes", "regions", "threads", "scheduled_groups", "coalesced_jobs"))
                except (KeyError, ValueError):
                    pass
                else:
                    if 0 < threads <= groups <= regions <= writes and groups + coalesced == regions:
                        result["terrain_physical_samples"] += 1
                        for key, value in (("max_terrain_writes", writes), ("max_terrain_regions", regions),
                                           ("max_terrain_threads", threads), ("max_terrain_grouped_jobs", coalesced)):
                            result[key] = max(result[key], value)
                        result["terrain_overlap_samples"] += fields.get("overlap") == "true" and threads > 1
            if "spatial_regional_reference_expiry " in line:
                try:
                    holders,regions,threads,phases=(int(fields[k]) for k in
                        ("holders","regions","threads","phases"))
                except (KeyError,ValueError):
                    pass
                else:
                    if min(holders,regions,threads,phases)>0 and regions<=holders:
                        result["reference_expiry_samples"]+=1
                        for key,value in (("max_reference_expiry_holders",holders),("max_reference_expiry_regions",regions),
                                          ("max_reference_expiry_threads",threads)):
                            result[key]=max(result[key],value)
                        result["reference_expiry_overlap_samples"]+=fields.get("overlap")=="true"
        if "spatial_native_dependency_observation " in line and fields.get("closure_complete")=="false":
            result["dependency_samples"]+=1
            if fields.get("independent_frame_eligible")=="false" and fields.get("authority")=="ordered_coordinator":
                result["ordered_scope_samples"]+=1
    return result


def native_cohort_summary(text: str) -> dict:
    """Observation and actual physical dispatch are separate evidence."""
    result = {"assignment_samples": 0, "max_linked_chunks": 0,
              "max_topology_publications": 0, "max_expired_edges": 0,
              "physical_grouped_samples": 0, "max_grouped_batches": 0,
              "max_cumulative_coalesced_jobs": 0}
    for line in text.splitlines():
        fields = dict(re.findall(r"([A-Za-z_]+)=([^\s]+)", line))
        if fields.get("independent_frame_eligible") != "false":
            continue
        if "spatial_observed_cohort_assignment " in line and fields.get("phase_jobs_only") == "true":
            try:
                chunks, topology, expired = (int(fields[k]) for k in
                    ("linked_chunks","topology_publications","expired_edges"))
            except (KeyError, ValueError):
                continue
            if min(chunks,topology,expired) >= 0:
                result["assignment_samples"] += 1
                result["max_linked_chunks"] = max(result["max_linked_chunks"],chunks)
                result["max_topology_publications"] = max(result["max_topology_publications"],topology)
                result["max_expired_edges"] = max(result["max_expired_edges"],expired)
        if "spatial_observed_cohort_physical " in line and fields.get("actual_rows") == "true":
            try:
                batches, grouped, coalesced, jobs, groups = (int(fields[k]) for k in
                    ("batches","grouped_batches","coalesced_jobs","jobs","scheduled_groups"))
            except (KeyError, ValueError):
                continue
            if 0 < grouped <= batches and 0 < groups < jobs and coalesced >= jobs-groups:
                result["physical_grouped_samples"] += 1
                result["max_grouped_batches"] = max(result["max_grouped_batches"],grouped)
                result["max_cumulative_coalesced_jobs"] = max(result["max_cumulative_coalesced_jobs"],coalesced)
    return result


def git_text(worktree: Path, *args: str) -> str:
    return subprocess.check_output(
        ["git", "-C", str(worktree), *args], text=True, timeout=20,
    ).strip()


def write_manifest(path: Path, data: dict) -> None:
    # Atomic replacement of our own evidence manifest, never of game config.
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n",
                   encoding="utf-8")
    tmp.replace(path)


def native_logs(worktree: Path) -> dict[str, tuple[int, int]]:
    directory = worktree / "logs"
    result = {}
    for p in directory.glob("ra2*.log*"):
        if p.is_file():
            st = p.stat()
            result[p.name] = (st.st_mtime_ns, st.st_size)
    return result


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--exe", required=True, type=Path)
    ap.add_argument("--worktree", required=True, type=Path)
    ap.add_argument("--game-dir", required=True, type=Path)
    ap.add_argument("--source-profile", type=Path,
                    help="existing profile to copy; default is inherited profile or worktree")
    ap.add_argument("--evidence-dir", required=True, type=Path,
                    help="new directory; refuses to overwrite existing evidence")
    ap.add_argument("--mode", choices=("ordinary", "serial", "parallel"),
                    default="parallel")
    ap.add_argument("--tile", type=int, default=64)
    ap.add_argument("--storage", choices=("dense","regional","migrating","regional-world"), default="dense",
                    help="dense, sticky regional, migrating, or regional-world physical cells and bullets")
    ap.add_argument("--cohorts", choices=("fixed","observed"), default="fixed",
                    help="observed dependency grouping of already-closed jobs; requires regional-world")
    ap.add_argument("--dry-run", action="store_true",
                    help="probe executable and write manifest, but do not open game")
    args = ap.parse_args(argv)
    if not 8 <= args.tile <= 512:
        ap.error("--tile must be 8..512")
    if args.storage != "dense" and args.mode == "ordinary":
        ap.error("regional storage requires serial or parallel compute")
    if args.cohorts == "observed" and args.storage != "regional-world":
        ap.error("observed cohorts require --storage regional-world")
    exe, worktree, game_dir = (v.resolve() for v in
                               (args.exe, args.worktree, args.game_dir))
    source_profile = (args.source_profile or
                      Path(os.environ.get("VERA20K_SETTINGS_DIR", str(worktree))))
    if not source_profile.is_absolute():
        source_profile = worktree / source_profile
    source_profile = source_profile.resolve()
    evidence = args.evidence_dir.resolve()
    if not exe.is_file() or not worktree.is_dir() or not game_dir.is_dir():
        ap.error("exe, worktree or game directory does not exist")
    if not source_profile.is_dir():
        ap.error("--source-profile must already exist")
    files = {p.name.lower() for p in game_dir.iterdir() if p.is_file()}
    if not {"ra2.mix", "ra2md.mix"} <= files:
        ap.error("retail directory must contain ra2.mix and ra2md.mix")
    if not (worktree / "Cargo.toml").is_file():
        ap.error("--worktree must be the VERA20K checkout")
    evidence.mkdir(parents=True, exist_ok=False)
    # The engine normally persists last-used Skirmish choices. Give this
    # run its own disposable profile, so the user's existing config and
    # untracked SkirmishSetups.ini need not be touched. Retail stock assets
    # are loaded directly from game_dir; custom Maps/Mods are not copied.
    profile = evidence / "profile"
    profile.mkdir()
    config_names = ("VERA.INI", "SkirmishSetups.ini")
    original_hashes = {name: file_hash_or_none(source_profile / name)
                       for name in config_names}
    for name in config_names:
        if (source_profile / name).is_file():
            shutil.copy2(source_profile / name, profile / name)
    env = child_environment(dict(os.environ), game_dir, args.mode, args.tile, profile, args.storage, args.cohorts)
    manifest = evidence / "launch_manifest.json"
    config_path = profile / "VERA.INI"
    data = {
        "schema": "vera20k.spatial.playable-wave4.launch.v1",
        "storage": args.storage,
        "cohorts": args.cohorts,
        "independent_frame_eligible": False,
        "migration": "committed_frame_boundary" if args.storage in {"migrating","regional-world"} else "disabled",
        "persistent_regional_authority": ("actor_hot_cell_bullet_columns" if args.storage=="regional-world" else "actor_and_hot_columns_only" if args.storage!="dense" else "not_requested"),
        "started_utc": datetime.now(timezone.utc).isoformat(),
        "status": "PREPARING",
        "mode": args.mode, "tile": args.tile,
        "authority": ("single_world_coordinator_regional_columns"
                      if args.storage!="dense" else "single_world_spatial_compute_bridge"),
        "exe": str(exe), "exe_sha256": sha256(exe),
        "worktree": str(worktree),
        "git_head": git_text(worktree, "rev-parse", "HEAD"),
        "git_tracked_status": git_text(worktree, "status", "--porcelain", "--untracked-files=no"),
        "game_dir": str(game_dir), "isolated_profile": str(profile),
        "source_profile": str(source_profile),
        "source_config_hashes_before": original_hashes,
        "config_path": str(config_path),
        "config_sha256_before": file_hash_or_none(config_path),
        "command": [str(exe)],
        "desktop_verified": False,
    }
    write_manifest(manifest, data)
    try:
        # The documented safe probe does not launch a desktop window, even
        # on an older executable which cannot answer the version request.
        probe = subprocess.run([str(exe), "--probe", "--version"], cwd=worktree,
                               env=env, capture_output=True, timeout=30)
        (evidence / "version.stdout").write_bytes(probe.stdout)
        (evidence / "version.stderr").write_bytes(probe.stderr)
        if probe.returncode != 0:
            raise RuntimeError(f"version probe failed: {probe.returncode}")
        version = json.loads(probe.stdout)
        if not isinstance(version, dict) or not version.get("version"):
            raise RuntimeError("unexpected executable version response")
        data["version"] = version
        if args.dry_run:
            data["status"] = "DRY_RUN_ONLY"
            write_manifest(manifest, data)
            print(f"Verified launch inputs; no game started. Evidence: {evidence}")
            return 0

        before = native_logs(worktree)
        old_live_hash = file_hash_or_none(worktree / "logs" / "ra2.log")
        data["status"] = "STARTING_NATIVE_CLIENT"
        write_manifest(manifest, data)
        print(f"Launching native VERA20K ({args.mode}, tile {args.tile}).")
        print("Use the original Skirmish menu. Close the game normally after play.")
        print(f"Evidence: {evidence}", flush=True)
        with (evidence / "client.stdout.log").open("wb") as stdout, \
             (evidence / "client.stderr.log").open("wb") as stderr:
            client = subprocess.Popen([str(exe)], cwd=worktree, env=env,
                                      stdout=stdout, stderr=stderr)
            data["pid"] = client.pid
            data["status"] = "CLIENT_RUNNING"
            write_manifest(manifest, data)
            try:
                code = client.wait()
            except KeyboardInterrupt:
                # Never terminate a game or another process from this runner.
                data["status"] = "RUNNER_INTERRUPTED_CLIENT_NOT_TERMINATED"
                write_manifest(manifest, data)
                print("Runner interrupted. Close the game via its own UI.", file=sys.stderr)
                return 130
        data["client_exit_code"] = code
        captured = []
        after_logs = native_logs(worktree)
        for name, stamp in sorted(after_logs.items(),
                                  key=lambda row: (row[0] == "ra2.log", row[1][0], row[0])):
            if before.get(name) != stamp:
                dest = evidence / ("native-" + name)
                shutil.copy2(worktree / "logs" / name, dest)
                captured.append({"name": dest.name, "sha256": sha256(dest)})
        data["native_logs"] = captured
        # Read actual new logs, including rotations, not the previous run.
        import gzip
        log_parts = []
        for row in captured:
            log = evidence / row["name"]
            if log.name.endswith(".gz"):
                with gzip.open(log, "rb") as f:
                    raw = f.read()
            else:
                raw = log.read_bytes()
            # Startup rotates the previous live file; never count that old
            # session as evidence for this newly launched executable.
            if old_live_hash == hashlib.sha256(raw).hexdigest():
                row["previous_session"] = True
                continue
            log_parts.append(raw.decode("utf-8", errors="replace"))
        combined = "\n".join(log_parts)
        starts = list(re.finditer(r"(?m)^.*VERA20k .* starting \(", combined))
        current = combined[starts[-1].start():] if starts else ""
        data["current_native_start_banner"] = bool(starts)
        data["spatial_phase_log_summary"] = native_log_summary(current)
        data["regional_storage_log_summary"] = native_storage_summary(current)
        data["regional_transfer_log_summary"] = native_transfer_summary(current)
        data["regional_world_log_summary"] = native_world_summary(current)
        data["regional_cohort_log_summary"] = native_cohort_summary(current)
        data["config_sha256_after"] = file_hash_or_none(config_path)
        data["config_changed_during_client_run"] = (
            data["config_sha256_before"] != data["config_sha256_after"])
        data["source_config_hashes_after"] = {
            name: file_hash_or_none(source_profile / name) for name in config_names}
        data["source_config_changed"] = (
            original_hashes != data["source_config_hashes_after"])
        data["ended_utc"] = datetime.now(timezone.utc).isoformat()
        phases = data["spatial_phase_log_summary"]
        if data["source_config_changed"]:
            data["status"] = "SOURCE_CONFIG_CHANGED_REVIEW_REQUIRED"
        elif code != 0:
            data["status"] = "CLIENT_EXIT_NONZERO"
        elif args.mode != "ordinary" and not all(
            args.mode in phases.get(phase, {}).get("modes", [])
            for phase in ("Movement", "Combat")
        ):
            data["status"] = "NO_COMPLETE_SPATIAL_PHASE_LOG_EVIDENCE"
        elif args.storage != "dense" and args.mode not in data["regional_storage_log_summary"]["installed_modes"]:
            data["status"] = "NO_ACTUAL_REGIONAL_STORAGE_INSTALL_EVIDENCE"
        elif args.storage != "dense" and not any(
            args.mode in data["regional_storage_log_summary"][phase] for phase in ("pose","motion")
        ):
            data["status"] = "NO_ACTUAL_REGIONAL_WRITE_EVIDENCE"
        elif args.storage in {"migrating","regional-world"} and not data["regional_transfer_log_summary"]["transfer_samples"]:
            data["status"] = "NO_ACTUAL_REGIONAL_TRANSFER_EVIDENCE"
        elif args.storage == "regional-world" and args.mode not in data["regional_world_log_summary"]["installed_modes"]:
            data["status"] = "NO_ACTUAL_REGIONAL_WORLD_COLUMNS_EVIDENCE"
        elif args.storage == "regional-world" and not data["regional_world_log_summary"]["side_columns_install_samples"]:
            data["status"] = "NO_ACTUAL_NATIVE_SIDE_COLUMNS_EVIDENCE"
        elif args.storage == "regional-world" and not data["regional_world_log_summary"]["bullet_transfer_samples"]:
            data["status"] = "NO_ACTUAL_REGIONAL_BULLET_TRANSFER_EVIDENCE"
        else:
            data["status"] = "CLIENT_EXITED_AWAITING_HUMAN_GAMEPLAY_EVIDENCE"
        write_manifest(manifest, data)
        print(f"{data['status']}; evidence: {manifest}")
        return 0 if data["status"] == "CLIENT_EXITED_AWAITING_HUMAN_GAMEPLAY_EVIDENCE" else 2
    except Exception as exc:
        data["status"] = "LAUNCH_ERROR"
        data["error"] = str(exc)
        write_manifest(manifest, data)
        print(f"Launch failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
