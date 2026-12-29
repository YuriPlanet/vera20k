"""Run the spatial federation focused native gates and retain a single local log.

Run from the repository root, or pass --repo. Retail is opt-in.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile

from tools.spatial_federation import console_io, disk_space


# Captured libtest pretty output has one terminal record per test. Never
# infer a pass from a diagnostic containing the test name.
TEST_RECORD = re.compile(r"^test (\S+) \.\.\. (ok|FAILED|ignored)(?:, .*)?$")
SUMMARY = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;")

# Client preview gates: local gameplay must stay frozen while a spatial
# attachment (or a failed attachment attempt) owns presentation.
CLIENT_REQUIRED_GATES = {
    "spatial_upgrade_preview_rejects_copilot_and_restores_classic_after_install",
    "spatial_upgrade_preview_failed_completion_keeps_attachment_frozen",
    "failed_spatial_preview_blocks_all_local_gameplay_until_new_install",
}

# Focused upstream rule gates that protect the store's native rules columns.
# The key is the libtest filter; every listed short name must be observed as
# passed. These are additions to, not replacements for, the R1-E baseline.
UPSTREAM_RULE_GATES = {
    "damage_fires_": {
        "damage_fires_absent_reads_default_and_never_allocates_or_wakes",
        "damage_fires_clone_is_independent",
        "damage_fires_follow_replace_remove_reinsert_and_holes",
        "damage_fires_helpers_fill_clear_and_transition",
        "damage_fires_round_trip_through_the_store_without_materializing_attachments",
        "damage_fires_shift_with_out_of_order_insert",
        "damage_fires_writes_leave_other_components_untouched",
    },
    "voxel_recoil_": {
        "voxel_recoil_clone_is_independent",
        "voxel_recoil_fire_wakes_once_and_respects_has_turret",
        "voxel_recoil_interleaved_some_and_none_and_middle_insert",
        "voxel_recoil_phobos_zeroes_then_arms_and_stock_refire_preserves_travel",
        "voxel_recoil_remove_deferred_compaction_and_reinsert",
        "voxel_recoil_replace_and_disabled_insert_stay_none",
        "voxel_recoil_round_trip_some_zeroed_some_active_and_none_without_attachments",
        "voxel_recoil_update_no_wake_at_rest_and_wake_when_moving",
    },
    "rocking_": {
        "rocking_clone_is_independent",
        "rocking_follows_live_rows_through_holes_and_compaction",
        "rocking_interleaved_some_and_none_and_middle_insert",
        "rocking_materialising_writers_and_stored_only_angle",
        "rocking_rejected_impulse_and_ion_allocate_nothing_but_wake",
        "rocking_replace_resets_and_remove_deferred_compaction",
        "rocking_round_trip_some_default_some_active_and_none_without_attachments",
        "rocking_update_no_wake_at_rest_and_wake_when_moving",
        "rocking_update_sinking_materialises_and_returns_no_damage",
    },
    "berserk_": {
        "berserk_apply_psychedelic_wakes_on_calm_write",
        "berserk_clone_is_independent",
        "berserk_count_down_no_wake_inactive_wake_active_and_expiry_resets",
        "berserk_interleaved_calm_active_inactive_nonzero_and_middle_insert",
        "berserk_phobos_nonpositive_write_keeps_active_flag",
        "berserk_refresh_replaces_the_timer_and_nonpositive_active_timers_expire",
        "berserk_replace_resets_and_remove_deferred_compaction",
        "berserk_round_trip_calm_active_inactive_nonzero_without_attachments",
    },
    "wall_": {
        "wall_run_projects_only_queried_rows_and_keeps_each_intermediate_result",
        "wall_rebuild_reuses_only_current_bridge_destinations",
    },
    "copilot_host_": {
        "copilot_host_needs_the_rooms_agreement_on_a_lan",
        "copilot_host_manual_route_and_match_retirement",
    },
}


class GateResults:
    def __init__(self):
        self.passed = set()
        self.full_passed = set()
        self.full_ignored = set()
        self.failed = 0
        self.passed_records = 0
        self.ignored_records = 0
        self.summaries = []
        self._terminal_names = set()
        self.duplicate_records = 0

    def feed(self, line):
        line = line.rstrip("\r\n")
        record = TEST_RECORD.fullmatch(line)
        if record:
            name, status = record.groups()
            if name in self._terminal_names:
                self.duplicate_records += 1
            else:
                self._terminal_names.add(name)
            if status == "ok":
                self.passed.add(name.rsplit("::", 1)[-1])
                self.full_passed.add(name)
                self.passed_records += 1
            elif status == "FAILED":
                self.failed += 1
            else:
                self.ignored_records += 1
                self.full_ignored.add(name)
        summary = SUMMARY.match(line)
        if summary:
            self.summaries.append((summary[1], *map(int, summary.groups()[1:])))

    def error(self, expected):
        if not self.summaries or self.passed_records == 0:
            return "no positive completed test count observed"
        if self.failed or any(status != "ok" or failed for status, _, failed, _ in self.summaries):
            return "libtest reported failure"
        if self.duplicate_records:
            return f"duplicate libtest terminal records: {self.duplicate_records}"
        if (self.passed_records != sum(s[1] for s in self.summaries)
                or self.ignored_records != sum(s[3] for s in self.summaries)):
            return "incomplete libtest records (possibly interleaved output)"
        if missing := expected - self.passed:
            return f"required native gates not observed as passed: {sorted(missing)}"
        return None


def verification_env(retail=None):
    env = console_io.utf8_child_env()
    env.pop("RUST_TEST_NOCAPTURE", None)
    if retail is not None:
        env["RA2_DIR"] = str(retail)
        env["VERA20K_REQUIRE_RETAIL_ASSETS"] = "1"
    return env


def load_rust_baseline(path=None):
    """Load the reviewed old R1-E Rust 100 passed / 1 ignored inventory."""
    if path is None:
        path = Path(__file__).with_name("r1e_rust_baseline.json")
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    if (data.get("schema") != 1 or not isinstance(data.get("passed"), list)
            or not isinstance(data.get("ignored"), list)
            or len(data["passed"]) != 100 or len(data["ignored"]) != 1
            or any(not isinstance(name, str) or not name for name in data["passed"] + data["ignored"])
            or not isinstance(data.get("rename_map", {}), dict)):
        raise ValueError("invalid R1-E Rust baseline manifest")
    return data


def baseline_error(observed_passed, observed_ignored, baseline):
    """Old 100 passed and 1 ignored must be covered; new tests may only add.

    rename_map is an explicit reviewed old-name -> new-name mapping. It must be
    supplied deliberately when an upstream rename is accepted; silently missing
    old tests are rejected even if all current expected gate names pass.
    """
    renames = baseline.get("rename_map", {})
    missing_passed = sorted(
        name for name in baseline.get("passed", [])
        if renames.get(name, name) not in observed_passed
    )
    missing_ignored = sorted(
        name for name in baseline.get("ignored", [])
        if renames.get(name, name) not in observed_ignored
        and renames.get(name, name) not in observed_passed
    )
    if missing_passed or missing_ignored:
        return ("old R1-E Rust baseline not fully observed: "
                f"missing_passed={len(missing_passed)} {missing_passed[:8]}; "
                f"missing_ignored={len(missing_ignored)} {missing_ignored[:8]}")
    return None


def build_stage_for_command(cmd):
    text = [str(part) for part in cmd]
    if any("tools.spatial_federation.build_server" in part for part in text):
        return "spatial server build"
    if any("spatial/crates/core/Cargo.toml" in part for part in text):
        return "standalone core build"
    if any("tools.cargo_run" in part for part in text):
        if "--" in text:
            tail = text[text.index("--") + 1:]
            if tail and tail[0] in {"check", "test", "build"}:
                return "engine cargo build/test"
        return None
    first = Path(text[0]).name.lower() if text else ""
    if first in {"cargo", "cargo.exe"} and len(text) > 1 and text[1] in {"check", "test", "build"}:
        return "engine cargo build/test"
    return None


def space_paths(repo, standalone_target):
    return {
        "server workspace target": repo / "spatial" / "target",
        "standalone core temp target": Path(standalone_target),
        "checkout": repo,
    }


def run_steps(steps, repo, env, write, server_gate, standalone_target,
              observed_passed=None, observed_ignored=None):
    mixed_gates = {
        "spatial_directory_rejects_duplicate_or_unknown_owner",
        "spatial_phase_receipt_order_is_independent_of_arrival",
        "spatial_phase_rejects_stale_duplicate_and_cross_owner_receipts",
        "spatial_phase_needs_every_region_even_an_empty_one",
        "spatial_native_pose_phase_uses_two_physical_owners_and_matches_original_commit",
        "spatial_closed_ready_route_mixed_reorder_and_walk",
        "spatial_closed_ready_route_cross_kind_conflict_keeps_all_answers",
        "spatial_closed_movement_cell_union_rejects_duplicate_actor_grant",
        "spatial_cargo_native_chain_and_rider_follow_across_owners",
        "spatial_cargo_stale_and_duplicate_worksets_refuse_before_mutation",
        "spatial_scope_native_boarding_retains_cross_owner_cargo",
        "spatial_scope_recursive_receiver_links_observe_current_names",
        "spatial_air_tracker_native_order_and_cross_owner_cell",
        "spatial_air_tracker_stale_counter_cell_and_epoch_refuse",
        "spatial_air_tracker_shared_bucket_observes_physical_owners",
        "spatial_pure_turn_mixed_pages_match_individual_commits_and_preserve_event_order",
        "spatial_regional_recalc_batch_matches_ordered_path_and_zone_history",
        "spatial_scope_bridge_endpoint_records_are_observed_not_execution_grants",
        "spatial_observed_cohorts_are_transitive_and_release_removed_edges",
        "spatial_observed_cohort_native_frame_parity",
        "spatial_anim_expiry_native_dispatch_matches_ordered_receivers",
        "spatial_reference_expiry_native_runs_match_ordered_barriers",
        "spatial_upgrade_expiry_new_native_receiver_is_not_skipped",
        "spatial_upgrade_expiry_flush_before_recursive_ordered",
        "spatial_upgrade_expiry_control0_and_uninit_preserve_native_differences",
        "spatial_upgrade_expiry_cross_owner_local_plan_parity",
        "spatial_upgrade_expiry_flush_stale_batch_falls_back_ordered_without_write",
        "spatial_rect_overlay_frame_tail_matches_ordered_replay",
        "spatial_scope_foot_neighbor_history_observes_receivers_without_dummy_writes",
    }
    store_gates = {
        "spatial_column_real_storage_lifecycle_keeps_global_order",
        "spatial_pure_turn_stale_and_duplicate_grants_do_not_touch_rows",
        "spatial_observed_cohort_physical_dispatch_and_hysteresis",
        "spatial_observed_cohort_real_cellmap_publication",
        "spatial_dedicated_anim_expiry_exact_holders_and_refusal",
        "spatial_regional_reference_expiry_exact_handouts_and_refusal",
        "spatial_upgrade_native_columns_survive_move_remove_reuse",
        "spatial_upgrade_owner_house_not_physical_chunk",
        "spatial_upgrade_spatial_rows_preserve_new_columns",
        "spatial_upgrade_expiry_reject_stale_before_any_handout",
    }
    for cmd, must_run_tests in steps:
        expected = set()
        rule_filter = next(
            (filter_name for filter_name in UPSTREAM_RULE_GATES if filter_name in cmd),
            None,
        )
        if rule_filter is not None:
            expected = set(UPSTREAM_RULE_GATES[rule_filter])
        elif "spatial_" in cmd and "spatial/crates/core/Cargo.toml" in cmd:
            expected = {
                "spatial_core_grouped_dispatch_restores_ordinals",
                "spatial_core_cohort_hold_and_rewind",
                "spatial_core_receipts_fail_closed_and_require_empty_owner",
                "spatial_core_column_keeps_physical_rows_after_move_and_compaction",
                "spatial_core_plane_partial_tiles_cow_and_atomic_refusal",
                "spatial_atlas_single_region_and_partial_tiles",
                "spatial_atlas_object_generations_and_epoch_overflow",
                "spatial_atlas_rejects_epoch_overflow_without_mutation",
                "spatial_atlas_attaches_native_stable_ids_and_transitions_generations",
                "spatial_access_set_is_canonical_and_deduplicated",
                "spatial_work_key_preserves_repeated_native_stage_visits",
                "spatial_grant_rejects_foreign_and_stale_session",
                "spatial_grant_for_atlas_rejects_cross_owner_and_out_of_bounds_keys",
                "spatial_halo_reader_rejects_missing_stale_and_unauthorized_keys",
                "spatial_halo_invalidates_on_layout_and_object_version_change",
                "spatial_halo_closure_lists_ordered_reasons",
                "spatial_halo_requires_matching_grant_book_and_live_authorization",
                "spatial_halo_validate_for_rejects_open_missing_and_unauthorized",
                "spatial_halo_authorized_closure_uses_grant_reads_and_rejects_empty",
                "spatial_tx_preflight_refusal_preserves_native_state",
                "spatial_tx_apply_checked_refuses_stale_atlas_before_native_callback",
                "spatial_tx_write_failure_poison_no_frame_view",
                "spatial_tx_rejects_duplicate_stale_and_unprepared_work",
                "spatial_tx_receipt_requires_exact_workset_and_declared_writes",
                "spatial_terrain_snapshot_requires_real_shape_and_world_identity",
                "spatial_terrain_snapshot_rejects_invalid_shape_and_wrong_cell_count",
                "spatial_terrain_snapshot_rejects_missing_or_foreign_world_identity",
                "spatial_terrain_snapshot_rejects_shape_mismatch",
                "spatial_runtime_three_way_commit_requires_all_receipts_and_empty_owner",
                "spatial_runtime_reverse_completion_order_same_commit_and_tick_wrap",
                "spatial_runtime_poison_blocks_publish_and_retry",
                "spatial_runtime_rejects_cross_owner_write_and_stale_tick",
                "spatial_runtime_rejects_duplicate_region_including_empty_workset",
                "spatial_runtime_begin_requires_publish_before_next_frame",
                "spatial_migration_batch_requires_complete_side_state_and_empty_grants",
                "spatial_migration_prepares_single_epoch_and_rejects_stale_or_duplicate",
                "spatial_migration_rejects_wrong_logic_order_and_no_destination_space",
                "spatial_migration_reports_unknown_actor_and_epoch_edges",
                "spatial_topology_independent_a_b_and_hard_merge_c_d",
                "spatial_topology_edge_disappears_hold_then_split_at_safe_fence",
                "spatial_topology_all_merge_one_then_split_with_monotonic_epoch",
                "spatial_topology_split_budget_and_cooldown_are_bounded",
                "spatial_topology_seam_ping_pong_does_not_jitter",
                "spatial_topology_empty_limbo_metadata_and_deterministic_order",
                "spatial_topology_config_and_epoch_overflow_are_checked",
            }
        elif cmd == server_gate:
            expected = {"spatial_adapter_preserves_native_options", "spatial_adapter_native_stream_matches_direct_protocol",
                        "spatial_adapter_refuses_invalid_spectator_and_fatal_stream",
                        "spatial_adapter_default_opponents_and_explicit_retail",
                        "spatial_server_gateway_launch_options", "spatial_server_refuses_invalid_options"}
        elif "spatial_rect_" in cmd:
            if "vera20k-util" in cmd:
                expected = {"spatial_rect_chunks_canonical_wire_hash_and_mirror_ranges",
                            "spatial_rect_chunks_closed_publication_rejects_before_any_write",
                            "spatial_rect_byte_plane_keeps_dense_wire_hash_and_dirty_tiles",
                            "spatial_rect_upgrade_dirty_ranges_follow_logical_rows",
                            "spatial_rect_upgrade_rejects_duplicates_before_marking",
                            "spatial_rect_upgrade_clone_roundtrip"}
            elif "vera20k-map" in cmd:
                expected = {"spatial_rect_terrain_picture_thaw_and_hot_mirror",
                            "spatial_rect_upgrade_terrain_replay_cells_regional_roundtrip",
                            "spatial_rect_upgrade_terrain_replay_cells_multi_tile_19x13_tile8",
                            "spatial_rect_upgrade_bridge_flags_partial_last_cell_serialization"}
            elif "vera20k-sim-bridge" in cmd:
                expected = {"spatial_rect_overlay_storage_preserves_wire_receipts_and_bridge_flags",
                            "spatial_rect_retained_neighbor_history_matches_native_and_mirror"}
        elif "trace_ticket_budget_tests" in cmd:
            expected = {"exhausted_trace_ticket_refuses_before_admission_without_reuse"}
        elif "spatial_upgrade_saved_load_refused" in cmd:
            expected = {"spatial_upgrade_saved_load_refused_in_attached_and_error_states"}
        elif "spatial_upgrade_dropship_" in cmd:
            expected = {"spatial_upgrade_dropship_commands_do_not_fall_back_to_local"}
        elif "spatial_" in cmd:
            if "vera20k-app-match" in cmd:
                expected = set(CLIENT_REQUIRED_GATES)
            elif "vera20k-sim-runtime" in cmd:
                expected = mixed_gates
            elif "vera20k-sim-world" in cmd:
                expected = store_gates
            elif "vera20k-sim-pathfinding" in cmd:
                expected = {"spatial_regional_plane_partial_tiles_save_cow_and_refusal",
                            "spatial_regional_hierarchy_rows_preserve_history_and_native_aliases",
                            "spatial_regional_hierarchy_and_live_blockers_drive_astar_across_seam",
                            "spatial_upgrade_zone_lazy_map_bridge_redirect_and_rebuild_layout",
                            "spatial_upgrade_zone_combined_preflight_keeps_both_planes_and_history"}
        stage = build_stage_for_command(cmd)
        if stage:
            try:
                disk_space.require_free_space(stage, space_paths(repo, standalone_target))
            except disk_space.SpaceBlocked as exc:
                try:
                    write(str(exc) + "\n")
                except console_io.LogWriteError as log_exc:
                    console_io.safe_print(f"FAILED: {log_exc}", file=sys.stderr)
                return 1
        results = GateResults()
        try:
            write("\n> " + shlex.join(cmd) + "\n")
            with subprocess.Popen(cmd, cwd=repo, env=env, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT, text=True,
                                  encoding="utf-8", errors="replace") as process:
                try:
                    for line in process.stdout:
                        write(line)
                        results.feed(line)
                except BaseException:
                    process.kill()
                    process.wait()
                    raise
                rc = process.wait()
        except console_io.LogWriteError as exc:
            console_io.safe_print(f"FAILED: {exc}", file=sys.stderr)
            return 1
        except OSError as exc:
            try:
                write(f"BLOCKED: {exc}\n")
            except console_io.LogWriteError as log_exc:
                console_io.safe_print(f"FAILED: {log_exc}", file=sys.stderr)
            return 1
        if observed_passed is not None:
            observed_passed.update(results.full_passed)
        if observed_ignored is not None:
            observed_ignored.update(results.full_ignored)
        if rc != 0:
            try:
                write(f"FAILED (exit {rc}). Send this log before continuing.\n")
            except console_io.LogWriteError as exc:
                console_io.safe_print(f"FAILED: {exc}", file=sys.stderr)
            return rc
        if must_run_tests:
            # The retail and play-cli filters also need a named success.
            if "spatial_air_slot_receiver_native_flight_history" in cmd:
                expected = {"spatial_air_slot_receiver_native_flight_history"}
            elif "spatial_world_retail_three_way_gameplay_chain" in cmd:
                expected = {"spatial_world_retail_three_way_gameplay_chain"}
            error = results.error(expected)
            if error:
                try:
                    write(f"FAILED: {error}.\n")
                except console_io.LogWriteError as exc:
                    console_io.safe_print(f"FAILED: {exc}", file=sys.stderr)
                return 1
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--repo", type=Path, default=Path.cwd())
    ap.add_argument("--log", type=Path, default=Path("spatial-wave4e-verification.log"))
    ap.add_argument("--retail-dir", type=Path, help="Optional legal local retail asset directory")
    args = ap.parse_args()
    repo = args.repo.resolve()
    if not (repo / "src/sim/movement/parallel_pass.rs").is_file():
        ap.error("--repo must point to the VERA20k checkout")
    retail = None
    if args.retail_dir is not None:
        retail = args.retail_dir.resolve()
        if not retail.is_dir():
            ap.error("--retail-dir must be an existing directory")
    env = verification_env(retail)
    py = sys.executable
    runner = [py, "-m", "tools.cargo_run", "--"]
    # The standalone core never shares the engine target directory. The runner
    # owns the engine manifest/target and therefore cannot select this workspace.
    standalone_target = tempfile.TemporaryDirectory(prefix="vera20k-spatial-core-")
    try:
        server_gate = [py, '-m', 'tools.spatial_federation.build_server', '--repo', str(repo), '--bootstrap-lock']
        if retail is not None:
            server_gate += ['--retail-dir', str(retail)]
        steps = [
            (["git", "rev-parse", "HEAD"], False),
            (["rustc", "--version"], False),
            (["cargo", "--version"], False),
            ([py, "-m", "tools.group_tests", "check"], False),
            ([py, "-m", "unittest", "tools.spatial_federation.upstream_audit_test",
              "tools.spatial_federation.patchset_test", "tools.spatial_federation.build_server_test",
              "tools.spatial_federation.verify_test", "tools.spatial_federation.upgrade_test",
              "tools.spatial_federation.bench_test", "tools.spatial_federation.accept_all_test",
              "tools.tests.test_group_tests"], False),
            ([py, "tools/spatial_federation/launch_native_test.py"], False),
            (["node", "--test", *[str(path.relative_to(repo)) for path in sorted(
                (repo / "tools/spatial_federation").glob("*.test.mjs"))],
              "tools/dedicated_lockstep/match.test.mjs", "tools/dedicated_lockstep/host.test.mjs"], False),
            ([py, "-m", "tools.cargo_run", "--trim-cache", "--dry-run", "--if-low-space"], False),
            (["cargo", "test", "--manifest-path", "spatial/crates/core/Cargo.toml", "--locked", "--offline",
              "--target-dir", standalone_target.name, "--lib", "spatial_", "--", "--format=pretty"], True),
            (runner + ["check", "--locked", "-p", "vera20k", "--bin", "vera20k"], False),
            (server_gate, True),
            (runner + ["test", "-p", "vera20k-util", "--lib",
                       "--features", "test-focus,tests-util", "spatial_rect_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-map", "--lib",
                       "--features", "test-focus,tests-map", "spatial_rect_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-bridge", "--lib",
                       "--features", "test-focus,tests-sim-bridge", "spatial_rect_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-runtime", "--lib",
                       "--features", "test-focus,tests-sim-movement,tests-sim-c-g,tests-sim-combat-d-z,tests-sim-world-c-o,tests-sim-world-p-s",
                       "spatial_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-world", "--lib",
                       "--features", "test-focus,tests-sim-world",
                       "spatial_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-world", "--lib",
                       "--features", "test-focus,tests-sim-world",
                       "damage_fires_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-world", "--lib",
                       "--features", "test-focus,tests-sim-world",
                       "voxel_recoil_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-world", "--lib",
                       "--features", "test-focus,tests-sim-world",
                       "rocking_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-world", "--lib",
                       "--features", "test-focus,tests-sim-world",
                       "berserk_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-pathfinding", "--lib",
                       "--features", "test-focus,tests-sim-pathfinding",
                       "spatial_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-sim-pathfinding", "--lib",
                       "--features", "test-focus,tests-sim-pathfinding",
                       "wall_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-app-match", "--lib",
                       "--features", "test-focus,tests-app-match",
                       "spatial_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-app-match", "--lib",
                       "--features", "test-focus,tests-app-match",
                       "copilot_host_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k", "--lib",
                       "--features", "test-focus,tests-app",
                       "spatial_upgrade_saved_load_refused", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-app-input", "--lib",
                       "--features", "test-focus,tests-app-input-a-c",
                       "spatial_upgrade_dropship_", "--", "--format=pretty"], True),
            (runner + ["test", "-p", "vera20k-play-cli", "--lib",
                       "--features", "test-focus,tests-play-cli",
                       "trace_ticket_budget_tests", "--", "--format=pretty"], True),
        ]
        if retail is not None:
            steps.append((runner + ["test", "-p", "vera20k-sim-runtime", "--lib",
                                    "--features", "test-focus,tests-sim-movement,tests-sim-c-g,tests-sim-combat-d-z,tests-sim-world-c-o,tests-sim-world-p-s",
                                    "spatial_air_slot_receiver_native_flight_history",
                                    "--", "--ignored", "--format=pretty"], True))
            steps.append((runner + ["test", "-p", "vera20k-play-cli", "--lib",
                                    "--features", "test-focus,tests-play-cli",
                                    "spatial_world_retail_three_way_gameplay_chain",
                                    "--", "--ignored", "--format=pretty"], True))
        logpath = args.log.resolve()
        try:
            baseline = load_rust_baseline()
        except (OSError, ValueError) as exc:
            console_io.safe_print(f"FAILED: cannot load R1-E Rust baseline: {exc}", file=sys.stderr)
            return 1
        try:
            logpath.parent.mkdir(parents=True, exist_ok=True)
            log = logpath.open("w", encoding="utf-8", newline="")
        except OSError as exc:
            console_io.safe_print(f"FAILED: cannot write verification log {logpath}: {exc}", file=sys.stderr)
            return 1
        with log:
            writer = console_io.LogWriter(log, sys.stdout)

            def write(line):
                writer.write(line)

            try:
                write(f"Repository: {repo}\nRetail gate: {args.retail_dir is not None}\n")
                observed_passed = set()
                observed_ignored = set()
                rc = run_steps(steps, repo, env, write, server_gate, standalone_target.name,
                               observed_passed=observed_passed, observed_ignored=observed_ignored)
                if rc == 0:
                    baseline_failure = baseline_error(observed_passed, observed_ignored, baseline)
                    if baseline_failure:
                        write(f"FAILED: {baseline_failure}.\n")
                        rc = 1
                    else:
                        write("\nAll requested gates passed. This is not F2 or performance acceptance.\n")
            except OSError as exc:
                console_io.safe_print(f"FAILED: cannot write verification log {logpath}: {exc}", file=sys.stderr)
                return 1
        console_io.safe_print(f"Log: {logpath}")
        return rc
    finally:
        standalone_target.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
