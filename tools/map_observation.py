"""Run and check a chosen-map production observation; never certify native parity.

The Rust map_observation profile and capture manifest own the runtime schema.
This wrapper binds their receipts to immutable inputs and actual frame bytes.

Version 3 profiles accept named command types and unique actor selectors.
``inspect`` summarizes checked captures and evaluates explicit outcome assertions.

Profiles may request retained sidebar snapshots with ``observe_sidebar_steps``.
A ``sidebar`` gesture names a current ``tab``, ``cameo`` (logical ``type_id``),
``scroll_up`` or ``scroll_down`` target. Rust resolves the retained hit area and
sends ordinary mouse edges; the receipt includes the resolved position and
before/after views. A nonzero run's L0 snapshot is retained-only; later requested
snapshots must match the actual view submitted to the renderer.

Literal ``key`` gestures traverse the shared in-game keyboard edge owner with
the loaded bindings. Their policy also observes local camera/mode/follow state
and pending selection voice requests without draining the audio owner.
``click`` and cameo ``sidebar`` gestures may include literal ``button``
``left``/``right``; omitted keeps the historical left route and receipt shape.
Right gestures use their own policy and the same ordinary mouse-edge driver.
"""
from __future__ import annotations

import argparse
from bisect import bisect_left
from dataclasses import dataclass
import math
import re
import struct
from pathlib import Path
import sys
from typing import Any, Mapping

from tools.cargo_run import resolve_binary, resolve_labeled_binary
from tools.child_process import run_child
from tools.tactical_certification.core import (
    FileSnapshot, ValidationError, assert_snapshot_unchanged,
    create_directory_exclusive, load_json_file, require_array, require_directory, require_exact_keys, require_int,
    require_object, require_regular_file, require_sha256, require_string,
    require_value, sha256_bytes, utc_now, write_bytes_exclusive, write_json_exclusive,
)
from tools.tactical_certification.profile import load_contract, reject_denied_environment

ROOT = Path(__file__).resolve().parents[1]
RUN_SCHEMA = 'vera20k.map-observation-run.v8'
WALK_RUN_SCHEMA = 'vera20k.map-observation-run.v7'
DOCKING_RUN_SCHEMA = 'vera20k.map-observation-run.v6'
BUILDING_RUN_SCHEMA = 'vera20k.map-observation-run.v5'
TRAJECTORY_RUN_SCHEMA = 'vera20k.map-observation-run.v4'
PRIOR_RUN_SCHEMA = 'vera20k.map-observation-run.v3'
LEGACY_CLOCK_RUN_SCHEMA = 'vera20k.map-observation-run.v2'
LEGACY_RUN_SCHEMA = 'vera20k.map-observation-run.v1'
CHILD_SCHEMA = 'vera20k.map-observation.v8'
WALK_CHILD_SCHEMA = 'vera20k.map-observation.v7'
DOCKING_CHILD_SCHEMA = 'vera20k.map-observation.v6'
BUILDING_CHILD_SCHEMA = 'vera20k.map-observation.v5'
TRAJECTORY_CHILD_SCHEMA = 'vera20k.map-observation.v4'
PRIOR_CHILD_SCHEMA = 'vera20k.map-observation.v3'
LEGACY_CHILD_SCHEMA = 'vera20k.map-observation.v2'
CLOCK_POLICY = 'map-exact-step-presentation-v1'
OBSERVATION_POLICY = 'map-ordinary-command-observation-v5'
WALK_OBSERVATION_POLICY = 'map-ordinary-command-observation-v4'
GESTURE_POLICY = 'map-tactical-left-gesture-v1'
SIDEBAR_GESTURE_POLICY = 'map-local-left-gesture-v2'
KEYBOARD_GESTURE_POLICY = 'map-local-gesture-v3'
COMMAND_BAR_GESTURE_POLICY = 'map-local-gesture-v4'
RIGHT_BUTTON_GESTURE_POLICY = 'map-local-right-gesture-v5'
SIDEBAR_POLICY = 'map-retained-sidebar-observation-v1'
# Absolute range of 1 / camera zoom. After loading, the camera enforces
# the tighter whole-map limit for the actual map and tactical viewport.
WHEEL_ZOOM_RANGE = (0.25, 128)


def wheel_zoom_in_range(value):
    """Whether `value` is a view distance the wheel can reach (a number, not a bool)."""
    return (type(value) in (int, float)
            and WHEEL_ZOOM_RANGE[0] <= value <= WHEEL_ZOOM_RANGE[1])
AUDIO_POLICY = 'map-device-pulled-player-pcm-v2'
PRIOR_AUDIO_POLICY = 'map-device-pulled-player-pcm-v1'
AUDIO_FINISH_FIELDS = ('event_serial', 'event_live_at_finish', 'channel_live_at_finish',
                       'token_slot_occupied_at_finish', 'pending_payload_at_finish',
                       'live_payload_at_finish')
AUDIO_POOL_FINISH_FIELDS = ('live_event_count_at_finish', 'busy_channel_count_at_finish')
AUDIO_PLAYBACK_FIELDS = ('playback_clips', 'source_state_alive_at_finish')
LOAD_SEGMENT_POLICY = 'map-literal-quickload-clock-segments-v1'
SIDEBAR_TABS = ('building', 'defense', 'infantry', 'vehicle')
DOCKING_OBSERVATION_POLICY = 'map-ordinary-command-observation-v3'
BUILDING_OBSERVATION_POLICY = 'map-ordinary-command-observation-v2'
TRAJECTORY_OBSERVATION_POLICY = 'map-ordinary-command-observation-v1'
PROFILE_V1 = 'vera20k.map-observation-profile.v1'
PROFILE_V2 = 'vera20k.map-observation-profile.v2'
PROFILE_V3 = 'vera20k.map-observation-profile.v3'
MAX_OBSERVATION_SAMPLES = 100_000
MAX_RECEIPT_BYTES = 128 * 1024 * 1024
ORDER_VARIANTS = frozenset(('Select', 'Move', 'Stop', 'Attack', 'Guard',
                            'DeployMcv', 'ForceAttackCell', 'CaptureBuilding', 'ToggleRepair',
                            'MegaMission', 'UnloadPassengers', 'SellBuilding', 'SetRally', 'PlantC4',
                            'LaunchSuperWeapon', 'TogglePrimaryFactory',
                            'HandOver'))
PRODUCTION_VARIANTS = frozenset(('QueueProduction', 'PlaceReadyBuilding'))
EXTENSION_FIELDS = frozenset(('commands', 'gestures', 'observe_owners', 'observe_types',
                              'observe_projectiles', 'observe_waves', 'observe_anim_types', 'observe_action_line_inputs',
                              'observe_disguise_inputs', 'observe_lasers', 'observe_electric_bolts',
                              'observe_radiation_beams',
                              'observe_electric_bolt_steps', 'observe_bombs', 'observe_temporal',
                              'observe_cloak',
                              'observe_spawns', 'observe_crates',
                              'observe_audio', 'allow_load_segments',
                              'observe_tooltips',
                              'camera_cell', 'cursor_position', 'terrain_cells',
                              'observe_super_weapons', 'observe_diplomacy', 'observe_sidebar_steps',
                              'presentation', 'dropship_loadout'))
ASCII_UPPER = str.maketrans('abcdefghijklmnopqrstuvwxyz', 'ABCDEFGHIJKLMNOPQRSTUVWXYZ')
COPIES = {'profile': 'profile.json', 'config': 'VERA.INI', 'contract': 'contract.json'}
# Process Main RNG reads (native global 0x886B88): `rng.main` and every
# `main_rng_cursor`. The wall-time audio service draws Main for SFX and Theme,
# so runs from identical inputs may differ there; compare reports them apart.
MAIN_RNG_FIELD = re.compile(r'\.(?:rng\.main|main_rng_cursor)(?:[.\[]|$)')
# Optimized Cargo profiles whose recorded or labelled vera20k a capture may run.
CAPTURE_PROFILES = ('release', 'fast')


@dataclass(frozen=True)
class _Capture:
    evidence: dict[str, Any]
    manifest: FileSnapshot
    frame: FileSnapshot
    frame_format: str
    clock: dict[str, Any]
    extra_frames: tuple[FileSnapshot, ...] = ()


@dataclass(frozen=True)
class _CheckedRun:
    report: dict[str, Any]
    capture: _Capture
    inputs: Mapping[str, FileSnapshot]
    snapshots: tuple[FileSnapshot, ...]

    def check_unchanged(self) -> None:
        for snapshot in self.snapshots:
            assert_snapshot_unchanged(snapshot, str(snapshot.path))


def _integer(document: Mapping[str, Any], key: str, minimum: int = 0) -> int:
    value = require_int(document.get(key), key)
    if value < minimum:
        raise ValidationError(f'{key} must be at least {minimum}')
    return value


def _identity(value: Any, expected_identity: Mapping[str, Any], label: str) -> None:
    document = require_object(value, label)
    for key, expected in expected_identity.items():
        require_value(document.get(key), expected, f'{label}.{key}')


def _differences(before: Any, after: Any, field: str) -> list[dict[str, Any]]:
    """Exact typed JSON comparison, including nested bool-versus-int differences."""
    if type(before) is type(after):
        if isinstance(before, dict):
            differences = []
            for key in sorted(before.keys() | after.keys()):
                path = f'{field}.{key}' if field else key
                if key not in before or key not in after:
                    differences.append({'field': path, 'before_present': key in before,
                                        'after_present': key in after,
                                        'before': before.get(key), 'after': after.get(key)})
                else:
                    differences.extend(_differences(before[key], after[key], path))
            return differences
        if isinstance(before, list) and len(before) == len(after):
            return [difference for index, (left, right) in enumerate(zip(before, after))
                    for difference in _differences(left, right, f'{field}[{index}]')]
        if before == after:
            return []
    return [{'field': field, 'before': before, 'after': after}]


def _require_equal(value: Any, expected: Any, label: str) -> None:
    differences = _differences(expected, value, label)
    if differences:
        difference = differences[0]
        raise ValidationError(f"{difference['field']} differs: {difference}")


def _recorded_identity(value: Any, label: str) -> Mapping[str, Any]:
    identity = require_object(value, label)
    if set(identity) != {'path', 'byte_length', 'sha256'}:
        raise ValidationError(f'{label} must contain path, byte_length and sha256')
    path = require_string(identity.get('path'), f'{label}.path')
    if not Path(path).is_absolute():
        raise ValidationError(f'{label}.path must be absolute')
    _integer(identity, 'byte_length')
    require_sha256(identity.get('sha256'), f'{label}.sha256')
    return identity


def _content_identity(identity: Mapping[str, Any], snapshot: FileSnapshot, label: str) -> None:
    # Paths intentionally differ for sealed copies. Never replace a snapshot's
    # path with the original path to manufacture a supposedly live identity.
    for key in ('byte_length', 'sha256'):
        require_value(identity.get(key), getattr(snapshot, key), f'{label}.{key}')


def _unit_atlas(value: Any) -> dict[str, Any]:
    """Check the renderer's allocation receipt without reconstructing packing."""
    atlas = require_object(value, 'render.unit_atlas')
    for key in ('resident_sprite_count', 'last_build_rasterized_sprite_count',
                'total_texel_payload_bytes'):
        _integer(atlas, key)
    pages = require_array(atlas.get('pages'), 'render.unit_atlas.pages')
    total = 0
    for index, value in enumerate(pages):
        label = f'render.unit_atlas.pages[{index}]'
        page = require_object(value, label)
        extent = require_array(page.get('extent'), f'{label}.extent')
        if len(extent) != 3:
            raise ValidationError(f'{label}.extent must have width, height and layers')
        width, height = (require_int(extent[axis], f'{label}.extent[{axis}]')
                         for axis in (0, 1))
        if width <= 0 or height <= 0:
            raise ValidationError(f'{label}.extent width and height must be positive')
        require_value(extent[2], 1, f'{label}.extent[2]')
        for key, expected in (('format', 'R8Uint'), ('dimension', 'D2'),
                              ('mip_level_count', 1), ('sample_count', 1),
                              ('texel_payload_bytes', width * height)):
            require_value(page.get(key), expected, f'{label}.{key}')
        total += width * height
    require_value(atlas.get('total_texel_payload_bytes'), total,
                  'render.unit_atlas.total_texel_payload_bytes')
    return dict(atlas)


def _tooltip_projection(value: Any, label: str, now_ms: int | None) -> None:
    tooltip = require_object(value, label)
    require_exact_keys(tooltip, ('cursor_px', 'camera_top_left', 'camera_zoom',
                                'cursor_coordinates', 'captured', 'input_locked',
                                'camera_blocks_tooltip', 'plane_xyz', 'plane_cell',
                                'ground_unshrouded', 'active'), label)
    cursor = require_array(tooltip['cursor_px'], f'{label}.cursor_px')
    if len(cursor) != 2:
        raise ValidationError(f'{label}.cursor_px must contain exactly two coordinates')
    for index, component in enumerate(cursor):
        _bounded_int(component, f'{label}.cursor_px[{index}]', -(1 << 31), (1 << 31) - 1)
    camera = require_array(tooltip['camera_top_left'], f'{label}.camera_top_left')
    if len(camera) != 2:
        raise ValidationError(f'{label}.camera_top_left must contain exactly two coordinates')
    for index, component in enumerate(camera):
        _finite_number(component, f'{label}.camera_top_left[{index}]')
    _finite_number(tooltip['camera_zoom'], f'{label}.camera_zoom')
    if tooltip['camera_zoom'] <= 0:
        raise ValidationError(f'{label}.camera_zoom must be positive')
    for key in ('cursor_coordinates', 'captured', 'input_locked',
                'camera_blocks_tooltip', 'ground_unshrouded'):
        if type(tooltip[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')
    _coordinate(tooltip['plane_xyz'], f'{label}.plane_xyz', leptons=True)
    _coordinate(tooltip['plane_cell'], f'{label}.plane_cell', packed_cell=True)
    if tooltip['active'] is not None:
        active_label = f'{label}.active'
        active = require_object(tooltip['active'], active_label)
        require_exact_keys(active, ('id', 'text', 'cursor_px', 'shown_at_ms'), active_label)
        _bounded_int(active['id'], f'{active_label}.id', 0, (1 << 32) - 1)
        text = require_string(active['text'], f'{active_label}.text')
        if len(text) > 256:
            raise ValidationError(f'{active_label}.text exceeds 256 Unicode characters')
        cursor = require_array(active['cursor_px'], f'{active_label}.cursor_px')
        if len(cursor) != 2:
            raise ValidationError(f'{active_label}.cursor_px must contain exactly two coordinates')
        for index, component in enumerate(cursor):
            _bounded_int(component, f'{active_label}.cursor_px[{index}]', -(1 << 31), (1 << 31) - 1)
        _bounded_int(active['shown_at_ms'], f'{active_label}.shown_at_ms', 0, (1 << 64) - 1)
        if now_ms is not None and active['shown_at_ms'] > now_ms:
            raise ValidationError(f'{active_label}.shown_at_ms is later than its tooltip clock')


def _presentation_clock(value: Any, ticks: int, segments=None, *,
                        observe_tooltips: bool = False) -> dict[str, Any]:
    """Validate the versioned diagnostic transcript, not native wall cadence."""
    label = 'render.presentation_clock'
    clock = require_object(value, label)
    require_exact_keys(clock, ('policy', 'origin_ms', 'interval_ms', 'draws'), label)
    for key, expected in (('policy', CLOCK_POLICY), ('origin_ms', 0), ('interval_ms', 22)):
        require_value(clock.get(key), expected, f'{label}.{key}')
    if not 0 <= ticks <= 100_000:
        raise ValidationError('presentation clock tick budget must be in 0..100000')
    draws = require_array(clock.get('draws'), f'{label}.draws')
    if len(draws) != max(ticks, 1):
        raise ValidationError(f'{label}.draws must contain exactly {max(ticks, 1)} rows')
    for index, value in enumerate(draws):
        row_label = f'{label}.draws[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('completed_steps', 'radar_ms', 'tooltip_ms', 'message_ms',
                                *(('simulation_tick',) if segments is not None else ()),
                                *(('tooltip',) if observe_tooltips else ())),
                           row_label)
        step = index + 1 if ticks else 0
        require_value(row.get('completed_steps'), step, f'{row_label}.completed_steps')
        tick, _ = _segment_clock(step, segments or [])
        if segments is not None:
            require_value(row['simulation_tick'], tick, f'{row_label}.simulation_tick')
        for key in ('radar_ms', 'tooltip_ms', 'message_ms'):
            require_value(row.get(key), tick * 22, f'{row_label}.{key}')
        if observe_tooltips:
            _tooltip_projection(row['tooltip'], f'{row_label}.tooltip',
                                row['tooltip_ms'] if segments is None else None)
    return dict(clock)


def _presentation_schedule(clock: dict[str, Any]) -> dict[str, Any]:
    """Comparable consumed times from a validated transcript, excluding tooltip output."""
    if 'draws' not in clock:
        return clock  # Explicitly admitted legacy wall-clock evidence has no draws.
    return {**clock, 'draws': [
        {key: value for key, value in row.items() if key != 'tooltip'}
        for row in clock['draws']]}


def _bounded_int(value: Any, label: str, minimum: int, maximum: int) -> int:
    number = require_int(value, label)
    if not minimum <= number <= maximum:
        raise ValidationError(f'{label} must be in {minimum}..{maximum}')
    return number


def _finite_number(value: Any, label: str) -> None:
    if type(value) not in (int, float):
        raise ValidationError(f'{label} must be finite')
    try:
        finite = math.isfinite(value)
    except OverflowError:
        finite = False
    if not finite:
        raise ValidationError(f'{label} must be finite')


def _coordinate(value: Any, label: str, *, leptons: bool = False,
                packed_cell: bool = False) -> list[int]:
    coordinate = require_array(value, label)
    size = 3 if leptons else 2
    if len(coordinate) != size:
        raise ValidationError(f'{label} must contain exactly {size} coordinates')
    limits = ((-(1 << 31), (1 << 31) - 1) if leptons else
              (-(1 << 15), (1 << 15) - 1) if packed_cell else (0, (1 << 16) - 1))
    return [_bounded_int(item, f'{label}[{index}]', *limits)
            for index, item in enumerate(coordinate)]


def _screen_point(value: Any, label: str, extent: tuple[int, int]) -> list[int]:
    point = require_array(value, label)
    if len(point) != 2:
        raise ValidationError(f'{label} must contain exactly two coordinates')
    for axis, dimension in enumerate(extent):
        _bounded_int(point[axis], f'{label}[{axis}]', 1, dimension - 2)
    return point


def _gesture(value: Any, label: str, extent: tuple[int, int],
             drag_end_extent: tuple[int, int] | None = None) -> None:
    gesture = require_object(value, label)
    if 'button' in gesture:
        if gesture.get('kind') not in ('click', 'sidebar') or gesture['button'] not in ('left', 'right'):
            raise ValidationError(f'{label}.button requires click/sidebar and literal left/right')
    if 'modifiers' in gesture:
        if gesture.get('kind') not in ('click', 'key'):
            raise ValidationError(f'{label}.modifiers requires a click or key gesture')
        modifiers = require_array(gesture['modifiers'], f'{label}.modifiers')
        if (len(modifiers) > 4 or any(type(value) is not str or value not in ('Ctrl', 'Shift', 'Alt', 'Super')
                                      for value in modifiers) or len(set(modifiers)) != len(modifiers)):
            raise ValidationError(f'{label}.modifiers must be unique literal Ctrl/Shift/Alt/Super keys')
    if gesture.get('kind') in ('click', 'minimap'):
        require_exact_keys(gesture, ('kind', 'position', *(('button',) if 'button' in gesture else ()),
                                    *(('modifiers',) if 'modifiers' in gesture else ())), label)
        _screen_point(gesture['position'], f'{label}.position', extent)
    elif gesture.get('kind') == 'minimap_object':
        require_exact_keys(gesture, ('kind', 'entity_id'), label)
        _bounded_int(gesture['entity_id'], f'{label}.entity_id', 1, (1 << 64) - 1)
    elif gesture.get('kind') == 'drag':
        require_exact_keys(gesture, ('kind', 'from', 'to'), label)
        start = _screen_point(gesture['from'], f'{label}.from', extent)
        end = _screen_point(gesture['to'], f'{label}.to', drag_end_extent or extent)
        if start == end:
            raise ValidationError(f'{label} drag endpoints must differ')
    elif gesture.get('kind') == 'key':
        require_exact_keys(gesture, ('kind', 'key', *(('modifiers',) if 'modifiers' in gesture else ()),
                                    *(('edge',) if 'edge' in gesture else ())), label)
        if 'edge' in gesture and gesture['edge'] not in ('pressed', 'repeat', 'released'):
            raise ValidationError(f'{label}.edge must be pressed, repeat or released')
        key = require_string(gesture['key'], f'{label}.key')
        if key != 'Escape' and not (len(key) == 1 and key.isascii() and key.isalnum()):
            raise ValidationError(f'{label}.key must be one ASCII letter/digit or Escape')
    elif gesture.get('kind') == 'command_bar':
        require_exact_keys(gesture, ('kind', 'command'), label)
        command = require_string(gesture['command'], f'{label}.command')
        if not command.isascii() or not 1 <= len(command) <= 128:
            raise ValidationError(f'{label}.command must be a bounded nonempty ASCII identity')
        # Rust resolves the name from the existing command-bar registry. The
        # wrapper neither maintains another registry nor maps names to actions.
    elif gesture.get('kind') == 'sidebar':
        require_exact_keys(gesture, ('kind', 'target', *(('button',) if 'button' in gesture else ())), label)
        target = require_object(gesture['target'], f'{label}.target')
        kind = target.get('kind')
        if _right_button_gesture(gesture) and kind != 'cameo':
            raise ValidationError(f'{label} right sidebar gestures require a cameo target')
        if kind == 'tab':
            require_exact_keys(target, ('kind', 'tab'), f'{label}.target')
            if target['tab'] not in SIDEBAR_TABS:
                raise ValidationError(f'{label}.target.tab is unknown')
        elif kind == 'cameo':
            require_exact_keys(target, ('kind', 'type_id'), f'{label}.target')
            if not require_string(target['type_id'], f'{label}.target.type_id'):
                raise ValidationError(f'{label}.target.type_id is empty')
        elif kind in ('scroll_up', 'scroll_down', 'repair', 'sell'):
            require_exact_keys(target, ('kind',), f'{label}.target')
        else:
            raise ValidationError(f'{label}.target.kind must be tab, cameo, scroll_up, scroll_down, repair or sell')
    else:
        raise ValidationError(f'{label}.kind must be click, drag, minimap, minimap_object, sidebar, command_bar or key')


def _right_button_gesture(gesture: Mapping[str, Any]) -> bool:
    return gesture.get('kind') in ('click', 'sidebar') and gesture.get('button') == 'right'


def _observes_local_input(profile: Mapping[str, Any]) -> bool:
    return any(row['gesture']['kind'] in ('key', 'minimap', 'minimap_object') or _right_button_gesture(row['gesture'])
               or bool(row['gesture'].get('modifiers')) for row in profile.get('gestures', []))


def _gesture_policy(profile: Mapping[str, Any]) -> str:
    if any(_right_button_gesture(row['gesture']) for row in profile.get('gestures', [])):
        return RIGHT_BUTTON_GESTURE_POLICY
    if any(row['gesture']['kind'] == 'command_bar' for row in profile.get('gestures', [])):
        return COMMAND_BAR_GESTURE_POLICY
    if _observes_local_input(profile):
        return KEYBOARD_GESTURE_POLICY
    return (SIDEBAR_GESTURE_POLICY if any(row['gesture']['kind'] == 'sidebar'
            for row in profile.get('gestures', [])) else GESTURE_POLICY)


def _binding_name(value: Any, label: str) -> str:
    name = require_string(value, label)
    if not 1 <= len(name.encode('utf-8')) <= 256:
        raise ValidationError(f'{label} must contain 1..256 UTF-8 bytes')
    return name


def _symbolic_requests(payload: Mapping[str, Any], label: str) -> dict[str, Any]:
    """Identify diagnostic references; Command's argument schema remains Rust-owned."""
    references = {}
    for variant, arguments in payload.items():
        if not isinstance(arguments, dict):
            continue
        for field, value in arguments.items():
            pointer = f'/{variant}/{field}'
            if field in ('type_id', 'sw_type_id') and isinstance(value, str):
                references[pointer] = _binding_name(value, f'{label}{pointer}')
            elif field.endswith('_id') and field not in ('type_id', 'sw_type_id') and isinstance(value, dict):
                references[pointer] = value
            elif (variant == 'MegaMission' and field == 'destination' and isinstance(value, dict)
                  and isinstance(value.get('Entity'), dict)):
                references[f'{pointer}/Entity'] = value['Entity']
            elif field in ('entity_ids', 'producer_ids') and isinstance(value, list):
                references.update((f'{pointer}/{index}', item)
                                  for index, item in enumerate(value) if isinstance(item, dict))
    if len(references) > 256:
        raise ValidationError(f'{label} exceeds 256 symbolic references')
    for pointer, selector in references.items():
        if not isinstance(selector, dict):
            continue
        where = f'{label}{pointer}'
        require_exact_keys(selector, ('type_id', 'owner', *(('cell',) if 'cell' in selector else ())), where)
        _binding_name(selector['type_id'], f'{where}.type_id')
        _binding_name(selector['owner'], f'{where}.owner')
        if 'cell' in selector:
            _coordinate(selector['cell'], f'{where}.cell')
    return references


def _command_bindings(row: Mapping[str, Any], request: Mapping[str, Any],
                      rule_types: list[Any], label: str) -> int:
    """Check every recorded substitution, preserving every nonsymbolic argument."""
    references = _symbolic_requests(request['payload'], f'{label}.request')
    if not references:
        if 'bindings' in row:
            raise ValidationError(f'{label}.bindings present without symbolic references')
        _require_equal(row['payload'], request['payload'], f'{label}.payload')
        return 0
    bindings = require_object(row.get('bindings'), f'{label}.bindings')
    require_exact_keys(bindings, tuple(references), f'{label}.bindings')
    resolved = {}
    for pointer, wanted in references.items():
        where = f'{label}.bindings[{pointer}]'
        binding = require_object(bindings[pointer], where)
        if isinstance(wanted, str):
            require_exact_keys(binding, ('type_id', 'interned_id', 'category'), where)
            require_value(binding['type_id'], wanted, f'{where}.type_id')
            identity = _bounded_int(binding['interned_id'], f'{where}.interned_id', 0, (1 << 32) - 1)
            if pointer.endswith('/sw_type_id'):
                require_value(binding['category'], 'SuperWeapon', f'{where}.category')
            elif not any(binding == registered for registered in rule_types):
                raise ValidationError(f'{where} differs from the loaded rule_types registry')
        else:
            require_exact_keys(binding, ('stable_id', 'owner', 'type_id', 'cell'), where)
            identity = _bounded_int(binding['stable_id'], f'{where}.stable_id', 1, (1 << 64) - 1)
            for key in ('owner', 'type_id'):
                require_value(binding[key], wanted[key], f'{where}.{key}')
            _coordinate(binding['cell'], f'{where}.cell')
            if 'cell' in wanted:
                _require_equal(binding['cell'], wanted['cell'], f'{where}.cell')
        resolved[pointer] = identity

    def substitute(value: Any, pointer: str = '') -> Any:
        if pointer in resolved:
            return resolved[pointer]
        if isinstance(value, dict):
            return {key: substitute(item, f'{pointer}/{key}') for key, item in value.items()}
        if isinstance(value, list):
            return [substitute(item, f'{pointer}/{index}') for index, item in enumerate(value)]
        return value

    _require_equal(row['payload'], substitute(request['payload']), f'{label}.payload')
    return len(bindings)


def _profile_extensions(profile: Mapping[str, Any], *, production_commands: bool = True) -> None:
    """Check diagnostic syntax/budgets; Rust still owns Command/launch admission."""
    schema = profile.get('schema_version')
    if schema not in (PROFILE_V1, PROFILE_V2, PROFILE_V3):
        raise ValidationError(f'unsupported profile.schema_version: {schema!r}')
    required = {'schema_version', 'launch', 'seed', 'input_delay_ticks', 'ticks',
                'width', 'height', 'timeout_seconds'}
    allowed = required | (EXTENSION_FIELDS if schema != PROFILE_V1 else frozenset())
    if not required <= profile.keys() or profile.keys() - allowed:
        raise ValidationError('profile fields differ from its declared schema_version')
    ticks = _bounded_int(profile.get('ticks'), 'profile.ticks', 0, 100_000)
    if 'observe_audio' in profile:
        audio = require_object(profile['observe_audio'], 'profile.observe_audio')
        require_exact_keys(audio, ('sound_ids', 'max_events', 'max_samples_per_event', 'completion_tail_ms',
                                   *(('coordinate_request_scope',) if 'coordinate_request_scope' in audio else ())),
                           'profile.observe_audio')
        if 'coordinate_request_scope' in audio and audio['coordinate_request_scope'] not in ('all', 'watched'):
            raise ValidationError('profile.observe_audio.coordinate_request_scope must be all or watched')
        ids = require_array(audio['sound_ids'], 'profile.observe_audio.sound_ids')
        if (not 1 <= len(ids) <= 16 or any(type(value) is not str or not value.isascii() or not 1 <= len(value) <= 128
                                           for value in ids) or len({value.upper() for value in ids}) != len(ids)):
            raise ValidationError('profile.observe_audio.sound_ids must contain 1..16 unique bounded ASCII IDs')
        for key, maximum in (('max_events', 32), ('max_samples_per_event', 262144), ('completion_tail_ms', 10000)):
            _bounded_int(audio[key], f'profile.observe_audio.{key}', 1, maximum)
    if 'allow_load_segments' in profile and type(profile['allow_load_segments']) is not bool:
        raise ValidationError('profile.allow_load_segments must be a boolean')
    if 'dropship_loadout' in profile:
        loadout = require_object(profile['dropship_loadout'], 'profile.dropship_loadout')
        if 'pointer' in loadout:
            require_exact_keys(loadout, ('picks', 'pointer'), 'profile.dropship_loadout')
            steps = require_array(loadout['pointer'], 'profile.dropship_loadout.pointer')
            if len(steps) > 32:
                raise ValidationError('profile.dropship_loadout.pointer takes at most 32 steps')
            for step in steps:
                step = require_object(step, 'profile.dropship_loadout.pointer step')
                require_exact_keys(step, ('at', 'button'), 'profile.dropship_loadout.pointer step')
                at = require_array(step['at'], 'profile.dropship_loadout.pointer.at')
                if len(at) != 2:
                    raise ValidationError('profile.dropship_loadout.pointer.at is [x, y]')
                for value in at:
                    _bounded_int(value, 'profile.dropship_loadout.pointer.at', 0, 4096)
                if step['button'] not in ('move', 'down', 'up', 'right'):
                    raise ValidationError('profile.dropship_loadout.pointer.button is move, down, up or right')
        else:
            require_exact_keys(loadout, ('picks',), 'profile.dropship_loadout')
        picks = require_array(loadout['picks'], 'profile.dropship_loadout.picks')
        if len(picks) > 45 or any(type(pick) is not str or not 1 <= len(pick.encode('utf-8')) <= 128
                                    for pick in picks):
            raise ValidationError('profile.dropship_loadout.picks requires at most 45 nonempty type IDs')
    if 'presentation' in profile:
        # Captures choose sidebar smoothing separately to keep native references.
        # Rust applies the presentation choices and the wheel's view distance.
        presentation = require_object(profile['presentation'], 'profile.presentation')
        optional = tuple(key for key in ('hd_radar', 'smooth_sidebar', 'wheel_zoom')
                         if key in presentation)
        require_exact_keys(presentation, ('zoom', 'sidebar') + optional, 'profile.presentation')
        if 'wheel_zoom' in presentation and not wheel_zoom_in_range(presentation['wheel_zoom']):
            raise ValidationError('profile.presentation.wheel_zoom must be a number '
                                  f'from {WHEEL_ZOOM_RANGE[0]} to {WHEEL_ZOOM_RANGE[1]}')
        for key in set(optional) - {'wheel_zoom'}:
            if type(presentation[key]) is not bool:
                raise ValidationError(f'profile.presentation.{key} must be a boolean')
        zoom = _bounded_int(presentation['zoom'], 'profile.presentation.zoom', 0, 10_000)
        if zoom != 0 and (zoom < 100 or zoom % 50):
            raise ValidationError('profile.presentation.zoom must be 0 (Auto) or a 50-step percent from 100')
        if require_int(presentation['sidebar'], 'profile.presentation.sidebar') not in (100, 150, 200):
            raise ValidationError('profile.presentation.sidebar must be 100, 150 or 200')
        if 'gestures' in profile or 'cursor_position' in profile:
            raise ValidationError('profile.presentation cannot combine with gestures or cursor_position')
    commands = require_array(profile.get('commands', []), 'profile.commands')
    if len(commands) > 1024:
        raise ValidationError('profile.commands exceeds 1024 rows')
    previous = 0
    reference_count = 0
    for index, value in enumerate(commands):
        label = f'profile.commands[{index}]'
        command = require_object(value, label)
        require_exact_keys(command, ('issue_after_step', 'owner', 'payload'), label)
        step = _bounded_int(command.get('issue_after_step'), f'{label}.issue_after_step', 0, 100_000)
        if step < previous or step >= ticks:
            raise ValidationError(f'{label}.issue_after_step must be ordered before the final step')
        previous = step
        if not require_string(command.get('owner'), f'{label}.owner'):
            raise ValidationError(f'{label}.owner is empty')
        # Preserve the existing serde Command payload opaquely. Rust validates
        # exact argument fields/types; this wrapper does not translate orders.
        payload = require_object(command.get('payload'), f'{label}.payload')
        variants = ORDER_VARIANTS | (PRODUCTION_VARIANTS if production_commands else frozenset())
        if len(payload) != 1 or next(iter(payload)) not in variants:
            raise ValidationError(f'{label}.payload is outside ordinary order coverage')
        references = _symbolic_requests(payload, f'{label}.payload')
        if references and schema != PROFILE_V3:
            raise ValidationError(f'{label} symbolic references require profile v3')
        reference_count += len(references)
    if reference_count > 1024:
        raise ValidationError('profile.commands exceeds 1024 symbolic references')
    if 'gestures' in profile:
        gestures = require_array(profile['gestures'], 'profile.gestures')
        if len(gestures) > 1024:
            raise ValidationError('profile.gestures exceeds 1024 rows')
        if 'cursor_position' not in profile:
            raise ValidationError('profile.gestures requires a sealed cursor_position')
        # Rust's shared tactical viewport owner applies the stricter sidebar /
        # bottom-strip bounds. The wrapper checks render coordinates here and
        # the actual tactical extent in the child receipt, without copying that
        # presentation geometry into a second owner.
        extent = tuple(_bounded_int(profile.get(key), f'profile.{key}', 1, (1 << 32) - 1)
                       for key in ('width', 'height'))
        previous = 0
        held_planning_keys = set()
        for index, value in enumerate(gestures):
            label = f'profile.gestures[{index}]'
            row = require_object(value, label)
            require_exact_keys(row, ('issue_after_step', 'gesture'), label)
            step = _bounded_int(row['issue_after_step'], f'{label}.issue_after_step', 0, 100_000)
            if step < previous or step >= ticks:
                raise ValidationError(f'{label}.issue_after_step must be ordered before the final step')
            previous = step
            _gesture(row['gesture'], f'{label}.gesture', extent)
            gesture = row['gesture']
            if gesture.get('kind') == 'key' and 'edge' in gesture:
                key = gesture['key'].upper()
                edge = gesture['edge']
                if edge == 'pressed':
                    if key in held_planning_keys:
                        raise ValidationError(f'{label} planning key already held')
                    held_planning_keys.add(key)
                else:
                    if key not in held_planning_keys:
                        raise ValidationError(f'{label} planning edge has no prior press')
                    if edge == 'released':
                        held_planning_keys.remove(key)
            if _is_quickload(row['gesture']) and not profile.get('allow_load_segments', False):
                raise ValidationError('literal quickload requires allow_load_segments')
        if held_planning_keys:
            raise ValidationError('profile ends with a planning key held')
    if 'observe_sidebar_steps' in profile:
        steps = require_array(profile['observe_sidebar_steps'], 'profile.observe_sidebar_steps')
        if len(steps) > 1024:
            raise ValidationError('profile.observe_sidebar_steps exceeds 1024 rows')
        previous = -1
        for index, value in enumerate(steps):
            step = _bounded_int(value, f'profile.observe_sidebar_steps[{index}]', 0, ticks)
            if step <= previous:
                raise ValidationError('profile.observe_sidebar_steps must be strictly increasing')
            previous = step
    owners = require_array(profile.get('observe_owners', []), 'profile.observe_owners')
    if len(owners) > 30:
        raise ValidationError('profile.observe_owners exceeds 30 Houses')
    selected = set()
    for index, value in enumerate(owners):
        owner = require_string(value, f'profile.observe_owners[{index}]')
        if not owner or owner in selected:
            raise ValidationError('profile.observe_owners has an empty or duplicate House')
        selected.add(owner)
    if 'observe_types' in profile:
        types = require_array(profile['observe_types'], 'profile.observe_types')
        if not 1 <= len(types) <= 256:
            raise ValidationError('profile.observe_types must contain 1..256 types')
        selected_types = set()
        for index, value in enumerate(types):
            name = require_string(value, f'profile.observe_types[{index}]')
            if not name or name in selected_types:
                raise ValidationError('profile.observe_types has an empty or duplicate type')
            selected_types.add(name)
    for key in ('observe_projectiles', 'observe_waves'):
        if key in profile and type(profile[key]) is not bool:
            raise ValidationError(f'profile.{key} must be a boolean')
    if 'observe_anim_types' in profile:
        names = require_array(profile['observe_anim_types'], 'profile.observe_anim_types')
        if not 1 <= len(names) <= 256:
            raise ValidationError('profile.observe_anim_types must contain 1..256 types')
        selected = set()
        for index, name in enumerate(names):
            name = require_string(name, f'profile.observe_anim_types[{index}]')
            if not name or name.translate(ASCII_UPPER) in selected:
                raise ValidationError('profile.observe_anim_types has an empty or duplicate type')
            selected.add(name.translate(ASCII_UPPER))
    if 'camera_cell' in profile:
        _coordinate(profile['camera_cell'], 'profile.camera_cell')
    if 'observe_action_line_inputs' in profile and type(profile['observe_action_line_inputs']) is not bool:
        raise ValidationError('profile.observe_action_line_inputs must be a boolean')
    if 'observe_disguise_inputs' in profile and type(profile['observe_disguise_inputs']) is not bool:
        raise ValidationError('profile.observe_disguise_inputs must be a boolean')
    for key in ('observe_lasers', 'observe_electric_bolts', 'observe_bombs', 'observe_temporal',
                'observe_cloak', 'observe_radiation_beams', 'observe_spawns',
                'observe_crates', 'observe_tooltips'):
        if key in profile and type(profile[key]) is not bool:
            raise ValidationError(f'profile.{key} must be a boolean')
    if 'observe_electric_bolt_steps' in profile:
        if profile.get('observe_electric_bolts') is not True:
            raise ValidationError('profile.observe_electric_bolt_steps requires observe_electric_bolts')
        steps = require_array(profile['observe_electric_bolt_steps'], 'profile.observe_electric_bolt_steps')
        if not 1 <= len(steps) <= MAX_OBSERVATION_SAMPLES:
            raise ValidationError('profile.observe_electric_bolt_steps must contain 1..100000 entries')
        previous = -1
        for index, step in enumerate(steps):
            previous = _bounded_int(step, f'profile.observe_electric_bolt_steps[{index}]',
                                    previous + 1, profile['ticks'])
    for key in ('observe_super_weapons', 'observe_diplomacy'):
        if key in profile and type(profile[key]) is not bool:
            raise ValidationError(f'profile.{key} must be a boolean')
    if 'cursor_position' in profile:
        position = require_array(profile['cursor_position'], 'profile.cursor_position')
        if len(position) != 2:
            raise ValidationError('profile.cursor_position must contain exactly two coordinates')
        for axis, extent in enumerate(('width', 'height')):
            dimension = _bounded_int(profile.get(extent), f'profile.{extent}', 1, (1 << 32) - 1)
            _bounded_int(position[axis], f'profile.cursor_position[{axis}]', 1, dimension - 2)
    cells = require_array(profile.get('terrain_cells', []), 'profile.terrain_cells')
    if len(cells) > 256:
        raise ValidationError('profile.terrain_cells exceeds 256 cells')
    seen = set()
    for index, value in enumerate(cells):
        cell = tuple(_coordinate(value, f'profile.terrain_cells[{index}]'))
        if cell in seen:
            raise ValidationError('profile.terrain_cells has duplicate coordinates')
        seen.add(cell)


def _target_reference(value: Any, label: str, *, navigation: bool = False) -> None:
    if value is None:
        return
    target = require_object(value, label)
    if len(target) != 1:
        raise ValidationError(f'{label} must be one tagged target reference')
    tag, payload = next(iter(target.items()))
    if navigation:
        payload = require_object(payload, label)
        if tag in ('Cell', 'Deck'):
            require_exact_keys(payload, ('rx', 'ry', 'level') if tag == 'Deck' else ('rx', 'ry'), label)
            _coordinate([payload['rx'], payload['ry']], label)
            if tag == 'Deck':
                # Explicit bridge deck heights follow map::bridge_spans::DECK_LEVELS.
                _bounded_int(payload['level'], f'{label}.level', 4, 127)
        elif tag == 'Object':
            require_exact_keys(payload, ('id',), label)
            _bounded_int(payload['id'], label, 1, (1 << 64) - 1)
        else:
            raise ValidationError(f'{label} has an unknown navigation reference tag')
    elif tag == 'Cell':
        _coordinate(payload, label)
    elif tag == 'Entity':
        _bounded_int(payload, label, 1, (1 << 64) - 1)
    else:
        raise ValidationError(f'{label} has an unknown target reference tag')


def _timer(value: Any, label: str, *, remaining: bool = False) -> None:
    timer = require_object(value, label)
    require_exact_keys(timer, ('start_frame', 'duration', *(('remaining',) if remaining else ())), label)
    for key in timer:
        _bounded_int(timer[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)


def _building(value: Any, label: str) -> int:
    building = require_object(value, label)
    keys = ('body_state', 'queued_body_state', 'construction_control',
            'stage', 'ready_latch', 'actually_placed', 'last_operational', 'animation_slots')
    # Optional complete extension preserves previously sealed building captures.
    if 'voxel_gun' in building:
        keys += ('voxel_gun',)
        gun = require_object(building['voxel_gun'], f'{label}.voxel_gun')
        require_exact_keys(gun, ('facing', 'elevation', 'hva_counter', 'recoil', 'recoil_active'), f'{label}.voxel_gun')
        for key in ('facing', 'elevation'):
            _bounded_int(gun[key], f'{label}.voxel_gun.{key}', 0, 65535)
        _bounded_int(gun['hva_counter'], f'{label}.voxel_gun.hva_counter', -(1 << 31), (1 << 31) - 1)
        travel = require_array(gun['recoil'], f'{label}.voxel_gun.recoil')
        if len(travel) != 2 or any(type(v) not in (int, float) or not math.isfinite(v) for v in travel):
            raise ValidationError(f'{label}.voxel_gun.recoil must contain two finite numbers')
        if type(gun['recoil_active']) is not bool:
            raise ValidationError(f'{label}.voxel_gun.recoil_active must be boolean')
    require_exact_keys(building, keys, label)
    for key in ('body_state', 'queued_body_state'):
        if building[key] is not None:
            _bounded_int(building[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    control = require_array(building['construction_control'], f'{label}.construction_control')
    if len(control) != 3:
        raise ValidationError(f'{label}.construction_control must have exactly three entries')
    for index, number in enumerate(control):
        _bounded_int(number, f'{label}.construction_control[{index}]', -(1 << 31), (1 << 31) - 1)
    stage = require_object(building['stage'], f'{label}.stage')
    require_exact_keys(stage, ('value', 'changed', 'timer', 'rate', 'increment'), f'{label}.stage')
    for key in ('value', 'rate', 'increment'):
        _bounded_int(stage[key], f'{label}.stage.{key}', -(1 << 31), (1 << 31) - 1)
    _bounded_int(stage['changed'], f'{label}.stage.changed', 0, 255)
    _timer(stage['timer'], f'{label}.stage.timer')
    _bounded_int(building['ready_latch'], f'{label}.ready_latch', 0, 255)
    for key in ('actually_placed', 'last_operational'):
        if type(building[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')
    slots = require_array(building['animation_slots'], f'{label}.animation_slots')
    previous = -1
    for index, value in enumerate(slots):
        slot_label = f'{label}.animation_slots[{index}]'
        slot = require_object(value, slot_label)
        require_exact_keys(slot, ('slot', 'anim_id', 'animation'), slot_label)
        number = _bounded_int(slot['slot'], f'{slot_label}.slot', 0, 20)
        if number <= previous:
            raise ValidationError(f'{slot_label}.slot is repeated or out of order')
        previous = number
        identity = _bounded_int(slot['anim_id'], f'{slot_label}.anim_id', 1, (1 << 64) - 1)
        if slot['animation'] is None:
            continue  # A retained slot with no live Anim is explicit evidence.
        anim_label = f'{slot_label}.animation'
        anim = require_object(slot['animation'], anim_label)
        require_exact_keys(anim, ('stable_id', 'native_id', 'type_id', 'interned_type_id',
                                 'physical_leptons', 'in_logic_vector', 'owner_entity',
                                 'building_slot', 'runtime'), anim_label)
        require_value(anim['stable_id'], identity, f'{anim_label}.stable_id')
        _bounded_int(anim['native_id'], f'{anim_label}.native_id', -(1 << 31), (1 << 31) - 1)
        if not require_string(anim['type_id'], f'{anim_label}.type_id'):
            raise ValidationError(f'{anim_label}.type_id is empty')
        _bounded_int(anim['interned_type_id'], f'{anim_label}.interned_type_id', 0, (1 << 32) - 1)
        _coordinate(anim['physical_leptons'], f'{anim_label}.physical_leptons', leptons=True)
        if type(anim['in_logic_vector']) is not bool:
            raise ValidationError(f'{anim_label}.in_logic_vector must be a boolean')
        if anim['owner_entity'] is not None:
            _bounded_int(anim['owner_entity'], f'{anim_label}.owner_entity', 1, (1 << 64) - 1)
        if anim['building_slot'] is not None:
            owner_slot = require_array(anim['building_slot'], f'{anim_label}.building_slot')
            if len(owner_slot) != 2:
                raise ValidationError(f'{anim_label}.building_slot must contain owner and slot')
            _bounded_int(owner_slot[0], f'{anim_label}.building_slot[0]', 1, (1 << 64) - 1)
            _bounded_int(owner_slot[1], f'{anim_label}.building_slot[1]', 0, 20)
        _animation_runtime(anim['runtime'], f'{anim_label}.runtime')
    return len(slots)


def _animation_runtime(value: Any, label: str) -> None:
    runtime = require_object(value, label)
    booleans = ('first_ai_guard', 'constructor_reverse', 'inactive', 'paused')
    # A missing flag in an older capture must remain distinct from False.
    booleans += tuple(key for key in ('temporal_paused', 'is_veins') if key in runtime)
    require_exact_keys(runtime, ('current_frame', 'frame_step', 'delay_remaining', 'rate_reload',
                                 'frame_timer', 'loop_remaining', *booleans), label)
    for key in ('current_frame', 'frame_step'):
        _bounded_int(runtime[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    for key in ('delay_remaining', 'rate_reload'):
        _bounded_int(runtime[key], f'{label}.{key}', 0, (1 << 16) - 1)
    _bounded_int(runtime['loop_remaining'], f'{label}.loop_remaining', 0, 255)
    _timer(runtime['frame_timer'], f'{label}.frame_timer')
    for key in booleans:
        if type(runtime[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')


def _rule_types(value: Any) -> None:
    for index, value in enumerate(require_array(value, 'observations.rule_types')):
        label = f'observations.rule_types[{index}]'
        row = require_object(value, label)
        require_exact_keys(row, ('type_id', 'interned_id', 'category'), label)
        if not require_string(row['type_id'], f'{label}.type_id'):
            raise ValidationError(f'{label}.type_id is empty')
        _bounded_int(row['interned_id'], f'{label}.interned_id', 0, (1 << 32) - 1)
        if row['category'] not in ('Infantry', 'Unit', 'Aircraft', 'Structure'):
            raise ValidationError(f'{label}.category is unknown')


def _unit(value: Any, label: str) -> None:
    unit = require_object(value, label)
    keys = ('deployed_6e0', 'deploying_6e1', 'undeploying_6e2',
            'landing_for_deploy_134', 'deploy_anim_130', 'stage_f8', 'body_counter_538')
    # The paired selection extension preserves older sealed unit receipts.
    selection = ('current_weapon_138', 'current_turret_124')
    if any(key in unit for key in selection):
        keys += selection
        for key in selection:
            _bounded_int(unit.get(key), f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    require_exact_keys(unit, keys, label)
    for key in ('deployed_6e0', 'deploying_6e1', 'undeploying_6e2'):
        _bounded_int(unit[key], f'{label}.{key}', 0, 255)
    if type(unit['landing_for_deploy_134']) is not bool:
        raise ValidationError(f'{label}.landing_for_deploy_134 must be a boolean')
    _bounded_int(unit['stage_f8'], f'{label}.stage_f8', -(1 << 31), (1 << 31) - 1)
    _bounded_int(unit['body_counter_538'], f'{label}.body_counter_538', 0, (1 << 32) - 1)
    if unit['deploy_anim_130'] is None:
        return
    anim_label = f'{label}.deploy_anim_130'
    anim = require_object(unit['deploy_anim_130'], anim_label)
    require_exact_keys(anim, ('stable_id', 'live'), anim_label)
    _bounded_int(anim['stable_id'], f'{anim_label}.stable_id', 1, (1 << 64) - 1)
    if anim['live'] is None:
        return  # A retained identity with no live Anim remains an observation.
    live_label = f'{anim_label}.live'
    live = require_object(anim['live'], live_label)
    require_exact_keys(live, ('type_id', 'frame', 'owner_entity'), live_label)
    if not require_string(live['type_id'], f'{live_label}.type_id'):
        raise ValidationError(f'{live_label}.type_id is empty')
    _bounded_int(live['frame'], f'{live_label}.frame', -(1 << 31), (1 << 31) - 1)
    if live['owner_entity'] is not None:
        _bounded_int(live['owner_entity'], f'{live_label}.owner_entity', 1, (1 << 64) - 1)


def _docking_state(actor: Mapping[str, Any], label: str) -> None:
    radio = require_object(actor['radio'], f'{label}.radio')
    require_exact_keys(radio, ('contacts', 'dock_entered_with'), f'{label}.radio')
    contacts = require_array(radio['contacts'], f'{label}.radio.contacts')
    if not contacts:
        raise ValidationError(f'{label}.radio.contacts must retain at least one slot')
    for index, identity in enumerate(contacts):
        if identity is not None:
            _bounded_int(identity, f'{label}.radio.contacts[{index}]', 1, (1 << 64) - 1)
    if radio['dock_entered_with'] is not None:
        _bounded_int(radio['dock_entered_with'], f'{label}.radio.dock_entered_with', 1, (1 << 64) - 1)
    miner = actor['miner']
    if miner is None:
        return
    miner = require_object(miner, f'{label}.miner')
    require_exact_keys(miner, ('cargo_bales', 'capacity_bales', 'unload_active', 'harvesting'),
                       f'{label}.miner')
    _bounded_int(miner['cargo_bales'], f'{label}.miner.cargo_bales', 0, (1 << 64) - 1)
    _bounded_int(miner['capacity_bales'], f'{label}.miner.capacity_bales', 0, (1 << 16) - 1)
    for key in ('unload_active', 'harvesting'):
        if type(miner[key]) is not bool:
            raise ValidationError(f'{label}.miner.{key} must be a boolean')


def _jumpjet_params(value: Any, label: str) -> None:
    params = require_object(value, label)
    signed = ('turn_rate', 'speed', 'height', 'deviation')
    unsigned = ('climb_bits', 'crash_bits', 'accel_bits', 'wobbles_bits')
    flags = ('no_wobbles',)
    # The three Phobos switches arrived together. CrashROT appeared later.
    switches = ('climb_ignore_building', 'rotate_on_crash', 'allow_layer_deviation')
    if 'crash_rot' in params or any(key in params for key in switches):
        flags += switches
    if 'crash_rot' in params:
        signed += ('crash_rot',)
    require_exact_keys(params, signed + unsigned + flags, label)
    for key in signed:
        _bounded_int(params[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    for key in unsigned:
        _bounded_int(params[key], f'{label}.{key}', 0, (1 << 32) - 1)
    for key in flags:
        if type(params[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')


def _jumpjet(value: Any, label: str) -> None:
    if value is None:
        return
    runtime = require_object(value, label)
    require_exact_keys(runtime, ('destination_leptons', 'moving', 'phase', 'landing_latched',
                                 'params', 'flight'), label)
    _coordinate(runtime['destination_leptons'], f'{label}.destination_leptons', leptons=True)
    _bounded_int(runtime['phase'], f'{label}.phase', -(1 << 31), (1 << 31) - 1)
    for key in ('moving', 'landing_latched'):
        if type(runtime[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')
    _jumpjet_params(runtime['params'], f'{label}.params')
    flight = require_object(runtime['flight'], f'{label}.flight')
    require_exact_keys(flight, ('facing', 'current_speed_bits', 'target_speed_bits',
                                'target_height', 'bob_phase_bits'), f'{label}.flight')
    for key in ('current_speed_bits', 'target_speed_bits', 'bob_phase_bits'):
        _bounded_int(flight[key], f'{label}.flight.{key}', 0, (1 << 64) - 1)
    _bounded_int(flight['target_height'], f'{label}.flight.target_height',
                 -(1 << 31), (1 << 31) - 1)
    facing = require_object(flight['facing'], f'{label}.flight.facing')
    require_exact_keys(facing, ('current', 'prev', 'start_frame', 'duration_frames',
                                'rot_per_frame'), f'{label}.flight.facing')
    for key in ('current', 'prev', 'duration_frames', 'rot_per_frame'):
        _bounded_int(facing[key], f'{label}.flight.facing.{key}', 0, (1 << 16) - 1)
    if facing['start_frame'] is not None:
        _bounded_int(facing['start_frame'], f'{label}.flight.facing.start_frame',
                     0, (1 << 32) - 1)


def _foot_air(value: Any, label: str) -> None:
    air = require_object(value, label)
    holders = ('current_cell_slot_holder', 'tracker_cell_slot_holder', 'slot_cell_slot_holder')
    require_exact_keys(air, ('tracker_cell_560', 'slot_cell_564', 'spatial_bucket',
                             'spatial_enter_order', *holders), label)
    for key in ('tracker_cell_560', 'slot_cell_564'):
        _coordinate(air[key], f'{label}.{key}', packed_cell=True)
    if air['spatial_bucket'] is not None:
        _bounded_int(air['spatial_bucket'], f'{label}.spatial_bucket', 0, (1 << 16) - 1)
    _bounded_int(air['spatial_enter_order'], f'{label}.spatial_enter_order', 0, (1 << 64) - 1)
    for key in holders:
        if air[key] is not None:
            _bounded_int(air[key], f'{label}.{key}', 1, (1 << 64) - 1)


def _houses(value: Any, owners: list[str], label: str, super_weapons: bool = False,
            diplomacy: bool = False) -> int:
    houses = require_array(value, label)
    indexed = any(isinstance(row, dict) and 'house_index' in row for row in houses)
    if indexed and not all(isinstance(row, dict) and 'house_index' in row for row in houses):
        raise ValidationError(f'{label} must carry house_index on every row or on none')
    rows: list[tuple[Any, str]] = []
    if indexed:
        # A stored House name can match several [Houses] entries; the optional
        # house_index tells those rows apart while legacy captures without it
        # still carry exactly one row per requested owner.
        cursor = 0
        for owner in owners:
            start = cursor
            while cursor < len(houses):
                row = houses[cursor]
                if not isinstance(row, dict) or row.get('owner') != owner:
                    break
                rows.append((row, owner))
                cursor += 1
            if cursor == start:
                raise ValidationError(f'{label} is missing a row for requested House {owner!r}')
        if cursor != len(houses):
            raise ValidationError(f'{label} has an unexpected or out-of-order House row')
    else:
        if len(houses) != len(owners):
            raise ValidationError(f'{label} must contain one row per requested House')
        rows = list(zip(houses, owners))
    count = len(houses)
    seen_indices: set[int] = set()
    for index, (value, owner) in enumerate(rows):
        row_label = f'{label}[{index}]'
        house = require_object(value, row_label)
        keys = ('owner', *(('house_index',) if indexed else ()), 'economy',
                *(('super_weapons',) if super_weapons else ()),
                *(('diplomacy',) if diplomacy else ()))
        require_exact_keys(house, keys, row_label)
        require_value(house['owner'], owner, f'{row_label}.owner')
        if indexed:
            if house['economy'] is None:
                if house['house_index'] is not None:
                    raise ValidationError(f'{row_label}.house_index must be null when economy is null')
            else:
                house_index = _bounded_int(house['house_index'], f'{row_label}.house_index',
                                           0, (1 << 32) - 1)
                if house_index in seen_indices:
                    raise ValidationError(f'{row_label}.house_index repeats an observed House')
                seen_indices.add(house_index)
        if house['economy'] is not None:
            economy = require_object(house['economy'], f'{row_label}.economy')
            require_exact_keys(economy, ('credits', 'spent_credits', 'score'),
                               f'{row_label}.economy')
            for key in economy:
                _bounded_int(economy[key], f'{row_label}.economy.{key}', -(1 << 31), (1 << 31) - 1)
        if super_weapons:
            count += _super_weapons(house['super_weapons'], f'{row_label}.super_weapons')
        if diplomacy:
            duplicate_owner = sum(1 for _, row_owner in rows if row_owner == owner) > 1
            count += _diplomacy(house['diplomacy'], owner, f'{row_label}.diplomacy',
                                allow_same_name=duplicate_owner)
    return count


def _diplomacy(value: Any, owner: str, label: str, *, allow_same_name: bool = False) -> int:
    """A House's allies by its own mask and its anger's enemy, by House name."""
    diplomacy = require_object(value, label)
    require_exact_keys(diplomacy, ('allies', 'enemy'), label)
    own = owner.translate(ASCII_UPPER)
    seen = set() if allow_same_name else {own}
    allies = require_array(diplomacy['allies'], f'{label}.allies')
    for index, ally in enumerate(allies):
        name = require_string(ally, f'{label}.allies[{index}]').translate(ASCII_UPPER)
        if not name or name in seen:
            raise ValidationError(f'{label}.allies[{index}] is empty, repeated or the House itself')
        seen.add(name)
    if diplomacy['enemy'] is not None:
        enemy = require_string(diplomacy['enemy'], f'{label}.enemy').translate(ASCII_UPPER)
        if not enemy or (enemy == own and not allow_same_name):
            raise ValidationError(f'{label}.enemy is empty or the House itself')
    return len(allies)


def _super_weapons(value: Any, label: str) -> int:
    rows = require_array(value, label)
    previous = -1
    for index, value in enumerate(rows):
        row_label = f'{label}[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('type', 'interned_id', 'granted', 'ready', 'on_hold', 'charge_start',
                                 'charge_duration', 'remaining', 'fade_countdown', 'fade_coords'),
                           row_label)
        if not require_string(row['type'], f'{row_label}.type'):
            raise ValidationError(f'{row_label}.type is empty')
        identity = _bounded_int(row['interned_id'], f'{row_label}.interned_id', 0, (1 << 32) - 1)
        if identity <= previous:
            raise ValidationError(f'{row_label}.interned_id is repeated or out of order')
        previous = identity
        for key in ('granted', 'ready', 'on_hold'):
            if type(row[key]) is not bool:
                raise ValidationError(f'{row_label}.{key} must be a boolean')
        for key in ('charge_start', 'charge_duration', 'remaining', 'fade_countdown'):
            _bounded_int(row[key], f'{row_label}.{key}', -(1 << 31), (1 << 31) - 1)
        coords = require_array(row['fade_coords'], f'{row_label}.fade_coords')
        if len(coords) != 3:
            raise ValidationError(f'{row_label}.fade_coords must hold three coordinates')
        for axis, coord in enumerate(coords):
            _bounded_int(coord, f'{row_label}.fade_coords[{axis}]', -(1 << 31), (1 << 31) - 1)
    return len(rows)


def _action_line_inputs(value: Any, category: str, label: str) -> None:
    if category == 'Structure':
        require_value(value, None, label)
        return
    inputs = require_object(value, label)
    require_exact_keys(inputs, ('body_facing', 'turret_facing', 'locomotor', 'is_moving',
                               'applied_speed_fraction_fixed_bits', 'crate_speed_multiplier_f64_bits',
                               'house_speed_bonus_f32_bits', 'current_speed', 'veterancy',
                               'current_weapon', 'turret_offset', 'rocking_angles_fixed_bits'), label)
    _bounded_int(inputs['body_facing'], f'{label}.body_facing', 0, (1 << 16) - 1)
    if inputs['turret_facing'] is not None:
        _bounded_int(inputs['turret_facing'], f'{label}.turret_facing', 0, (1 << 16) - 1)
    if inputs['locomotor'] not in (None, 'Drive', 'Hover', 'Walk', 'Fly', 'Teleport', 'Ship', 'Jumpjet', 'Rocket'):
        raise ValidationError(f'{label}.locomotor is unknown')
    if inputs['is_moving'] is not None and type(inputs['is_moving']) is not bool:
        raise ValidationError(f'{label}.is_moving must be boolean or null')
    _bounded_int(inputs['applied_speed_fraction_fixed_bits'],
                 f'{label}.applied_speed_fraction_fixed_bits', 0, 1 << 16)
    _bounded_int(inputs['crate_speed_multiplier_f64_bits'],
                 f'{label}.crate_speed_multiplier_f64_bits', 0, (1 << 64) - 1)
    _bounded_int(inputs['house_speed_bonus_f32_bits'],
                 f'{label}.house_speed_bonus_f32_bits', 0, (1 << 32) - 1)
    _bounded_int(inputs['veterancy'], f'{label}.veterancy', 0, (1 << 16) - 1)
    for key in ('current_speed', 'turret_offset'):
        _bounded_int(inputs[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    if inputs['current_weapon'] is not None and not require_string(inputs['current_weapon'], f'{label}.current_weapon'):
        raise ValidationError(f'{label}.current_weapon is empty')
    if inputs['rocking_angles_fixed_bits'] is not None:
        angles = require_array(inputs['rocking_angles_fixed_bits'], f'{label}.rocking_angles_fixed_bits')
        if len(angles) != 2:
            raise ValidationError(f'{label}.rocking_angles_fixed_bits must contain two angles')
        for index, bits in enumerate(angles):
            _bounded_int(bits, f'{label}.rocking_angles_fixed_bits[{index}]', -(1 << 31), (1 << 31) - 1)


def _cloak(value: Any, label: str, *, runtime: bool = False) -> None:
    if value is None:
        return
    cloak = require_object(value, label)
    require_exact_keys(cloak, ('state_i32', 'progress_i32', 'cloaking_stages_i32',
                         'voxel', 'no_shadow', *(('runtime',) if runtime else ())), label)
    for key in ('state_i32', 'progress_i32', 'cloaking_stages_i32'):
        _bounded_int(cloak[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    for key in ('voxel', 'no_shadow'):
        if type(cloak[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')
    if runtime:
        row = require_object(cloak['runtime'], f'{label}.runtime')
        require_exact_keys(row, ('in_playfield', 'step_delta_i32', 'step_speed_i32',
                                 'step_timer', 'recloak_delay'), f'{label}.runtime')
        if type(row['in_playfield']) is not bool:
            raise ValidationError(f'{label}.runtime.in_playfield must be boolean')
        for key in ('step_delta_i32', 'step_speed_i32'):
            _bounded_int(row[key], f'{label}.runtime.{key}', -(1 << 31), (1 << 31) - 1)
        for key in ('step_timer', 'recloak_delay'):
            _timer(row[key], f'{label}.runtime.{key}', remaining=True)


def _disguise_inputs(value: Any, category: str, label: str) -> None:
    if value is None:
        return
    row = require_object(value, label)
    require_exact_keys(row, ('active', 'creation_frame', 'type_id', 'house',
                             'reveal_start', 'reveal_duration', 'draw'), label)
    if type(row['active']) is not bool:
        raise ValidationError(f'{label}.active must be a boolean')
    _bounded_int(row['creation_frame'], f'{label}.creation_frame', 0, (1 << 32) - 1)
    for key in ('reveal_start', 'reveal_duration'):
        _bounded_int(row[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    for key in ('type_id', 'house'):
        if row[key] is not None and not require_string(row[key], f'{label}.{key}'):
            raise ValidationError(f'{label}.{key} must be nonempty or null')
    if category != 'Unit':
        require_value(row['draw'], None, f'{label}.draw')
        return
    draw = require_object(row['draw'], f'{label}.draw')
    require_exact_keys(draw, ('type_id', 'voxel', 'shp_frame', 'terrain_pair_available',
                             'draw_state_visible', 'native_selector_bits'), f'{label}.draw')
    if not require_string(draw['type_id'], f'{label}.draw.type_id'):
        raise ValidationError(f'{label}.draw.type_id must be nonempty')
    for key in ('voxel', 'terrain_pair_available', 'draw_state_visible'):
        if type(draw[key]) is not bool:
            raise ValidationError(f'{label}.draw.{key} must be a boolean')
    if draw['shp_frame'] is not None:
        _bounded_int(draw['shp_frame'], f'{label}.draw.shp_frame', 0, 65535)
    _bounded_int(draw['native_selector_bits'], f'{label}.draw.native_selector_bits', 0, 14)


def _prism(value: Any, category: str, label: str) -> None:
    if category != 'Structure':
        require_value(value, None, label)
        return
    row = require_object(value, label)
    require_exact_keys(row, ('support_count', 'pending', 'rearm'), label)
    _bounded_int(row['support_count'], f'{label}.support_count', -(1 << 31), (1 << 31) - 1)
    rearm = require_object(row['rearm'], f'{label}.rearm')
    require_exact_keys(rearm, ('start', 'duration', 'remaining'), f'{label}.rearm')
    for key in rearm:
        _bounded_int(rearm[key], f'{label}.rearm.{key}', -(1 << 31), (1 << 31) - 1)
    if row['pending'] is not None:
        pending = require_object(row['pending'], f'{label}.pending')
        require_exact_keys(pending, ('mode', 'payload', 'remaining'), f'{label}.pending')
        mode = _bounded_int(pending['mode'], f'{label}.pending.mode', 1, 2)
        _bounded_int(pending['remaining'], f'{label}.pending.remaining', -(1 << 31), (1 << 31) - 1)
        payload = require_object(pending['payload'], f'{label}.pending.payload')
        require_exact_keys(payload, ('weapon',) if mode == 1 else ('to',), f'{label}.pending.payload')
        if mode == 1:
            if payload['weapon'] not in ('Primary', 'Secondary'):
                raise ValidationError(f'{label}.pending.payload.weapon is unknown')
        else:
            _coordinate(payload['to'], f'{label}.pending.payload.to', leptons=True)


def _detail(value: Any, label: str) -> None:
    detail = require_object(value, label)
    require_exact_keys(detail, ('frame_rate', 'minimum', 'buffer', 'reduced', 'logic_visits',
                                'sample_start', 'sample_duration', 'initialized'), f'{label}')
    for key in ('frame_rate', 'minimum', 'buffer', 'logic_visits'):
        _bounded_int(detail[key], f'{label}.{key}', 0, (1 << 32) - 1)
    for key in ('sample_start', 'sample_duration'):
        _bounded_int(detail[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    for key in ('reduced', 'initialized'):
        if type(detail[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')


def _lasers(value: Any, label: str, *, disk_laser_state: bool = True) -> int:
    snapshot = require_object(value, label)
    # The current policy requires both owners; historical policies retain the
    # beam-only schema rather than manufacturing empty delayed-shot evidence.
    require_exact_keys(snapshot, ('detail', 'live', *(('disk_shots',) if disk_laser_state else ())), label)
    _detail(snapshot['detail'], f'{label}.detail')
    live = require_array(snapshot['live'], f'{label}.live')
    for index, value in enumerate(live):
        beam_label = f'{label}.live[{index}]'
        beam = require_object(value, beam_label)
        require_exact_keys(beam, ('birth_frame', 'from', 'to', 'z_adjust', 'width', 'supported',
                                 'house_color', 'rgb', 'duration', 'age', 'timer_start',
                                 'timer_duration',
                                 *(('outer', 'spread', 'fade_end_bits') if disk_laser_state else ())), beam_label)
        for key in ('birth_frame', 'z_adjust', 'width', 'duration', 'age', 'timer_start', 'timer_duration'):
            _bounded_int(beam[key], f'{beam_label}.{key}', -(1 << 31), (1 << 31) - 1)
        for key in ('from', 'to'):
            _coordinate(beam[key], f'{beam_label}.{key}', leptons=True)
        for key in ('supported', 'house_color'):
            if type(beam[key]) is not bool:
                raise ValidationError(f'{beam_label}.{key} must be a boolean')
        for key in ('rgb', *(('outer', 'spread') if disk_laser_state else ())):
            channels = require_array(beam[key], f'{beam_label}.{key}')
            if len(channels) != 3:
                raise ValidationError(f'{beam_label}.{key} must contain three channels')
            for channel, value in enumerate(channels):
                _bounded_int(value, f'{beam_label}.{key}[{channel}]', 0, 255)
        if disk_laser_state:
            _bounded_int(beam['fade_end_bits'], f'{beam_label}.fade_end_bits', 0, (1 << 32) - 1)
    shots = require_array(snapshot['disk_shots'], f'{label}.disk_shots') if disk_laser_state else []
    previous = 0
    for index, value in enumerate(shots):
        shot_label = f'{label}.disk_shots[{index}]'
        shot = require_object(value, shot_label)
        require_exact_keys(shot, ('id', 'source', 'target', 'weapon', 'countdown', 'start', 'step',
                                 'damage'), shot_label)
        identity = _bounded_int(shot['id'], f'{shot_label}.id', 1, (1 << 64) - 1)
        if identity <= previous:
            raise ValidationError(f'{label}.disk_shots must have unique increasing IDs')
        previous = identity
        if shot['source'] is not None:
            _bounded_int(shot['source'], f'{shot_label}.source', 1, (1 << 64) - 1)
        _target_reference(shot['target'], f'{shot_label}.target')
        if shot['weapon'] is not None and not require_string(shot['weapon'], f'{shot_label}.weapon'):
            raise ValidationError(f'{shot_label}.weapon must be nonempty or null')
        _bounded_int(shot['countdown'], f'{shot_label}.countdown', -(1 << 31), 1)
        _bounded_int(shot['start'], f'{shot_label}.start', 0, 15)
        _bounded_int(shot['step'], f'{shot_label}.step', 0, 8)
        _bounded_int(shot['damage'], f'{shot_label}.damage', -(1 << 31), (1 << 31) - 1)
    return 1 + len(live) + len(shots)


def _observes_electric_step(profile: Mapping[str, Any], step: int) -> bool:
    if profile.get('observe_electric_bolts') is not True:
        return False
    if 'observe_electric_bolt_steps' not in profile:
        return True
    steps = profile['observe_electric_bolt_steps']
    index = bisect_left(steps, step)
    return index < len(steps) and steps[index] == step


def _electric_bolts(value: Any, label: str) -> int:
    snapshot = require_object(value, label)
    require_exact_keys(snapshot, ('detail', 'live', 'lights', 'particle_systems', 'native_id_cursor', 'rng',
                                 *(('game_detail_level',) if 'game_detail_level' in snapshot else ())), label)
    _detail(snapshot['detail'], f'{label}.detail')
    if 'game_detail_level' in snapshot:
        _bounded_int(snapshot['game_detail_level'], f'{label}.game_detail_level', 0, (1 << 32) - 1)
    _bounded_int(snapshot['native_id_cursor'], f'{label}.native_id_cursor', 0, (1 << 32) - 1)
    rng = require_object(snapshot['rng'], f'{label}.rng')
    require_exact_keys(rng, ('main', 'scenario', 'mapgen'), f'{label}.rng')
    for name, stream in rng.items():
        at = f'{label}.rng.{name}'
        stream = require_object(stream, at)
        require_exact_keys(stream, ('disabled', 'index_a', 'index_b', 'words'), at)
        _bounded_int(stream['disabled'], f'{at}.disabled', 0, 255)
        for key in ('index_a', 'index_b'):
            _bounded_int(stream[key], f'{at}.{key}', 0, 249)
        words = require_array(stream['words'], f'{at}.words')
        if len(words) != 250:
            raise ValidationError(f'{at}.words must contain all 250 native words')
        for word in words:
            _bounded_int(word, f'{at}.word', 0, (1 << 32) - 1)
    live = require_array(snapshot['live'], f'{label}.live')
    for index, value in enumerate(live):
        at = f'{label}.live[{index}]'
        bolt = require_object(value, at)
        require_exact_keys(bolt, ('birth_frame', 'from', 'to', 'z_adjust', 'alternate_color', 'phase', 'decay'), at)
        for key in ('birth_frame', 'z_adjust', 'phase', 'decay'):
            _bounded_int(bolt[key], f'{at}.{key}', -(1 << 31), (1 << 31) - 1)
        for key in ('from', 'to'):
            _coordinate(bolt[key], f'{at}.{key}', leptons=True)
        if type(bolt['alternate_color']) is not bool:
            raise ValidationError(f'{at}.alternate_color must be a boolean')
    lights = require_array(snapshot['lights'], f'{label}.lights')
    for index, value in enumerate(lights):
        at = f'{label}.lights[{index}]'
        light = require_object(value, at)
        require_exact_keys(light, ('coord', 'stage', 'base_size', 'flags', 'surface_index'), at)
        _coordinate(light['coord'], f'{at}.coord', leptons=True)
        _bounded_int(light['stage'], f'{at}.stage', 0, 79)
        _bounded_int(light['flags'], f'{at}.flags', 0, (1 << 32) - 1)
        for key in ('base_size', 'surface_index'):
            _bounded_int(light[key], f'{at}.{key}', -(1 << 31), (1 << 31) - 1)
    systems = require_array(snapshot['particle_systems'], f'{label}.particle_systems')
    count = 4 + len(live) + len(lights) + len(systems)
    previous = 0
    particle_identities = set()
    for index, value in enumerate(systems):
        at = f'{label}.particle_systems[{index}]'
        system = require_object(value, at)
        require_exact_keys(system, ('stable_id', 'native_id', 'type_id', 'coord', 'lifetime', 'spawn_frames',
                                   'done_spawning', 'in_logic_vector', 'owner_entity', 'attached_entity', 'particles',
                                   *(('spawn_timer_bits',) if 'spawn_timer_bits' in system else ()),
                                   *(('in_limbo',) if 'in_limbo' in system else ()),
                                   *(('display_layer',) if 'display_layer' in system else ())), at)
        previous = _bounded_int(system['stable_id'], f'{at}.stable_id', previous + 1, (1 << 64) - 1)
        for key in ('native_id', 'lifetime', 'spawn_frames'):
            _bounded_int(system[key], f'{at}.{key}', -(1 << 31), (1 << 31) - 1)
        if 'spawn_timer_bits' in system:
            _bounded_int(system['spawn_timer_bits'], f'{at}.spawn_timer_bits', 0, (1 << 32) - 1)
        if 'in_limbo' in system and type(system['in_limbo']) is not bool:
            raise ValidationError(f'{at}.in_limbo must be a boolean')
        if system.get('display_layer') is not None:
            _bounded_int(system['display_layer'], f'{at}.display_layer', 0, 4)
        require_string(system['type_id'], f'{at}.type_id')
        _coordinate(system['coord'], f'{at}.coord', leptons=True)
        for key in ('done_spawning', 'in_logic_vector'):
            if type(system[key]) is not bool:
                raise ValidationError(f'{at}.{key} must be a boolean')
        for key in ('owner_entity', 'attached_entity'):
            if system[key] is not None:
                _bounded_int(system[key], f'{at}.{key}', 1, (1 << 64) - 1)
        particles = require_array(system['particles'], f'{at}.particles')
        count += len(particles)
        for index, value in enumerate(particles):
            row = f'{at}.particles[{index}]'
            particle = require_object(value, row)
            # Additive production projections preserve historical sealed receipts.
            # A missing extension supplies no velocity, drift or animation state.
            fields = ('stable_id', 'display_layer', 'velocity_bits', 'origin', 'drift',
                      'animation_state', 'state_ai_advance', 'translucency')
            extended = any(key in particle for key in fields)
            require_exact_keys(particle, ('native_id', 'type_id', 'coord', 'lifetime', 'damage_counter',
                                         'marked_for_deletion', *(fields if extended else ())), row)
            _bounded_int(particle['native_id'], f'{row}.native_id', -(1 << 31), (1 << 31) - 1)
            for key in ('lifetime', 'damage_counter'):
                _bounded_int(particle[key], f'{row}.{key}', -(1 << 15), (1 << 15) - 1)
            require_string(particle['type_id'], f'{row}.type_id')
            _coordinate(particle['coord'], f'{row}.coord', leptons=True)
            if type(particle['marked_for_deletion']) is not bool:
                raise ValidationError(f'{row}.marked_for_deletion must be a boolean')
            if extended:
                _bounded_int(particle['stable_id'], f'{row}.stable_id', 1, (1 << 64) - 1)
                if particle['stable_id'] in particle_identities:
                    raise ValidationError(f'{row}.stable_id repeats an owned particle identity')
                particle_identities.add(particle['stable_id'])
                if particle['display_layer'] is not None:
                    _bounded_int(particle['display_layer'], f'{row}.display_layer', 0, 4)
                _bounded_int(particle['velocity_bits'], f'{row}.velocity_bits', 0, (1 << 32) - 1)
                for key in ('origin', 'drift'):
                    _coordinate(particle[key], f'{row}.{key}', leptons=True)
                for key in ('animation_state', 'state_ai_advance', 'translucency'):
                    _bounded_int(particle[key], f'{row}.{key}', 0, 255)
    return count


def _particle_draws(value: Any, label: str) -> int:
    """Validate actual builder pieces; never reconstruct draw choices or pixels."""
    rows = require_array(value, label)
    seen = set()
    for index, value in enumerate(rows):
        at = f'{label}[{index}]'
        row = require_object(value, at)
        require_exact_keys(row, ('system_id', 'particle_id', 'particle_native_id', 'display_layer', 'display_order',
                                 'image', 'frame', 'atlas_page', 'source_palette', 'position', 'size',
                                 'uv_origin', 'uv_size', 'native_flags', 'z_adjust', 'z_gradient',
                                 'palette_light', 'render_z'), at)
        _bounded_int(row['system_id'], f'{at}.system_id', 1, (1 << 64) - 1)
        _bounded_int(row['particle_id'], f'{at}.particle_id', 1, (1 << 64) - 1)
        _bounded_int(row['particle_native_id'], f'{at}.particle_native_id', -(1 << 31), (1 << 31) - 1)
        identity = row['particle_id']
        if identity in seen:
            raise ValidationError(f'{at} repeats a particle draw identity')
        seen.add(identity)
        _bounded_int(row['display_layer'], f'{at}.display_layer', 0, 4)
        _bounded_int(row['display_order'], f'{at}.display_order', 0, (1 << 64) - 1)
        if not require_string(row['image'], f'{at}.image'):
            raise ValidationError(f'{at}.image is empty')
        _bounded_int(row['frame'], f'{at}.frame', 0, (1 << 16) - 1)
        for key in ('atlas_page', 'source_palette', 'native_flags', 'z_gradient'):
            _bounded_int(row[key], f'{at}.{key}', 0, (1 << 32) - 1)
        for key in ('position', 'size', 'uv_origin', 'uv_size'):
            pair = require_array(row[key], f'{at}.{key}')
            if len(pair) != 2:
                raise ValidationError(f'{at}.{key} must contain two numbers')
            for component in pair:
                _finite_number(component, f'{at}.{key}')
        _finite_number(row['z_adjust'], f'{at}.z_adjust')
        words = require_array(row['palette_light'], f'{at}.palette_light')
        if len(words) != 4:
            raise ValidationError(f'{at}.palette_light must contain four words')
        for word in words:
            _bounded_int(word, f'{at}.palette_light', 0, (1 << 32) - 1)
        require_value(row['render_z'], 'read_only', f'{at}.render_z')
    return len(rows)


def _composite_observation_rows(value: Any, label: str, profile: Mapping[str, Any],
                                segments: list, tail_draws: int, *, policy: str,
                                snapshot_key: str, steps: list[int] | None = None,
                                optional_keys: tuple[str, ...] = ()):
    """One clock/envelope validator for actual effect-composite observations."""
    receipt = require_object(value, label)
    require_exact_keys(receipt, ('policy', 'frames'), label)
    require_value(receipt['policy'], policy, f'{label}.policy')
    frames = require_array(receipt['frames'], f'{label}.frames')
    if steps is None:
        steps = list(range(1, profile['ticks'] + 1)) or [0]
    repeats = tail_draws if steps and steps[-1] == profile['ticks'] else 0
    if len(frames) != len(steps) + repeats:
        raise ValidationError(f'{label} must include each requested composite and audio-tail draw')
    for index, value in enumerate(frames):
        at = f'{label}.frames[{index}]'
        row = require_object(value, at)
        require_exact_keys(row, ('ordinal', 'completed_steps', 'simulation_tick', 'binary_frame', snapshot_key,
                                 *(key for key in optional_keys if key in row)), at)
        step = steps[index] if index < len(steps) else profile['ticks']
        tick, frame = _segment_clock(step, segments)
        for key, expected in (('ordinal', index), ('completed_steps', step), ('simulation_tick', tick), ('binary_frame', frame)):
            require_value(row[key], expected, f'{at}.{key}')
        yield row, at


def _electric_bolt_draws(value: Any, profile: Mapping[str, Any], segments: list, tail_draws: int) -> int:
    label = 'observations.electric_bolt_draws'
    policy = ('electric-bolt-after-requested-tactical-composite-v2'
              if 'observe_electric_bolt_steps' in profile else 'electric-bolt-after-each-tactical-composite-v1')
    steps = [step for step in range(1, profile['ticks'] + 1) if _observes_electric_step(profile, step)]
    if profile['ticks'] == 0 and _observes_electric_step(profile, 0):
        steps.append(0)
    count = 0
    for row, at in _composite_observation_rows(value, label, profile, segments, tail_draws,
            policy=policy, snapshot_key='effects', steps=steps, optional_keys=('particle_draws',)):
        count += _electric_bolts(row['effects'], f'{at}.effects')
        if 'particle_draws' in row:
            count += _particle_draws(row['particle_draws'], f'{at}.particle_draws')
            # Join two read-only projections of the same draw boundary. This
            # checks ownership/identity without deriving frame, Z or colour.
            owned = {particle['stable_id']: (system['stable_id'], particle)
                     for system in row['effects']['particle_systems']
                     for particle in system['particles'] if 'stable_id' in particle}
            for piece in row['particle_draws']:
                if piece['particle_id'] not in owned:
                    raise ValidationError(f'{at}.particle_draws names an absent owned particle')
                system_id, particle = owned[piece['particle_id']]
                for key, expected in (('system_id', system_id),
                                      ('particle_native_id', particle['native_id']),
                                      ('display_layer', particle['display_layer'])):
                    require_value(piece[key], expected, f'{at}.particle_draws.{key}')
    return count


def _radiation_beams(value: Any, label: str) -> int:
    snapshot = require_object(value, label)
    require_exact_keys(snapshot, ('live', 'composites', 'segments'), label)

    def vector(value, at, size, minimum, maximum):
        values = require_array(value, at)
        if len(values) != size:
            raise ValidationError(f'{at} must contain {size} integers')
        for index, component in enumerate(values):
            _bounded_int(component, f'{at}[{index}]', minimum, maximum)

    live = require_array(snapshot['live'], f'{label}.live')
    for index, value in enumerate(live):
        at = f'{label}.live[{index}]'
        row = require_object(value, at)
        require_exact_keys(row, ('birth_frame', 'from', 'to', 'z_adjust', 'color', 'duration',
                                 'amplitude_bits', 'progress', 'spacing', 'length_bits'), at)
        for key in ('birth_frame', 'z_adjust', 'duration', 'progress', 'spacing'):
            _bounded_int(row[key], f'{at}.{key}', -(1 << 31), (1 << 31) - 1)
        for key in ('from', 'to'):
            vector(row[key], f'{at}.{key}', 3, -(1 << 31), (1 << 31) - 1)
        vector(row['color'], f'{at}.color', 3, 0, 255)
        _bounded_int(row['amplitude_bits'], f'{at}.amplitude_bits', 0, (1 << 64) - 1)
        if row['length_bits'] is not None:
            _bounded_int(row['length_bits'], f'{at}.length_bits', 0, (1 << 64) - 1)
    composites = require_array(snapshot['composites'], f'{label}.composites')
    segment_count = 0
    for index, value in enumerate(composites):
        at = f'{label}.composites[{index}]'
        row = require_object(value, at)
        require_exact_keys(row, ('birth_frame', 'progress_before', 'progress_after', 'expired', 'segments'), at)
        for key in ('birth_frame', 'progress_before', 'progress_after'):
            _bounded_int(row[key], f'{at}.{key}', -(1 << 31), (1 << 31) - 1)
        if type(row['expired']) is not bool:
            raise ValidationError(f'{at}.expired must be boolean')
        segment_count += _bounded_int(row['segments'], f'{at}.segments', 0, (1 << 64) - 1)
    pieces = require_array(snapshot['segments'], f'{label}.segments')
    for index, value in enumerate(pieces):
        at = f'{label}.segments[{index}]'
        row = require_object(value, at)
        require_exact_keys(row, ('from', 'to', 'z_adjust', 'rgb565'), at)
        for key in ('from', 'to', 'z_adjust'):
            vector(row[key], f'{at}.{key}', 2, -(1 << 31), (1 << 31) - 1)
        _bounded_int(row['rgb565'], f'{at}.rgb565', 0, (1 << 16) - 1)
    require_value(segment_count, len(pieces), f'{label}.composite segment tally')
    # No progress, lifetime, spacing or geometry is recomputed by validation.
    return 1 + len(live) + len(composites) + len(pieces)


def _radiation_beam_draws(value: Any, profile: Mapping[str, Any], segments: list, tail_draws: int) -> int:
    count = 0
    for row, at in _composite_observation_rows(value, 'observations.radiation_beam_draws', profile,
            segments, tail_draws, policy='radiation-beam-after-each-tactical-composite-v1', snapshot_key='beams'):
        count += _radiation_beams(row['beams'], f'{at}.beams')
    return count


def _bombs(value: Any, label: str) -> int:
    snapshot = require_object(value, label)
    require_exact_keys(snapshot, ('carriers', 'records'), label)
    carriers = require_array(snapshot['carriers'], f'{label}.carriers')
    previous = 0
    for index, value in enumerate(carriers):
        identity = _bounded_int(value, f'{label}.carriers[{index}]', 1, (1 << 64) - 1)
        if identity <= previous:
            raise ValidationError(f'{label}.carriers must be unique and increasing')
        previous = identity
    records = require_array(snapshot['records'], f'{label}.records')
    previous = 0
    for index, value in enumerate(records):
        row_label = f'{label}.records[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('carrier_id', 'planter_id', 'planter_house', 'start_frame', 'end_frame'), row_label)
        identity = _bounded_int(row['carrier_id'], f'{row_label}.carrier_id', 1, (1 << 64) - 1)
        if identity <= previous:
            raise ValidationError(f'{label}.records must have unique increasing carrier IDs')
        previous = identity
        if row['planter_id'] is not None:
            _bounded_int(row['planter_id'], f'{row_label}.planter_id', 1, (1 << 64) - 1)
        if not require_string(row['planter_house'], f'{row_label}.planter_house'):
            raise ValidationError(f'{row_label}.planter_house must be nonempty')
        for key in ('start_frame', 'end_frame'):
            _bounded_int(row[key], f'{row_label}.{key}', -(1 << 31), (1 << 31) - 1)
    # Membership consistency and timing are gameplay assertions for analysis,
    # not reconstructed by this structural receipt validator.
    return 1 + len(carriers) + len(records)


def _fire(value: Any, label: str) -> None:
    row = require_object(value, label)
    require_exact_keys(row, ('last_fire_frame', 'body_counter', 'stage_value', 'rearm'), label)
    _bounded_int(row['last_fire_frame'], f'{label}.last_fire_frame', -(1 << 63), (1 << 63) - 1)
    _bounded_int(row['body_counter'], f'{label}.body_counter', 0, (1 << 32) - 1)
    _bounded_int(row['stage_value'], f'{label}.stage_value', -(1 << 31), (1 << 31) - 1)
    _timer(row['rearm'], f'{label}.rearm', remaining=True)


def _temporal(value: Any, label: str) -> int:
    row = require_object(value, label)
    require_exact_keys(row, ('has_link', 'warp_target', 'chain_head', 'inside_transport',
                             'cargo'), label)
    if type(row['has_link']) is not bool:
        raise ValidationError(f'{label}.has_link must be boolean')
    for key in ('warp_target', 'chain_head'):
        if row[key] is not None:
            _bounded_int(row[key], f'{label}.{key}', 1, (1 << 64) - 1)
    if row['inside_transport'] is not None:
        inside = require_object(row['inside_transport'], f'{label}.inside_transport')
        require_exact_keys(inside, ('transport', 'open_topped'), f'{label}.inside_transport')
        _bounded_int(inside['transport'], f'{label}.inside_transport.transport', 1, (1 << 64) - 1)
        if type(inside['open_topped']) is not bool:
            raise ValidationError(f'{label}.inside_transport.open_topped must be boolean')
    passengers = []
    if row['cargo'] is not None:
        cargo = require_object(row['cargo'], f'{label}.cargo')
        require_exact_keys(cargo, ('count', 'passengers'), f'{label}.cargo')
        _bounded_int(cargo['count'], f'{label}.cargo.count', 0, (1 << 32) - 1)
        passengers = require_array(cargo['passengers'], f'{label}.cargo.passengers')
        for index, identity in enumerate(passengers):
            _bounded_int(identity, f'{label}.cargo.passengers[{index}]', 1, (1 << 64) - 1)
    # Preserve independent owner reads and native cargo order. Consistency
    # between count, membership and links is an analysis assertion, not a fixup.
    return 1 + len(passengers)


def _spawns(value: Any, label: str) -> int:
    if value is None:
        return 0
    row = require_object(value, label)
    require_exact_keys(row, ('type_spawns_number', 'spawn_type', 'count_docked', 'count_alive',
                             'mode', 'regen_rate', 'reload_rate', 'current_target', 'queued_target',
                             'update_timer', 'spawn_timer', 'slots'), label)
    _bounded_int(row['type_spawns_number'], f'{label}.type_spawns_number', -(1 << 31), (1 << 31) - 1)
    if not require_string(row['spawn_type'], f'{label}.spawn_type'):
        raise ValidationError(f'{label}.spawn_type is empty')
    for key in ('count_docked', 'count_alive'):
        _bounded_int(row[key], f'{label}.{key}', 0, (1 << 64) - 1)
    if row['mode'] not in ('Idle', 'Launching', 'Returning'):
        raise ValidationError(f'{label}.mode is unknown')
    for key in ('regen_rate', 'reload_rate'):
        _bounded_int(row[key], f'{label}.{key}', 0, (1 << 32) - 1)
    for key in ('current_target', 'queued_target'):
        _target_reference(row[key], f'{label}.{key}')
    for key in ('update_timer', 'spawn_timer'):
        _timer(row[key], f'{label}.{key}')
    slots = require_array(row['slots'], f'{label}.slots')
    for index, value in enumerate(slots):
        slot_label = f'{label}.slots[{index}]'
        slot = require_object(value, slot_label)
        require_exact_keys(slot, ('child', 'state', 'timer', 'is_missile'), slot_label)
        if slot['child'] is not None:
            _bounded_int(slot['child'], f'{slot_label}.child', 1, (1 << 64) - 1)
        if slot['state'] not in ('ReadyDocked', 'KamikazeWait', 'InFlight', 'Attacking',
                                 'ComingHome', 'Reloading', 'Regenerating'):
            raise ValidationError(f'{slot_label}.state is unknown')
        _timer(slot['timer'], f'{slot_label}.timer')
        if type(slot['is_missile']) is not bool:
            raise ValidationError(f'{slot_label}.is_missile must be boolean')
    # Preserve the two native queries independently of the ordered slot reads;
    # validation must not replace their recorded values with another counter.
    return 1 + len(slots)


def _actor(value: Any, label: str, *, building_state: bool = True,
           docking_state: bool = True, walk_state: bool = True,
           action_line_inputs: bool = False, disguise_inputs: bool = False,
           lasers: bool = False, bombs: bool = False, temporal: bool = False,
           cloak: bool = False, spawns: bool = False,
           damage_smoke: bool = False) -> tuple[int, str]:
    actor = require_object(value, label)
    require_exact_keys(actor, ('stable_id', 'owner', 'type_id', 'category', 'cell',
                              'physical_leptons', 'on_bridge', 'health', 'active',
                              'in_limbo', 'dying', 'mission', 'target', 'archive', 'nav', 'foot',
                              *(('object_alive',) if 'object_alive' in actor else ()),
                              *(('veterancy_raw_bits',) if 'veterancy_raw_bits' in actor else ()),
                              *(('veterancy_rank_cache',) if 'veterancy_rank_cache' in actor else ()),
                              *(('elite_flash_frames',) if 'elite_flash_frames' in actor else ()),
                              *(('deactivated',) if 'deactivated' in actor else ()),
                              *(('building',) if building_state else ()),
                              *(('unit',) if 'unit' in actor else ()),
                              *(('jumpjet',) if 'jumpjet' in actor else ()),
                              *(('cloak',) if cloak or 'cloak' in actor else ()),
                              *(('retask',) if 'retask' in actor else ()),
                              *(('cell_marked', 'in_logic_vector')
                                if 'cell_marked' in actor or 'in_logic_vector' in actor else ()),
                              *(('action_line_inputs',) if action_line_inputs else ()),
                              *(('disguise_inputs',) if disguise_inputs else ()),
                              *(('prism',) if lasers else ()),
                              *(('damage_smoke_system_id',) if damage_smoke and 'damage_smoke_system_id' in actor else ()),
                              *(('fire',) if bombs or temporal or cloak else ()),
                              *(('temporal',) if temporal else ()),
                              *(('spawns',) if spawns else ()),
                              *(('miner', 'radio') if docking_state else ())), label)
    identity = _bounded_int(actor['stable_id'], f'{label}.stable_id', 1, (1 << 64) - 1)
    owner = require_string(actor['owner'], f'{label}.owner')
    if not owner or not require_string(actor['type_id'], f'{label}.type_id'):
        raise ValidationError(f'{label} has an empty owner/type identity')
    category = actor['category']
    if category not in ('Unit', 'Infantry', 'Aircraft', 'Structure'):
        raise ValidationError(f'{label}.category is unknown')
    if action_line_inputs:
        _action_line_inputs(actor['action_line_inputs'], category, f'{label}.action_line_inputs')
    if disguise_inputs:
        _disguise_inputs(actor['disguise_inputs'], category, f'{label}.disguise_inputs')
    if lasers:
        _prism(actor['prism'], category, f'{label}.prism')
    if damage_smoke and actor.get('damage_smoke_system_id') is not None:
        _bounded_int(actor['damage_smoke_system_id'], f'{label}.damage_smoke_system_id', 1, (1 << 64) - 1)
    if bombs or temporal or cloak:
        _fire(actor['fire'], f'{label}.fire')
    if temporal:
        _temporal(actor['temporal'], f'{label}.temporal')
    if spawns:
        _spawns(actor['spawns'], f'{label}.spawns')
    if docking_state:
        _docking_state(actor, label)
    if building_state:
        if category == 'Structure':
            _building(actor['building'], f'{label}.building')
        else:
            require_value(actor['building'], None, f'{label}.building')
    if 'unit' in actor:
        if category == 'Unit':
            _unit(actor['unit'], f'{label}.unit')
        else:
            require_value(actor['unit'], None, f'{label}.unit')
    # Additive instance projections preserve historical sealed v6 receipts.
    # The diagnostic never supplies an absent runtime or derives either cache.
    if 'jumpjet' in actor:
        _jumpjet(actor['jumpjet'], f'{label}.jumpjet')
    if 'cloak' in actor:
        _cloak(actor['cloak'], f'{label}.cloak', runtime=cloak)
    _coordinate(actor['cell'], f'{label}.cell')
    _coordinate(actor['physical_leptons'], f'{label}.physical_leptons', leptons=True)
    _bounded_int(actor['health'], f'{label}.health', -(1 << 31), (1 << 31) - 1)
    for key in ('on_bridge', 'active', 'in_limbo', 'dying'):
        if type(actor[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')
    # Independent native-alive, cell membership and Logic membership projections.
    # Historical omission supplies no inferred value for any lifecycle flag.
    for key in ('object_alive', 'cell_marked', 'in_logic_vector'):
        if key in actor and type(actor[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')
    # The offline latch (Techno +0x1C8); historical receipts omit it.
    if 'deactivated' in actor and type(actor['deactivated']) is not bool:
        raise ValidationError(f'{label}.deactivated must be a boolean')
    for key, low, high in (('veterancy_raw_bits', 0, (1 << 32) - 1),
                           ('veterancy_rank_cache', -1, 2),
                           ('elite_flash_frames', 0, (1 << 16) - 1)):
        if key in actor:
            _bounded_int(actor[key], f'{label}.{key}', low, high)
    mission = require_object(actor['mission'], f'{label}.mission')
    require_exact_keys(mission, ('current', 'queued', 'suspended', 'effective', 'handler_state',
                                'start_frame', 'ai_counter', 'dispatch_timer'), f'{label}.mission')
    for key in ('current', 'queued', 'suspended', 'effective'):
        _bounded_int(mission[key], f'{label}.mission.{key}', -(1 << 31), (1 << 31) - 1)
    for key in ('handler_state', 'start_frame', 'ai_counter'):
        _bounded_int(mission[key], f'{label}.mission.{key}', 0, (1 << 32) - 1)
    timer = require_object(mission['dispatch_timer'], f'{label}.mission.dispatch_timer')
    require_exact_keys(timer, ('start_frame', 'delay'), f'{label}.mission.dispatch_timer')
    for key in timer:
        _bounded_int(timer[key], f'{label}.mission.dispatch_timer.{key}', -(1 << 31), (1 << 31) - 1)
    for key in ('target', 'archive', 'nav'):
        _target_reference(actor[key], f'{label}.{key}', navigation=key == 'nav')
    if 'retask' in actor:
        # Historical receipts omit this projection. Absence is not a claim
        # that either existing suspended-reference owner was empty.
        retask = require_object(actor['retask'], f'{label}.retask')
        require_exact_keys(retask, ('suspended_target', 'suspended_nav'), f'{label}.retask')
        _target_reference(retask['suspended_target'], f'{label}.retask.suspended_target')
        _target_reference(retask['suspended_nav'], f'{label}.retask.suspended_nav', navigation=True)
    foot = actor['foot']
    if category == 'Structure':
        require_value(foot, None, f'{label}.foot')
    else:
        foot = require_object(foot, f'{label}.foot')
        require_exact_keys(foot, ('retarget_after_stop_688', 'firing_sequence_latch_68d',
                                  'infantry_doing', 'navigation_leptons', 'navigation_unavailable',
                                  *(('air',) if 'air' in foot else ()),
                                  *(('walk_head_leptons', 'walk_destination_leptons',
                                     'walk_is_moving') if walk_state else ()),
                                  *(('track',) if 'track' in foot else ()),
                                  *(('ammo_2fc',) if 'ammo_2fc' in foot else ()),
                                  *(('pending_entry_500',) if 'pending_entry_500' in foot else ())),
                           f'{label}.foot')
        # Historical receipts omit this immutable owner query. A negative
        # native Ammo is a retained signed count, not an absent/full marker.
        if 'ammo_2fc' in foot and foot['ammo_2fc'] is not None:
            _bounded_int(foot['ammo_2fc'], f'{label}.foot.ammo_2fc', -(1 << 31), (1 << 31) - 1)
        if 'air' in foot:
            _foot_air(foot['air'], f'{label}.foot.air')
        # Additive read-only projection: previously sealed v6 receipts omit it.
        # A missing field carries no information about the pending-entry owner.
        if 'pending_entry_500' in foot and foot['pending_entry_500'] is not None:
            _bounded_int(foot['pending_entry_500'], f'{label}.foot.pending_entry_500',
                         1, (1 << 64) - 1)
        if type(foot['retarget_after_stop_688']) is not bool:
            raise ValidationError(f'{label}.foot.retarget_after_stop_688 must be a boolean')
        _bounded_int(foot['firing_sequence_latch_68d'], f'{label}.foot.firing_sequence_latch_68d', 0, 255)
        if category == 'Infantry':
            _bounded_int(foot['infantry_doing'], f'{label}.foot.infantry_doing', -(1 << 31), (1 << 31) - 1)
        else:
            require_value(foot['infantry_doing'], None, f'{label}.foot.infantry_doing')
        if foot['navigation_leptons'] is None:
            if not require_string(foot['navigation_unavailable'], f'{label}.foot.navigation_unavailable'):
                raise ValidationError(f'{label}.foot.navigation_unavailable is empty')
        else:
            _coordinate(foot['navigation_leptons'], f'{label}.foot.navigation_leptons', leptons=True)
            require_value(foot['navigation_unavailable'], None, f'{label}.foot.navigation_unavailable')
        if walk_state:
            for key in ('walk_head_leptons', 'walk_destination_leptons'):
                if foot[key] is not None:
                    _coordinate(foot[key], f'{label}.foot.{key}', leptons=True)
            moving = foot['walk_is_moving']
            if moving is None:
                # No active Walk instance: its coordinates are unavailable too.
                for key in ('walk_head_leptons', 'walk_destination_leptons'):
                    require_value(foot[key], None, f'{label}.foot.{key}')
            elif type(moving) is not bool:
                raise ValidationError(f'{label}.foot.walk_is_moving must be boolean or null')
        # An additive immutable projection of the installed Drive/Ship owner.
        # Historical sealed receipts omit it; absence cannot prove no track.
        if 'track' in foot and foot['track'] is not None:
            track_label = f'{label}.foot.track'
            track = require_object(foot['track'], track_label)
            require_exact_keys(track, ('family', 'destination_leptons', 'head_leptons',
                                       'selector', 'cursor', 'valid'), track_label)
            if track['family'] not in ('Drive', 'Ship'):
                raise ValidationError(f'{track_label}.family must be Drive or Ship')
            for key in ('destination_leptons', 'head_leptons'):
                if track[key] is not None:
                    _coordinate(track[key], f'{track_label}.{key}', leptons=True)
            for key in ('selector', 'cursor'):
                _bounded_int(track[key], f'{track_label}.{key}', -(1 << 31), (1 << 31) - 1)
            if type(track['valid']) is not bool:
                raise ValidationError(f'{track_label}.valid must be a boolean')
    return identity, owner


def _terrain_render(value: Any, label: str) -> None:
    """Read-only CPU inputs sampled after a draw, never reconstructed pixels."""
    if value is None:
        return  # This committed step has not been drawn.
    row = require_object(value, label)
    require_exact_keys(row, ('phase', 'variant', 'tactical_variant', 'atlas_key', 'atlas_ready',
                             'exact_atlas_uv', 'palette_light', 'cell_center_world',
                             'camera_top_left', 'a_bound', 'a_center'), label)
    require_value(row['phase'], 'after_draw', f'{label}.phase')
    for key in ('variant', 'tactical_variant', 'a_center'):
        if row[key] is not None:
            _bounded_int(row[key], f'{label}.{key}', 0, 255)
    for key in ('atlas_ready', 'a_bound'):
        if type(row[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be boolean')
    if not row['a_bound'] and row['a_center'] is not None:
        raise ValidationError(f'{label}.a_center requires the bound A buffer')
    if row['atlas_key'] is not None:
        key = require_array(row['atlas_key'], f'{label}.atlas_key')
        if len(key) != 3:
            raise ValidationError(f'{label}.atlas_key must contain tile, subtile and variant')
        for component, maximum in zip(key, (65535, 255, 255)):
            _bounded_int(component, f'{label}.atlas_key', 0, maximum)
    if row['palette_light'] is not None:
        words = require_array(row['palette_light'], f'{label}.palette_light')
        if len(words) != 4:
            raise ValidationError(f'{label}.palette_light must contain four words')
        for word in words:
            _bounded_int(word, f'{label}.palette_light', 0, (1 << 32) - 1)
    pairs = [('camera_top_left', row['camera_top_left'])]
    if row['cell_center_world'] is not None:
        pairs.append(('cell_center_world', row['cell_center_world']))
    if row['exact_atlas_uv'] is not None:
        if not row['atlas_ready'] or row['atlas_key'] is None:
            raise ValidationError(f'{label}.exact_atlas_uv requires the atlas and exact key')
        uv = require_object(row['exact_atlas_uv'], f'{label}.exact_atlas_uv')
        require_exact_keys(uv, ('origin', 'size', 'pixel_size', 'draw_offset'),
                           f'{label}.exact_atlas_uv')
        pairs.extend((f'exact_atlas_uv.{key}', pair) for key, pair in uv.items())
    for key, value in pairs:
        pair = require_array(value, f'{label}.{key}')
        if len(pair) != 2:
            raise ValidationError(f'{label}.{key} must contain two finite numbers')
        for component in pair:
            _finite_number(component, f'{label}.{key}')


def _terrain_object(value: Any, label: str, *, member: bool = False,
                    instance: bool = False) -> int | None:
    obj = require_object(value, label)
    native_extension = ('native_id',) if instance or member and 'native_id' in obj else ()
    health_extension = ('health', 'max_health') if instance or member and any(
        key in obj for key in ('health', 'max_health')) else ()
    instance_extension = ('lifecycle', 'cell_member', 'display_layer', 'in_logic_vector') if instance else ()
    require_exact_keys(obj, ('name', 'frame', 'active', *(('id',) if member else ()),
                             *native_extension, *health_extension, *instance_extension), label)
    if not isinstance(obj['name'], str) or not obj['name']:
        raise ValidationError(f'{label}.name must be nonempty')
    if obj['frame'] is not None:
        _bounded_int(obj['frame'], f'{label}.frame', -(1 << 31), (1 << 31) - 1)
    if obj['active'] is not None and type(obj['active']) is not bool:
        raise ValidationError(f'{label}.active must be boolean or null')
    if native_extension and obj['native_id'] is not None:
        _bounded_int(obj['native_id'], f'{label}.native_id', -(1 << 31), (1 << 31) - 1)
    for key in health_extension:
        _bounded_int(obj[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    if instance:
        if obj['lifecycle'] not in ('Live', 'Limbo', 'Destroyed'):
            raise ValidationError(f'{label}.lifecycle is unknown')
        for key in ('cell_member', 'in_logic_vector'):
            if type(obj[key]) is not bool:
                raise ValidationError(f'{label}.{key} must be boolean')
        if obj['display_layer'] is not None:
            _bounded_int(obj['display_layer'], f'{label}.display_layer', 0, 4)
    return _bounded_int(obj['id'], f'{label}.id', 1, (1 << 64) - 1) if member else None


def _terrain(value: Any, expected_cell: Any, label: str) -> None:
    cell = require_object(value, label)
    fields = ('final_tile_index', 'final_sub_tile', 'presentation_tile', 'level', 'slope',
              'raw_bridge_flags', 'bridge_state', 'has_deck', 'deck_level', 'walkable', 'transition')
    extension = ('overlay', 'terrain_object') if 'overlay' in cell or 'terrain_object' in cell else ()
    visibility_extension = ('local_visibility',) if 'local_visibility' in cell else ()
    path_extension = ('path_grid',) if 'path_grid' in cell else ()
    render_extension = ('render',) if 'render' in cell else ()
    members_extension = ('terrain_objects',) if 'terrain_objects' in cell else ()
    instances_extension = ('terrain_instances',) if 'terrain_instances' in cell else ()
    require_exact_keys(cell, ('cell', 'allocated', *fields, *extension, *visibility_extension,
                              *path_extension, *render_extension, *members_extension,
                              *instances_extension), label)
    if render_extension:
        _terrain_render(cell['render'], f'{label}.render')
    # PathGrid is a separate current projection. Null means no current grid or
    # no cell at this coordinate; it must not be inferred from bridge terrain.
    if path_extension and cell['path_grid'] is not None:
        path = require_object(cell['path_grid'], f'{label}.path_grid')
        require_exact_keys(path, ('ground_walkable', 'bridge_walkable'), f'{label}.path_grid')
        for key in ('ground_walkable', 'bridge_walkable'):
            if type(path[key]) is not bool:
                raise ValidationError(f'{label}.path_grid.{key} must be a boolean')
    if visibility_extension and cell['local_visibility'] is not None:
        visibility = require_object(cell['local_visibility'], f'{label}.local_visibility')
        require_exact_keys(visibility, ('owner', 'revealed', 'visible', 'gap_covered'),
                           f'{label}.local_visibility')
        require_string(visibility['owner'], f'{label}.local_visibility.owner')
        if not visibility['owner']:
            raise ValidationError(f'{label}.local_visibility.owner must be nonempty')
        for key in ('revealed', 'visible', 'gap_covered'):
            if type(visibility[key]) is not bool:
                raise ValidationError(f'{label}.local_visibility.{key} must be boolean')
    if extension:
        overlay = cell['overlay']
        if overlay is not None:
            require_exact_keys(require_object(overlay, f'{label}.overlay'), ('id', 'density'), f'{label}.overlay')
            if overlay['id'] is not None:
                _bounded_int(overlay['id'], f'{label}.overlay.id', 0, 255)
            _bounded_int(overlay['density'], f'{label}.overlay.density', 0, 255)
        obj = cell['terrain_object']
        if obj is not None:
            _terrain_object(obj, f'{label}.terrain_object')
    if members_extension:
        members = require_array(cell['terrain_objects'], f'{label}.terrain_objects')
        seen = set()
        for index, obj in enumerate(members):
            identity = _terrain_object(obj, f'{label}.terrain_objects[{index}]', member=True)
            if identity in seen:
                raise ValidationError(f'{label}.terrain_objects repeats id {identity}')
            seen.add(identity)
        if extension:
            head = {key: members[0][key] for key in ('name', 'frame', 'active')} if members else None
            _require_equal(cell['terrain_object'], head, f'{label}.terrain_object head')
    if instances_extension:
        instances = require_array(cell['terrain_instances'], f'{label}.terrain_instances')
        previous_id = 0
        listed_members = set()
        for index, obj in enumerate(instances):
            identity = _terrain_object(obj, f'{label}.terrain_instances[{index}]',
                                       member=True, instance=True)
            if identity <= previous_id:
                raise ValidationError(f'{label}.terrain_instances IDs are repeated or out of order')
            previous_id = identity
            if obj['cell_member']:
                listed_members.add(identity)
        if members_extension:
            _require_equal(listed_members, seen, f'{label}.terrain_instances Cell membership')
    _require_equal(cell['cell'], expected_cell, f'{label}.cell')
    if type(cell['allocated']) is not bool:
        raise ValidationError(f'{label}.allocated must be a boolean')
    if not cell['allocated']:
        for key in fields:
            require_value(cell[key], None, f'{label}.{key}')
        return
    _bounded_int(cell['final_tile_index'], f'{label}.final_tile_index', -(1 << 31), (1 << 31) - 1)
    for key in ('final_sub_tile', 'level', 'slope', 'bridge_state', 'deck_level'):
        _bounded_int(cell[key], f'{label}.{key}', 0, 255)
    _bounded_int(cell['raw_bridge_flags'], f'{label}.raw_bridge_flags', 0, (1 << 32) - 1)
    tile = _coordinate(cell['presentation_tile'], f'{label}.presentation_tile')
    _bounded_int(tile[1], f'{label}.presentation_tile[1]', 0, 255)
    for key in ('has_deck', 'walkable', 'transition'):
        if type(cell[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be a boolean')


def _placement_preview_observation(value: Any, label: str) -> int:
    preview = require_object(value, label)
    require_exact_keys(preview, ('origin', 'foundation', 'valid', 'in_build_area',
                                 'foundation_visible', 'reason', 'cells', 'wall_autofill_cells'), label)
    for key in ('origin', 'foundation'):
        _coordinate(preview[key], f'{label}.{key}')
    for key in ('valid', 'in_build_area', 'foundation_visible'):
        if type(preview[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be boolean')
    if preview['reason'] not in (None, 'Not ready for placement', 'Not a building',
                                 'Blocked terrain', 'Overlaps structure', 'Outside build radius'):
        raise ValidationError(f'{label}.reason is unknown')
    cells = require_array(preview['cells'], f'{label}.cells')
    walls = require_array(preview['wall_autofill_cells'], f'{label}.wall_autofill_cells')
    # Match MapBuildingPlacementObservation::sample_count without rebuilding
    # admission or deriving a second footprint/terrain authority here.
    samples = 1 + len(cells) + len(walls)
    if samples > MAX_OBSERVATION_SAMPLES:
        raise ValidationError(f'{label} exceeds its retained sample budget')
    for index, value in enumerate(cells):
        cell_label = f'{label}.cells[{index}]'
        cell = require_object(value, cell_label)
        require_exact_keys(cell, ('coord', 'valid', 'level', 'slope'), cell_label)
        _coordinate(cell['coord'], f'{cell_label}.coord')
        if type(cell['valid']) is not bool:
            raise ValidationError(f'{cell_label}.valid must be boolean')
        _bounded_int(cell['level'], f'{cell_label}.level', -128, 127)
        _bounded_int(cell['slope'], f'{cell_label}.slope', 0, 255)
    for index, coord in enumerate(walls):
        _coordinate(coord, f'{label}.wall_autofill_cells[{index}]')
    return samples


def _local_input_observation(value: Any, label: str) -> int:
    row = require_object(value, label)
    require_exact_keys(row, ('camera_top_left', 'camera_zoom', 'follow_target', 'repair_mode',
                             'sell_mode', 'targeting', 'main_rng_cursor', 'selection_voice_enabled',
                             'selection_voice_requests',
                             *(('selection_scope',) if 'selection_scope' in row else ()),
                             *(('hud_messages',) if 'hud_messages' in row else ()),
                             *(('building_placement',) if 'building_placement' in row else ())), label)
    position = require_array(row['camera_top_left'], f'{label}.camera_top_left')
    if len(position) != 2:
        raise ValidationError(f'{label}.camera_top_left must contain exactly two coordinates')
    for index, number in enumerate((*position, row['camera_zoom'])):
        if type(number) not in (int, float) or not math.isfinite(number):
            raise ValidationError(f'{label} camera component {index} must be finite')
    if row['camera_zoom'] <= 0:
        raise ValidationError(f'{label}.camera_zoom must be positive')
    cursor = require_array(row['main_rng_cursor'], f'{label}.main_rng_cursor')
    if len(cursor) != 2:
        raise ValidationError(f'{label}.main_rng_cursor must contain exactly two indices')
    for index, number in enumerate(cursor):
        _bounded_int(number, f'{label}.main_rng_cursor[{index}]', -(1 << 31), (1 << 31) - 1)
    if row['follow_target'] is not None:
        _bounded_int(row['follow_target'], f'{label}.follow_target', 1, (1 << 64) - 1)
    for key in ('repair_mode', 'sell_mode', 'selection_voice_enabled'):
        if type(row[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be boolean')
    if row['targeting'] is not None:
        targeting = require_object(row['targeting'], f'{label}.targeting')
        require_exact_keys(targeting, ('kind', 'type_id'), f'{label}.targeting')
        if targeting['kind'] not in ('building_placement', 'super_weapon'):
            raise ValidationError(f'{label}.targeting.kind is unknown')
        if not require_string(targeting['type_id'], f'{label}.targeting.type_id'):
            raise ValidationError(f'{label}.targeting.type_id is empty')
    voices = require_array(row['selection_voice_requests'], f'{label}.selection_voice_requests')
    for index, value in enumerate(voices):
        voice_label = f'{label}.selection_voice_requests[{index}]'
        voice = require_object(value, voice_label)
        require_exact_keys(voice, ('speaker_id', 'sound_id'), voice_label)
        _bounded_int(voice['speaker_id'], f'{voice_label}.speaker_id', 1, (1 << 64) - 1)
        require_string(voice['sound_id'], f'{voice_label}.sound_id')
    samples = len(voices)
    # Optional extensions preserve sealed historical keyboard receipts. These
    # are owner projections, not a keyboard/selection algorithm in the wrapper.
    if 'building_placement' in row:
        placement_label = f'{label}.building_placement'
        placement = require_object(row['building_placement'], placement_label)
        require_exact_keys(placement, ('current', 'saved_retry', 'current_preview_present',
                                       'saved_preview_present',
                                       *(('current_preview',) if 'current_preview' in placement else ())), placement_label)
        for key in ('current_preview_present', 'saved_preview_present'):
            if type(placement[key]) is not bool:
                raise ValidationError(f'{placement_label}.{key} must be boolean')
        samples += 1
        for key in ('current', 'saved_retry'):
            if placement[key] is None:
                continue
            target_label = f'{placement_label}.{key}'
            target = require_object(placement[key], target_label)
            require_exact_keys(target, ('type_id', 'product_id', 'issuer'), target_label)
            for field in ('type_id', 'issuer'):
                if not require_string(target[field], f'{target_label}.{field}'):
                    raise ValidationError(f'{target_label}.{field} is empty')
            if target['product_id'] is not None:
                _bounded_int(target['product_id'], f'{target_label}.product_id', 1, (1 << 64) - 1)
            samples += 1
        if 'current_preview' in placement:
            if not placement['current_preview_present']:
                raise ValidationError(f'{placement_label}.current_preview requires its presence flag')
            samples += _placement_preview_observation(
                placement['current_preview'], f'{placement_label}.current_preview')
    if 'selection_scope' in row:
        scope_label = f'{label}.selection_scope'
        scope = require_object(row['selection_scope'], scope_label)
        require_exact_keys(scope, ('mode', 'across_map', 'last_outcome_key',
                                   *(('retained_navigation',) if 'retained_navigation' in scope else ()),
                                   *(('health_category',) if 'health_category' in scope else ()),
                                   *(('veterancy_category',) if 'veterancy_category' in scope else ())), scope_label)
        if scope['mode'] not in ('ordinary', 'combatant', 'type', 'health', 'veterancy'):
            raise ValidationError(f'{scope_label}.mode is unknown')
        if type(scope['across_map']) is not bool:
            raise ValidationError(f'{scope_label}.across_map must be boolean')
        if scope['last_outcome_key'] not in (None, 'MSG:NothingSelected', 'MSG:SelAcrossMap', 'MSG:SelAcrossScreen'):
            raise ValidationError(f'{scope_label}.last_outcome_key is unknown')
        if 'retained_navigation' in scope:
            retained = require_array(scope['retained_navigation'], f'{scope_label}.retained_navigation')
            for index, identity in enumerate(retained):
                _bounded_int(identity, f'{scope_label}.retained_navigation[{index}]', 1, (1 << 64) - 1)
            samples += len(retained)
        for key in ('health_category', 'veterancy_category'):
            if key in scope:
                _bounded_int(scope[key], f'{scope_label}.{key}', -1, 2)
        samples += 1
    if 'hud_messages' in row:
        messages = require_array(row['hud_messages'], f'{label}.hud_messages')
        if len(messages) > 14:
            raise ValidationError(f'{label}.hud_messages exceeds the message slot cap')
        for index, message in enumerate(messages):
            require_string(message, f'{label}.hud_messages[{index}]')
        samples += len(messages)
    return samples


def _input_observation(value: Any, label: str, *, local_input: bool = False) -> int:
    row = require_object(value, label)
    require_exact_keys(row, ('selected_ids', 'selection_pending', 'target_line_remaining',
                             'target_line_active', *(('planning_active', 'planning_paths') if 'planning_active' in row else ()),
                             *(('local_input',) if local_input else ())), label)
    planning_samples = 0
    if 'planning_active' in row:
        if type(row['planning_active']) is not bool:
            raise ValidationError(f'{label}.planning_active must be boolean')
        for index, path in enumerate(require_array(row['planning_paths'], f'{label}.planning_paths')):
            name = f'{label}.planning_paths[{index}]'
            path = require_object(path, name)
            require_exact_keys(path, ('actor_id', 'cells', 'loop_start', 'editing'), name)
            _bounded_int(path['actor_id'], f'{name}.actor_id', 1, (1 << 64) - 1)
            cells = require_array(path['cells'], f'{name}.cells')
            planning_samples += 1 + len(cells)
            for number, cell in enumerate(cells):
                pair = require_array(cell, f'{name}.cells[{number}]')
                if len(pair) != 2:
                    raise ValidationError(f'{name}.cell requires two coordinates')
                for value in pair:
                    _bounded_int(value, f'{name}.cell', 0, 65535)
            if path['loop_start'] is not None:
                _bounded_int(path['loop_start'], f'{name}.loop_start', 0, len(cells) - 1)
            if type(path['editing']) is not bool:
                raise ValidationError(f'{name}.editing must be boolean')
    selected = require_array(row['selected_ids'], f'{label}.selected_ids')
    for index, identity in enumerate(selected):
        _bounded_int(identity, f'{label}.selected_ids[{index}]', 1, (1 << 64) - 1)
    if len(set(selected)) != len(selected):
        raise ValidationError(f'{label}.selected_ids contains duplicate identities')
    for key in ('selection_pending', 'target_line_active'):
        if type(row[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be boolean')
    remaining = _bounded_int(row['target_line_remaining'], f'{label}.target_line_remaining',
                             -(1 << 31), (1 << 31) - 1)
    if row['target_line_active'] and remaining <= 0:
        raise ValidationError(f'{label}.target_line_active requires positive remaining frames')
    samples = planning_samples + len(selected) + (_local_input_observation(row['local_input'], f'{label}.local_input')
                                                  if local_input else 0)
    if samples > MAX_OBSERVATION_SAMPLES:
        raise ValidationError(f'{label} exceeds its retained sample budget')
    return samples


def _sidebar_observation(value: Any, label: str) -> int:
    """Check retained view receipts without rebuilding production options or layout."""
    row = require_object(value, label)
    require_exact_keys(row, ('active_tab', 'scroll_rows', 'max_scroll_rows', 'tabs', 'items',
                             'scroll_up', 'scroll_down'), label)
    if row['active_tab'] not in SIDEBAR_TABS:
        raise ValidationError(f'{label}.active_tab is unknown')
    maximum = _bounded_int(row['max_scroll_rows'], f'{label}.max_scroll_rows', 0, (1 << 64) - 1)
    _bounded_int(row['scroll_rows'], f'{label}.scroll_rows', 0, maximum)

    def flag(value, name):
        if type(value) is not bool:
            raise ValidationError(f'{name} must be boolean')

    def rect(value, name):
        coordinates = require_array(value, name)
        if len(coordinates) != 4:
            raise ValidationError(f'{name} must contain x, y, width and height')
        for index, number in enumerate(coordinates):
            _finite_number(number, f'{name}[{index}]')
        if coordinates[2] < 0 or coordinates[3] < 0:
            raise ValidationError(f'{name} has a negative extent')

    tabs = require_array(row['tabs'], f'{label}.tabs')
    if len(tabs) != len(SIDEBAR_TABS):
        raise ValidationError(f'{label}.tabs must contain all four tabs')
    for index, (value, name) in enumerate(zip(tabs, SIDEBAR_TABS)):
        tab_label = f'{label}.tabs[{index}]'
        tab = require_object(value, tab_label)
        require_exact_keys(tab, ('tab', 'rect', 'active', 'disabled'), tab_label)
        require_value(tab['tab'], name, f'{tab_label}.tab')
        require_value(tab['active'], name == row['active_tab'], f'{tab_label}.active')
        flag(tab['disabled'], f'{tab_label}.disabled')
        rect(tab['rect'], f'{tab_label}.rect')
    items = require_array(row['items'], f'{label}.items')
    identities = set()
    for index, value in enumerate(items):
        item_label = f'{label}.items[{index}]'
        item = require_object(value, item_label)
        flags = ('enabled', 'is_building_this_type', 'is_ready', 'is_on_hold', 'is_armed', 'is_superweapon')
        require_exact_keys(item, ('slot', 'type_id', 'super_weapon_section', 'display_name', 'rect', 'cost',
                                  'queue_category', 'progress', 'queued_count', *flags), item_label)
        require_value(item['slot'], index, f'{item_label}.slot')
        for key in flags:
            flag(item[key], f'{item_label}.{key}')
        identity = require_string(item['type_id'], f'{item_label}.type_id')
        require_string(item['display_name'], f'{item_label}.display_name')
        if item['super_weapon_section'] is not None:
            identity = require_string(item['super_weapon_section'], f'{item_label}.super_weapon_section')
        if not identity or identity in identities:
            raise ValidationError(f'{item_label} has an empty or repeated cameo identity')
        identities.add(identity)
        require_value(item['is_superweapon'], item['super_weapon_section'] is not None,
                      f'{item_label}.is_superweapon')
        rect(item['rect'], f'{item_label}.rect')
        if item['cost'] is not None:
            _bounded_int(item['cost'], f'{item_label}.cost', -(1 << 31), (1 << 31) - 1)
        if item['queue_category'] not in ('Building', 'Defense', 'Infantry', 'Vehicle', 'Aircraft', 'Ship'):
            raise ValidationError(f'{item_label}.queue_category is unknown')
        _finite_number(item['progress'], f'{item_label}.progress')
        _bounded_int(item['queued_count'], f'{item_label}.queued_count', 0, (1 << 64) - 1)
    for key in ('scroll_up', 'scroll_down'):
        control = require_object(row[key], f'{label}.{key}')
        require_exact_keys(control, ('rect', 'disabled'), f'{label}.{key}')
        rect(control['rect'], f'{label}.{key}.rect')
        flag(control['disabled'], f'{label}.{key}.disabled')
    return len(tabs) + len(items) + 2


def _sidebar_gesture(value: Any, target: Mapping[str, Any], label: str,
                     extent: tuple[int, int]) -> int:
    receipt = require_object(value, label)
    toggle_target = target['kind'] in ('repair', 'sell')
    require_exact_keys(receipt, ('resolved_position', 'before', 'after',
                                *(('toggle',) if toggle_target else ())), label)
    count = sum(_sidebar_observation(receipt[key], f'{label}.{key}') for key in ('before', 'after'))
    before = receipt['before']
    kind = target['kind']
    if toggle_target:
        toggle = require_object(receipt['toggle'], f'{label}.toggle')
        require_exact_keys(toggle, ('before', 'after'), f'{label}.toggle')
        for when in ('before', 'after'):
            row_label = f'{label}.toggle.{when}'
            row = require_object(toggle[when], row_label)
            require_exact_keys(row, ('rect', 'disabled', 'active'), row_label)
            rect = require_array(row['rect'], f'{row_label}.rect')
            if len(rect) != 4 or any(type(part) not in (int, float) or not math.isfinite(part)
                                     for part in rect) or rect[2] < 0 or rect[3] < 0:
                raise ValidationError(f'{row_label}.rect must be a finite rectangle')
            for flag in ('disabled', 'active'):
                if type(row[flag]) is not bool:
                    raise ValidationError(f'{row_label}.{flag} must be boolean')
        control = toggle['before']
        count += 2
    elif kind == 'tab':
        control = next(tab for tab in before['tabs'] if tab['tab'] == target['tab'])
    elif kind == 'cameo':
        found = [item for item in before['items']
                 if (item['super_weapon_section'] or item['type_id']) == target['type_id']]
        if len(found) != 1:
            raise ValidationError(f'{label} target must occur once in the current visible strip')
        control = found[0]
    else:
        control = before[kind]
    if control.get('disabled', False):
        raise ValidationError(f'{label} target is disabled')
    x, y, width, height = control['rect']
    if width <= 0 or height <= 0:
        raise ValidationError(f'{label} target has no hit area')
    expected = [math.floor(x + width / 2), math.floor(y + height / 2)]
    _screen_point(receipt['resolved_position'], f'{label}.resolved_position', extent)
    _require_equal(receipt['resolved_position'], expected, f'{label}.resolved_position')
    return count


def _sidebar_frames(value: Any, profile: Mapping[str, Any]) -> int:
    label = 'observations.sidebar'
    observation = require_object(value, label)
    require_exact_keys(observation, ('policy', 'frames'), label)
    require_value(observation['policy'], SIDEBAR_POLICY, f'{label}.policy')
    frames = require_array(observation['frames'], f'{label}.frames')
    requested = profile['observe_sidebar_steps']
    if len(frames) != len(requested):
        raise ValidationError(f'{label}.frames differs from requested sidebar observation count')
    count = 0
    for index, (value, step) in enumerate(zip(frames, requested)):
        row_label = f'{label}.frames[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('completed_steps', 'rendered', 'sidebar'), row_label)
        require_value(row['completed_steps'], step, f'{row_label}.completed_steps')
        require_value(row['rendered'], step > 0 or profile['ticks'] == 0, f'{row_label}.rendered')
        count += _sidebar_observation(row['sidebar'], f'{row_label}.sidebar')
    return count


def _command_bar_thumb_state(value: Any, label: str) -> None:
    state = require_object(value, label)
    require_exact_keys(state, ('closed', 'pressed', 'sticky', 'gadget_id', 'rect', 'disabled',
                               'current_house', 'side_index', 'local_player_defeated',
                               'input_locked', 'has_lost', 'exit_ready', 'left_held'), label)
    for key in ('closed', 'pressed', 'sticky', 'disabled', 'local_player_defeated',
                'input_locked', 'left_held'):
        if type(state[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be boolean')
    for key in ('has_lost', 'exit_ready'):
        if state[key] is not None and type(state[key]) is not bool:
            raise ValidationError(f'{label}.{key} must be boolean or null')
    _bounded_int(state['gadget_id'], f'{label}.gadget_id', 0, (1 << 16) - 1)
    if state['side_index'] is not None:
        _bounded_int(state['side_index'], f'{label}.side_index', 0, (1 << 8) - 1)
    if state['current_house'] is not None:
        require_string(state['current_house'], f'{label}.current_house')
    rect = require_array(state['rect'], f'{label}.rect')
    if len(rect) != 4:
        raise ValidationError(f'{label}.rect must contain four integer components')
    for index, component in enumerate(rect):
        _bounded_int(component, f'{label}.rect[{index}]', -(1 << 31), (1 << 31) - 1)


def _command_bar_thumb(value: Any, label: str) -> int:
    thumb = require_object(value, label)
    require_exact_keys(thumb, ('before', 'press', 'release', 'after'), label)
    samples = 4
    for phase in ('before', 'after'):
        _command_bar_thumb_state(thumb[phase], f'{label}.{phase}')
    for phase in ('press', 'release'):
        edge_label = f'{label}.{phase}'
        edge = require_object(thumb[phase], edge_label)
        require_exact_keys(edge, ('state', 'dispatch'), edge_label)
        _command_bar_thumb_state(edge['state'], f'{edge_label}.state')
        if edge['dispatch'] is not None:
            dispatch_label = f'{edge_label}.dispatch'
            dispatch = require_object(edge['dispatch'], dispatch_label)
            if 'fired' in dispatch or 'right' in dispatch:
                require_exact_keys(dispatch, ('fired', 'right'), dispatch_label)
                for key in ('fired', 'right'):
                    if type(dispatch[key]) is not bool:
                        raise ValidationError(f'{dispatch_label}.{key} must be boolean')
                if dispatch['right'] and not dispatch['fired']:
                    raise ValidationError(f'{dispatch_label}.right requires a fired control')
            else:
                # Captures from before the GUI migration store native gadget dispatch.
                require_exact_keys(dispatch, ('masked_flags', 'modifier', 'key_after', 'action_result'), dispatch_label)
                for key, bits in (('masked_flags', 16), ('modifier', 8), ('key_after', 16), ('action_result', 32)):
                    _bounded_int(dispatch[key], f'{dispatch_label}.{key}', 0, (1 << bits) - 1)
            samples += 1
    # The driver restores physical input even when the Scenario guard prevents
    # gadget entry. These are input observations, not expected bar outcomes.
    for phase, state in (('before', thumb['before']), ('release.state', thumb['release']['state']),
                         ('after', thumb['after'])):
        require_value(state['left_held'], False, f'{label}.{phase}.left_held')
    require_value(thumb['press']['state']['left_held'], True, f'{label}.press.state.left_held')
    return samples


def _command_bar_gesture(value: Any, command: str, label: str, extent: tuple[int, int]) -> int:
    receipt = require_object(value, label)
    thumb = command == 'Thumb'
    require_exact_keys(receipt, ('command', 'gadget_id', 'rect', 'resolved_position',
                                 *(('thumb',) if thumb else ('slot',))), label)
    require_value(receipt['command'], command, f'{label}.command')
    if not thumb:
        _bounded_int(receipt['slot'], f'{label}.slot', 0, extent[0] - 1)
    _bounded_int(receipt['gadget_id'], f'{label}.gadget_id', 1, (1 << 16) - 1)
    rect = require_array(receipt['rect'], f'{label}.rect')
    if (len(rect) != 4 or any(type(part) not in (int, float) or not math.isfinite(part) for part in rect)
            or rect[2] <= 0 or rect[3] <= 0):
        raise ValidationError(f'{label}.rect must have a finite positive hit area')
    center = [rect[0] + rect[2] / 2, rect[1] + rect[3] / 2]
    if not all(math.isfinite(value) for value in center):
        raise ValidationError(f'{label}.rect has a nonfinite center')
    expected = [math.floor(value) for value in center]
    _screen_point(receipt['resolved_position'], f'{label}.resolved_position', extent)
    _require_equal(receipt['resolved_position'], expected, f'{label}.resolved_position')
    return 1 + (_command_bar_thumb(receipt['thumb'], f'{label}.thumb') if thumb else 0)


def _is_quickload(gesture: Mapping[str, Any]) -> bool:
    return (gesture.get('kind') == 'key' and gesture.get('key', '').upper() == 'N'
            and set(gesture.get('modifiers', [])) == {'Ctrl', 'Shift'})


def _segment_clock(step: int, segments: list, *, after_inputs=False, gesture_ordinal=None) -> tuple[int, int]:
    for segment in reversed(segments):
        if (segment['after_step'] < step or (segment['after_step'] == step and after_inputs
                and (gesture_ordinal is None or segment['gesture_ordinal'] < gesture_ordinal))):
            delta = step - segment['after_step']
            return (segment['after']['simulation_tick'] + delta,
                    (segment['after']['binary_frame'] + delta) & 0xffffffff)
    return step, step


def _sound_state(value: Any, label: str, *, profile: Mapping[str, Any] | None = None) -> int:
    state = require_object(value, label)
    require_exact_keys(state, ('main_rng_cursor', 'scenario_rng_cursor', 'actors',
                              *(('coordinate_requests',) if 'coordinate_requests' in state else ())), label)
    requests = state.get('coordinate_requests')
    if requests is not None:
        requests = require_array(requests, f'{label}.coordinate_requests')
        if len(requests) > 200:
            raise ValidationError(f'{label}.coordinate_requests exceeds the native request pool')
        seen = set()
        for index, value in enumerate(requests):
            at = f'{label}.coordinate_requests[{index}]'
            request = require_object(value, at)
            if profile is not None and profile['observe_audio'].get('coordinate_request_scope') == 'watched':
                watched = {name.translate(ASCII_UPPER) for name in profile['observe_audio']['sound_ids']}
                if type(request.get('sound_id')) is not str or request['sound_id'].translate(ASCII_UPPER) not in watched:
                    raise ValidationError(f'{at}.sound_id is outside the declared watched scope')
            raw_fields = ('coordinate_leptons', 'flags')
            observes_raw = any(key in request for key in raw_fields)
            require_exact_keys(request, ('request_id', 'sound_id', 'source_world_pixels',
                                         'source_cell', 'suspend_depth',
                                         *(raw_fields if observes_raw else ())), at)
            identity = _bounded_int(request['request_id'], f'{at}.request_id', 1, (1 << 64) - 1)
            if identity in seen:
                raise ValidationError(f'{label}.coordinate_requests duplicates an owner')
            seen.add(identity)
            if request['sound_id'] is not None and not require_string(request['sound_id'], f'{at}.sound_id'):
                raise ValidationError(f'{at}.sound_id must be nonempty or null')
            point = require_array(request['source_world_pixels'], f'{at}.source_world_pixels')
            if len(point) != 2:
                raise ValidationError(f'{at}.source_world_pixels must hold two pixels')
            for axis, pixel in enumerate(point):
                _finite_number(pixel, f'{at}.source_world_pixels[{axis}]')
            _coordinate(request['source_cell'], f'{at}.source_cell')
            _bounded_int(request['suspend_depth'], f'{at}.suspend_depth', -(1 << 31), (1 << 31) - 1)
            if observes_raw:
                # Current SfxPlayer::coordinate_sound_observation retains the
                # signed native XYZ and u32 caller word. They are passive
                # fields; do not reconstruct them from the projected pixels.
                # Historical receipts may omit the pair without implying zero.
                _coordinate(request['coordinate_leptons'], f'{at}.coordinate_leptons', leptons=True)
                _bounded_int(request['flags'], f'{at}.flags', 0, (1 << 32) - 1)
    for key in ('main_rng_cursor', 'scenario_rng_cursor'):
        cursor = require_array(state[key], f'{label}.{key}')
        if len(cursor) != 2:
            raise ValidationError(f'{label}.{key} must contain two indices')
        for index in cursor:
            _bounded_int(index, f'{label}.{key}', 0, 249)
    actors = require_array(state['actors'], f'{label}.actors')
    previous = 0
    for actor in actors:
        row = require_object(actor, f'{label}.actors[]')
        gattling_fields = ('gattling_stage', 'gattling_value')
        observes_gattling = any(key in row for key in gattling_fields)
        require_exact_keys(row, ('stable_id', 'body_counter', 'active', 'countdown',
                                 *(gattling_fields if observes_gattling else ())), f'{label}.actors[]')
        previous = _bounded_int(row['stable_id'], f'{label}.stable_id', previous + 1, (1 << 64) - 1)
        _bounded_int(row['body_counter'], f'{label}.body_counter', -(1 << 31), (1 << 32) - 1)
        _bounded_int(row['countdown'], f'{label}.countdown', -(1 << 31), (1 << 31) - 1)
        if type(row['active']) is not bool:
            raise ValidationError(f'{label}.active must be a boolean')
        if observes_gattling:
            # Techno +140/+144 owner values, independent of animation +F8.
            # Historical receipts may omit the pair; no state is inferred.
            for key in gattling_fields:
                _bounded_int(row[key], f'{label}.{key}', -(1 << 31), (1 << 31) - 1)
    return len(actors) + 2 + (len(requests) if requests is not None else 0)


def _load_segments(value: Any, profile: Mapping[str, Any]) -> list:
    if not profile.get('allow_load_segments', False):
        if value is not None:
            raise ValidationError('load segment receipt was not requested')
        return []
    label = 'observations.load_segments'
    receipt = require_object(value, label)
    require_exact_keys(receipt, ('policy', 'transitions'), label)
    require_value(receipt['policy'], LOAD_SEGMENT_POLICY, f'{label}.policy')
    transitions = require_array(receipt['transitions'], f'{label}.transitions')
    requests = [(index, row) for index, row in enumerate(profile.get('gestures', [])) if _is_quickload(row['gesture'])]
    if len(transitions) != len(requests) or len(transitions) > 16:
        raise ValidationError('load transitions must match the requested quickload gestures (maximum 16)')
    previous = []
    for index, (value, (ordinal, request)) in enumerate(zip(transitions, requests)):
        row_label = f'{label}.transitions[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('after_step', 'gesture_ordinal', 'before', 'after',
                                 *(('restored_audio_state',) if 'observe_audio' in profile else ())), row_label)
        require_value(row['after_step'], request['issue_after_step'], f'{row_label}.after_step')
        require_value(row['gesture_ordinal'], ordinal, f'{row_label}.gesture_ordinal')
        for key in ('before', 'after'):
            clock = require_object(row[key], f'{row_label}.{key}')
            require_exact_keys(clock, ('simulation_tick', 'binary_frame', 'total_simulation_ms'), f'{row_label}.{key}')
            for field in clock:
                _bounded_int(clock[field], f'{row_label}.{key}.{field}', 0, (1 << (32 if field == 'binary_frame' else 64)) - 1)
        expected = _segment_clock(row['after_step'], previous, after_inputs=True)
        for field, number in zip(('simulation_tick', 'binary_frame'), expected):
            require_value(row['before'][field], number, f'{row_label}.before.{field}')
        if any(row['after'][key] >= row['before'][key] for key in row['before']):
            raise ValidationError(f'{row_label} must retain an actual restored earlier clock')
        if 'observe_audio' in profile:
            _sound_state(row['restored_audio_state'], f'{row_label}.restored_audio_state', profile=profile)
        previous.append(row)
    return list(transitions)


def _audio_action(value: Any, label: str, profile: Mapping[str, Any], kinds: tuple[str, ...], earliest_ms: int) -> int:
    action = require_object(value, label)
    require_exact_keys(action, ('kind', 'service_ms', 'context'), label)
    if action['kind'] not in kinds:
        raise ValidationError('unknown audio action')
    milliseconds = _bounded_int(action['service_ms'], f'{label}.service_ms', earliest_ms, (1 << 64) - 1)
    context = require_object(action['context'], f'{label}.context')
    require_exact_keys(context, ('completed_steps', 'simulation_tick', 'binary_frame'), f'{label}.context')
    for key in context:
        _bounded_int(context[key], f'{label}.context.{key}', 0, profile['ticks'])
    return milliseconds


def _audio_observation(value: Any, profile: Mapping[str, Any]) -> None:
    label = 'observations.audio'
    audio = require_object(value, label)
    if audio.get('policy') not in (AUDIO_POLICY, PRIOR_AUDIO_POLICY):
        raise ValidationError('unknown audio observation policy')
    voices = audio['policy'] == AUDIO_POLICY
    pool_finish = any(key in audio for key in AUDIO_POOL_FINISH_FIELDS)
    require_exact_keys(audio, ('policy', 'point', 'completion_tail_ms', 'tail_draw_count',
                               'settled', 'truncated', 'outputs', *(('voice_actions',) if voices else ()),
                               *(AUDIO_POOL_FINISH_FIELDS if pool_finish else ()),
                               *(('coordinate_request_count_at_finish',) if 'coordinate_request_count_at_finish' in audio else ())), label)
    if 'coordinate_request_count_at_finish' in audio and audio['coordinate_request_count_at_finish'] is not None:
        _bounded_int(audio['coordinate_request_count_at_finish'], f'{label}.coordinate_request_count_at_finish', 0, 200)
    if pool_finish:
        counts = [audio[key] for key in AUDIO_POOL_FINISH_FIELDS]
        if any(value is None for value in counts):
            if not all(value is None for value in counts):
                raise ValidationError('audio final pool counts must be both observed or explicitly both unobserved')
        else:
            # Existing SoundArbiter pool/channel capacities, not cue-filter
            # counts or conclusions inferred from selected output actions.
            _bounded_int(counts[0], f'{label}.{AUDIO_POOL_FINISH_FIELDS[0]}', 0, 300)
            _bounded_int(counts[1], f'{label}.{AUDIO_POOL_FINISH_FIELDS[1]}', 0, 13)
            if counts[1] > counts[0]:
                raise ValidationError('audio busy channel count exceeds live event count')
    for key, expected in (('point', 'post_player_pre_device_mixer'),
                          ('settled', True), ('truncated', False)):
        require_value(audio[key], expected, f'{label}.{key}')
    _bounded_int(audio['completion_tail_ms'], f'{label}.completion_tail_ms', 0, profile['timeout_seconds'] * 1000)
    _bounded_int(audio['tail_draw_count'], f'{label}.tail_draw_count', 0, (1 << 32) - 1)
    config = profile['observe_audio']
    outputs = require_array(audio['outputs'], f'{label}.outputs')
    if len(outputs) > config['max_events']:
        raise ValidationError('audio event count exceeds requested bound')
    tokens = set()
    for index, value in enumerate(outputs):
        row_label = f'{label}.outputs[{index}]'
        row = require_object(value, row_label)
        finish = any(key in row for key in AUDIO_FINISH_FIELDS)
        playback = any(key in row for key in AUDIO_PLAYBACK_FIELDS)
        require_exact_keys(row, ('submission', 'event', 'owner', 'sound_id', 'resolved_samples', 'source_sample_count', 'source_ended', 'actions', 'pcm', *(('owner_role',) if voices else ()), *(AUDIO_FINISH_FIELDS if finish else ()), *(AUDIO_PLAYBACK_FIELDS if playback else ())), row_label)
        require_value(row['submission'], index, f'{row_label}.submission')
        require_value(row['source_ended'], True, f'{row_label}.source_ended')
        _bounded_int(row['event'], f'{row_label}.event', 0, (1 << 32) - 1)
        if finish:
            serial = _bounded_int(row['event_serial'], f'{row_label}.event_serial', 1, (1 << 32) - 1)
            token = (row['event'], serial)
            if token in tokens:
                raise ValidationError('audio submissions repeat one allocation token')
            tokens.add(token)
            snapshot = [row[key] for key in AUDIO_FINISH_FIELDS[1:]]
            if not (all(value is None for value in snapshot) or all(type(value) is bool for value in snapshot)):
                raise ValidationError('audio final ownership must be all boolean or explicitly all unobserved')
            if row['channel_live_at_finish'] is True and row['event_live_at_finish'] is not True:
                raise ValidationError('audio final channel requires its live allocation token')
            if row['event_live_at_finish'] is True and row['token_slot_occupied_at_finish'] is not True:
                raise ValidationError('audio live allocation requires its occupied pool slot')
        if row['owner'] is not None:
            _bounded_int(row['owner'], f'{row_label}.owner', 1, (1 << 64) - 1)
        if voices and (row['owner_role'] not in (None, 'positional', 'unit_voice', 'coordinate_request')
                       or (row['owner_role'] is None) != (row['owner'] is None)):
            raise ValidationError('audio owner role differs from its typed owner')
        if require_string(row['sound_id'], f'{row_label}.sound_id').upper() not in {name.upper() for name in config['sound_ids']}:
            raise ValidationError('audio output is outside requested sound filter')
        names = require_array(row['resolved_samples'], f'{row_label}.resolved_samples')
        if len(names) > 128 or any(type(name) is not str or not name or len(name) > 128 for name in names):
            raise ValidationError('audio sample identities exceed bounds')
        _bounded_int(row['source_sample_count'], f'{row_label}.source_sample_count', 0, (1 << 64) - 1)
        if playback:
            if type(row['source_state_alive_at_finish']) is not bool:
                raise ValidationError('audio playback source state requires an observed boolean')
            clips = require_array(row['playback_clips'], f'{row_label}.playback_clips')
            if len(clips) > 32:  # SoundEntry MAX_SAMPLES, not a playlist pass.
                raise ValidationError('audio playback clip table exceeds loaded sample bound')
            filled_total = 0
            loaded_names = set()
            for clip_index, value in enumerate(clips):
                clip_label = f'{row_label}.playback_clips[{clip_index}]'
                clip = require_object(value, clip_label)
                require_exact_keys(clip, ('name', 'filled_samples', 'pulled_samples'), clip_label)
                name = require_string(clip['name'], f'{clip_label}.name')
                if not name or len(name) > 128:
                    raise ValidationError('audio playback sample name exceeds bounds')
                filled = _bounded_int(clip['filled_samples'], f'{clip_label}.filled_samples', 0, (1 << 64) - 1)
                _bounded_int(clip['pulled_samples'], f'{clip_label}.pulled_samples', 0, filled)
                filled_total += filled
                loaded_names.add(name)
            require_value(row['source_sample_count'], filled_total, f'{row_label}.source_sample_count')
            if any(name not in loaded_names for name in names):
                raise ValidationError('audio playback starts require loaded clip identities')
        actions = require_array(row['actions'], f'{row_label}.actions')
        if (not 2 <= len(actions) <= 64
                or require_object(actions[0], 'first audio action').get('kind') != 'submitted'
                or require_object(actions[-1], 'last audio action').get('kind') not in ('stopped', 'completed')):
            raise ValidationError('audio output requires bounded submission and terminal actions')
        previous_ms = 0
        for ordinal, action in enumerate(actions):
            previous_ms = _audio_action(action, f'{row_label}.actions[]', profile,
                ('submitted', 'started', 'release', 'detach', 'stopped', 'completed'), previous_ms)
            if ordinal < len(actions) - 1 and action['kind'] in ('stopped', 'completed'):
                raise ValidationError('audio output continued after terminal action')
        pcm = require_object(row['pcm'], f'{row_label}.pcm')
        require_exact_keys(pcm, ('encoding', 'sample_count', 'finite_count', 'nonzero_count', 'formats', 'sha256', 'hex', 'truncated'), f'{row_label}.pcm')
        require_value(pcm['encoding'], 'f32le', f'{row_label}.pcm.encoding')
        require_value(pcm['truncated'], False, f'{row_label}.pcm.truncated')
        count = _bounded_int(pcm['sample_count'], f'{row_label}.pcm.sample_count', 0, config['max_samples_per_event'])
        hex_value = require_string(pcm['hex'], f'{row_label}.pcm.hex')
        if len(hex_value) != count * 8 or any(char not in '0123456789abcdef' for char in hex_value):
            raise ValidationError('PCM hex length/encoding differs from its bounded sample count')
        payload = bytes.fromhex(hex_value)
        require_value(pcm['sha256'], sha256_bytes(payload), f'{row_label}.pcm.sha256')
        samples = [sample[0] for sample in struct.iter_unpack('<f', payload)]
        require_value(pcm['finite_count'], sum(math.isfinite(sample) for sample in samples), f'{row_label}.pcm.finite_count')
        require_value(pcm['nonzero_count'], sum(sample != 0 for sample in samples), f'{row_label}.pcm.nonzero_count')
        formats = require_array(pcm['formats'], f'{row_label}.pcm.formats')
        if len(formats) > 64 or bool(formats) != bool(count):
            raise ValidationError('PCM format spans do not cover the retained samples')
        previous_start = -1
        for format_index, span in enumerate(formats):
            require_exact_keys(require_object(span, 'PCM format'), ('first_sample', 'channels', 'sample_rate'), 'PCM format')
            previous_start = _bounded_int(span['first_sample'], 'PCM first_sample', previous_start + 1, count - 1)
            if format_index == 0:
                require_value(span['first_sample'], 0, 'PCM first format')
            _bounded_int(span['channels'], 'PCM channels', 1, 65535)
            _bounded_int(span['sample_rate'], 'PCM sample_rate', 1, (1 << 32) - 1)
    if voices:
        actions = require_array(audio['voice_actions'], f'{label}.voice_actions')
        if len(actions) > config['max_events'] * 64:
            raise ValidationError('voice action count exceeds requested bound')
        previous_ms = 0
        for ordinal, value in enumerate(actions):
            row_label = f'{label}.voice_actions[{ordinal}]'
            row = require_object(value, row_label)
            require_exact_keys(row, ('owner', 'action', 'before', 'after', 'live_event_before', 'submitted_event'), row_label)
            _bounded_int(row['owner'], f'{row_label}.owner', 1, (1 << 64) - 1)
            previous_ms = _audio_action(row['action'], f'{row_label}.action', profile,
                ('queued', 'reached_head', 'destroyed'), previous_ms)
            for key in ('live_event_before', 'submitted_event'):
                if row[key] is not None:
                    _bounded_int(row[key], f'{row_label}.{key}', 0, (1 << 32) - 1)
                    require_value(row['action']['kind'], 'reached_head', f'{row_label}.action.kind')
            names = []
            for phase in ('before', 'after'):
                state = require_object(row[phase], f'{row_label}.{phase}')
                require_exact_keys(state, ('pending', 'playing'), f'{row_label}.{phase}')
                for key, name in state.items():
                    if name is not None:
                        require_string(name, f'{row_label}.{phase}.{key}')
                        if not name or len(name) > 128 or not name.isascii():
                            raise ValidationError('voice latch identity exceeds bounds')
                        names.append(name.upper())
            if not set(names).intersection(name.upper() for name in config['sound_ids']):
                raise ValidationError('voice action is outside requested sound filter')


def _gesture_observations(value: Any, profile: Mapping[str, Any], segments=()) -> int:
    label = 'observations.gesture_input'
    observation = require_object(value, label)
    local_input = _observes_local_input(profile)
    require_exact_keys(observation, ('policy', 'equal_step_order', 'tactical_extent', 'receipts',
                                     *(('keyboard_bindings',) if local_input else ())), label)
    require_value(observation['policy'], _gesture_policy(profile), f'{label}.policy')
    require_value(observation['equal_step_order'], 'commands_then_gestures', f'{label}.equal_step_order')
    dimensions = require_array(observation['tactical_extent'], f'{label}.tactical_extent')
    if len(dimensions) != 2:
        raise ValidationError(f'{label}.tactical_extent must contain exactly two dimensions')
    extent = tuple(_bounded_int(value, f'{label}.tactical_extent[{axis}]', 1, profile[key])
                   for axis, (value, key) in enumerate(zip(dimensions, ('width', 'height'))))
    receipts = require_array(observation['receipts'], f'{label}.receipts')
    requested = profile['gestures']
    if len(receipts) != len(requested):
        raise ValidationError(f'{label}.receipts differs from requested gesture count')
    sample_count = 0
    if local_input:
        bindings = require_array(observation['keyboard_bindings'], f'{label}.keyboard_bindings')
        seen_commands = set()
        for index, value in enumerate(bindings):
            binding_label = f'{label}.keyboard_bindings[{index}]'
            binding = require_object(value, binding_label)
            require_exact_keys(binding, ('command', 'first_key'), binding_label)
            command = require_string(binding['command'], f'{binding_label}.command')
            if not command or command in seen_commands:
                raise ValidationError(f'{binding_label}.command is empty or repeated')
            seen_commands.add(command)
            if binding['first_key'] is not None:
                _bounded_int(binding['first_key'], f'{binding_label}.first_key', 1, (1 << 16) - 1)
        sample_count += len(bindings)
    for index, (value, request) in enumerate(zip(receipts, requested)):
        row_label = f'{label}.receipts[{index}]'
        row = require_object(value, row_label)
        sidebar = request['gesture']['kind'] == 'sidebar'
        keyboard = request['gesture']['kind'] == 'key'
        command_bar = request['gesture']['kind'] == 'command_bar'
        minimap = request['gesture']['kind'] in ('minimap', 'minimap_object')
        drag = request['gesture']['kind'] == 'drag'
        right = _right_button_gesture(request['gesture'])
        require_exact_keys(row, ('ordinal', 'issue_after_step', 'issued_simulation_tick',
                                 'issued_binary_frame', 'gesture', 'before', 'after',
                                 'left_press_captured', 'band_box_before_release',
                                 'neutral_input_restored', 'queued_commands',
                                 *(('right_press_captured',) if right else ()),
                                 *(('sidebar',) if sidebar else ()),
                                 *(('command_bar',) if command_bar else ()),
                                 *(('keyboard',) if keyboard else ()),
                                 *(('minimap',) if minimap else ()),
                                 *(('held_cursor',) if drag and 'held_cursor' in row else ())), row_label)
        tick, frame = _segment_clock(request['issue_after_step'], segments, after_inputs=True, gesture_ordinal=index)
        for key, expected in (('ordinal', index), ('issue_after_step', request['issue_after_step']),
                              ('issued_simulation_tick', tick), ('issued_binary_frame', frame)):
            require_value(row[key], expected, f'{row_label}.{key}')
        _require_equal(row['gesture'], request['gesture'], f'{row_label}.gesture')
        gesture_extent = ((profile['width'], profile['height'])
                          if minimap else extent)
        # A drag starts on the battlefield and may end over the sidebar.
        _gesture(row['gesture'], f'{row_label}.gesture', gesture_extent,
                 (profile['width'], profile['height']))
        if command_bar:
            sample_count += _command_bar_gesture(row['command_bar'], request['gesture']['command'],
                f'{row_label}.command_bar', (profile['width'], profile['height']))
        if command_bar and request['gesture']['command'] == 'Thumb' and row['left_press_captured'] is False:
            thumb = row['command_bar']['thumb']
            states = (thumb['before'], thumb['press']['state'], thumb['release']['state'], thumb['after'])
            if (not all(state['input_locked'] for state in states[:3])
                    or any(thumb[phase]['dispatch'] is not None for phase in ('press', 'release'))
                    or any(state['closed'] != states[0]['closed'] for state in states[1:])):
                raise ValidationError(f'{row_label}.left_press_captured may be false only for an unchanged locked Thumb')
        else:
            require_value(row['left_press_captured'], not keyboard and not right, f'{row_label}.left_press_captured')
        for key, expected in (('neutral_input_restored', True),
                              ('band_box_before_release', request['gesture']['kind'] == 'drag')):
            require_value(row[key], expected, f'{row_label}.{key}')
        if right:
            require_value(row['right_press_captured'], True, f'{row_label}.right_press_captured')
        if drag and 'held_cursor' in row:
            # Captures made before the field existed omit it.
            held = require_object(row['held_cursor'], f'{row_label}.held_cursor')
            require_exact_keys(held, ('press', 'before_release'), f'{row_label}.held_cursor')
            for key in ('press', 'before_release'):
                if held[key] is not None and not require_string(held[key], f'{row_label}.held_cursor.{key}'):
                    raise ValidationError(f'{row_label}.held_cursor.{key} is empty')
        for key in ('before', 'after'):
            sample_count += _input_observation(row[key], f'{row_label}.{key}', local_input=local_input)
        if minimap:
            receipt_label = f'{row_label}.minimap'
            hit = require_object(row['minimap'], receipt_label)
            require_exact_keys(hit, ('resolved_position', 'tracker_hit', 'cell', 'world_leptons'), receipt_label)
            position = _screen_point(hit['resolved_position'], f'{receipt_label}.resolved_position', gesture_extent)
            if request['gesture']['kind'] == 'minimap':
                _require_equal(hit['resolved_position'], request['gesture']['position'], f'{receipt_label}.resolved_position')
            else:
                require_value(hit['tracker_hit'], request['gesture']['entity_id'], f'{receipt_label}.tracker_hit')
            if hit['tracker_hit'] is not None:
                _bounded_int(hit['tracker_hit'], f'{receipt_label}.tracker_hit', 1, (1 << 64) - 1)
            for field, length, low, high in [('cell', 2, 0, 65535), ('world_leptons', 3, -(1 << 31), (1 << 31) - 1)]:
                values = require_array(hit[field], f'{receipt_label}.{field}')
                if len(values) != length:
                    raise ValidationError(f'{receipt_label}.{field} requires {length} coordinates')
                for axis, value in enumerate(values):
                    _bounded_int(value, f'{receipt_label}.{field}[{axis}]', low, high)
            sample_count += 1
        if sidebar:
            sample_count += _sidebar_gesture(row['sidebar'], request['gesture']['target'],
                f'{row_label}.sidebar', (profile['width'], profile['height']))
        if keyboard:
            key_label = f'{row_label}.keyboard'
            receipt = require_object(row['keyboard'], key_label)
            require_exact_keys(receipt, ('encoded_key', 'binding_command', 'press_held',
                                        'release_cleared', *(('planning_before', 'planning_after') if 'planning_before' in receipt else ())), key_label)
            _bounded_int(receipt['encoded_key'], f'{key_label}.encoded_key', 1, (1 << 16) - 1)
            if receipt['binding_command'] is not None and not require_string(
                    receipt['binding_command'], f'{key_label}.binding_command'):
                raise ValidationError(f'{key_label}.binding_command is empty')
            if receipt['binding_command'] is not None and receipt['binding_command'] not in seen_commands:
                raise ValidationError(f'{key_label}.binding_command is absent from registered bindings')
            edge = request['gesture'].get('edge')
            if edge != 'released':
                require_value(receipt['press_held'], True, f'{key_label}.press_held')
            require_value(receipt['release_cleared'], edge not in ('pressed', 'repeat'), f'{key_label}.release_cleared')
            if 'planning_before' in receipt:
                for field in ('planning_before', 'planning_after'):
                    if type(receipt[field]) is not bool:
                        raise ValidationError(f'{key_label}.{field} must be boolean')
            if edge is not None:
                require_value(receipt['binding_command'], 'PlanningMode', f'{key_label}.binding_command')
                require_value(receipt['planning_after'], edge != 'released', f'{key_label}.planning_after')
        commands = require_array(row['queued_commands'], f'{row_label}.queued_commands')
        sample_count += len(commands)
        for number, value in enumerate(commands):
            command_label = f'{row_label}.queued_commands[{number}]'
            command = require_object(value, command_label)
            require_exact_keys(command, ('owner', 'execute_tick', 'payload'), command_label)
            if not require_string(command['owner'], f'{command_label}.owner'):
                raise ValidationError(f'{command_label}.owner is empty')
            require_value(command['execute_tick'], tick, f'{command_label}.execute_tick')
            # These are observations of actual Command values, not profile
            # orders. Preserve their serde payload without translating input
            # actions or maintaining a second gameplay-command whitelist.
            payload = command['payload']
            if isinstance(payload, str):
                if not payload:
                    raise ValidationError(f'{command_label}.payload must be a nonempty Command tag')
            else:
                payload = require_object(payload, f'{command_label}.payload')
                if len(payload) != 1 or not next(iter(payload)):
                    raise ValidationError(f'{command_label}.payload must be one tagged Command')
                require_object(next(iter(payload.values())), f'{command_label}.payload arguments')
    if sample_count > MAX_OBSERVATION_SAMPLES:
        raise ValidationError(f'{label} exceeds its retained sample budget')
    return sample_count


def _observes_effects(profile: Mapping[str, Any]) -> bool:
    return (profile.get('observe_projectiles', False) or profile.get('observe_waves', False)
            or 'observe_anim_types' in profile)


def _effects(value: Any, profile: Mapping[str, Any], label: str) -> int:
    effects = require_object(value, label)
    with_projectiles = profile.get('observe_projectiles', False)
    with_anims = 'observe_anim_types' in profile
    with_waves = profile.get('observe_waves', False)
    # Voxel rows extend the existing opt-in; preserved older receipts omit them.
    require_exact_keys(effects, ('scenario_rng_cursor',
                                *(('voxel_anims',) if 'voxel_anims' in effects else ()),
                                *(('projectiles',) if with_projectiles else ()),
                                *(('waves',) if with_waves else ()),
                                *(('animations',) if with_anims else ())), label)
    cursor = require_array(effects['scenario_rng_cursor'], f'{label}.scenario_rng_cursor')
    if len(cursor) != 2:
        raise ValidationError(f'{label}.scenario_rng_cursor must contain two indices')
    for index, number in enumerate(cursor):
        _bounded_int(number, f'{label}.scenario_rng_cursor[{index}]', 0, 249)
    anim_types = {name.translate(ASCII_UPPER) for name in profile.get('observe_anim_types', [])}
    samples = 1
    for kind in ('projectiles', 'animations', 'waves', 'voxel_anims'):
        if kind not in effects:
            continue
        rows = require_array(effects[kind], f'{label}.{kind}')
        samples += len(rows)
        if samples > MAX_OBSERVATION_SAMPLES:
            raise ValidationError(f'{label} exceeds its retained sample budget')
        previous = 0
        for index, value in enumerate(rows):
            row_label = f'{label}.{kind}[{index}]'
            row = require_object(value, row_label)
            if kind == 'voxel_anims':
                require_exact_keys(row, ('stable_id', 'native_id', 'type_id', 'owner_house',
                                         'stored_leptons', 'duration', 'marked_for_deletion',
                                         'in_logic_vector', 'object_alive', 'in_limbo',
                                         'bounce_position_bits', 'bounce_velocity_bits'), row_label)
                identity = _bounded_int(row['stable_id'], f'{row_label}.stable_id', 1, (1 << 64) - 1)
                if identity <= previous:
                    raise ValidationError(f'{row_label}.stable_id is repeated or out of order')
                previous = identity
                for field in ('native_id', 'duration'):
                    _bounded_int(row[field], f'{row_label}.{field}', -(1 << 31), (1 << 31) - 1)
                for field in ('type_id', 'owner_house'):
                    if field == 'owner_house' and row[field] is None:
                        continue
                    if not require_string(row[field], f'{row_label}.{field}'):
                        raise ValidationError(f'{row_label}.{field} is empty')
                _coordinate(row['stored_leptons'], f'{row_label}.stored_leptons', leptons=True)
                for field in ('bounce_position_bits', 'bounce_velocity_bits'):
                    bits = require_array(row[field], f'{row_label}.{field}')
                    if len(bits) != 3:
                        raise ValidationError(f'{row_label}.{field} must contain three components')
                    for component in bits:
                        _bounded_int(component, f'{row_label}.{field} component', 0, (1 << 32) - 1)
                for field in ('marked_for_deletion', 'in_logic_vector', 'object_alive', 'in_limbo'):
                    if type(row[field]) is not bool:
                        raise ValidationError(f'{row_label}.{field} must be a boolean')
                continue
            if kind == 'waves':
                require_exact_keys(row, ('stable_id', 'wave_type', 'owner_id', 'in_logic_vector',
                                         'lifetime', 'active_geometry', 'decaying', 'direction_octant',
                                         'source_leptons', 'target_leptons', 'sonic_polygon'), row_label)
                identity = _bounded_int(row['stable_id'], f'{row_label}.stable_id', 1, (1 << 64) - 1)
                if identity <= previous:
                    raise ValidationError(f'{row_label}.stable_id is repeated or out of order')
                previous = identity
                _bounded_int(row['wave_type'], f'{row_label}.wave_type', 0, 255)
                if row['owner_id'] is not None:
                    _bounded_int(row['owner_id'], f'{row_label}.owner_id', 1, (1 << 64) - 1)
                for field in ('lifetime', 'direction_octant'):
                    _bounded_int(row[field], f'{row_label}.{field}', -(1 << 31), (1 << 31) - 1)
                for field in ('source_leptons', 'target_leptons'):
                    _coordinate(row[field], f'{row_label}.{field}', leptons=True)
                for field in ('in_logic_vector', 'active_geometry', 'decaying'):
                    if type(row[field]) is not bool:
                        raise ValidationError(f'{row_label}.{field} must be a boolean')
                if row['sonic_polygon'] is not None:
                    polygon = require_array(row['sonic_polygon'], f'{row_label}.sonic_polygon')
                    if len(polygon) != 6:
                        raise ValidationError(f'{row_label}.sonic_polygon must have six points')
                    for point in polygon:
                        values = require_array(point, f'{row_label}.sonic_polygon point')
                        if len(values) != 2:
                            raise ValidationError(f'{row_label}.sonic_polygon point must have two coordinates')
                        for value in values:
                            _bounded_int(value, f'{row_label}.sonic_polygon coordinate', -(1 << 31), (1 << 31) - 1)
                continue
            common = ('stable_id', 'native_id', 'type_id', 'physical_leptons', 'in_logic_vector')
            fields = (('weapon', 'source_id', 'awaiting_anim', 'visual_frame', 'visual_countdown')
                      if kind == 'projectiles' else
                      ('stored_leptons', 'owner_entity', 'completed', 'effective_end',
                       'effective_loop_end', 'draw_flags', 'z_adjust', 'hidden',
                       'translucency_ramp', 'runtime'))
            require_exact_keys(row, (*common, *fields), row_label)
            identity = _bounded_int(row['stable_id'], f'{row_label}.stable_id', 1, (1 << 64) - 1)
            if identity <= previous:
                raise ValidationError(f'{row_label}.stable_id is repeated or out of order')
            previous = identity
            _bounded_int(row['native_id'], f'{row_label}.native_id', -(1 << 31), (1 << 31) - 1)
            if kind == 'projectiles':
                _coordinate(row['physical_leptons'], f'{row_label}.physical_leptons', leptons=True)
                if not require_string(row['weapon'], f'{row_label}.weapon'):
                    raise ValidationError(f'{row_label}.weapon is empty')
                if row['type_id'] is not None and not require_string(row['type_id'], f'{row_label}.type_id'):
                    raise ValidationError(f'{row_label}.type_id is empty')
                _bounded_int(row['source_id'], f'{row_label}.source_id', 0, (1 << 64) - 1)
                for field in ('visual_frame', 'visual_countdown'):
                    _bounded_int(row[field], f'{row_label}.{field}', 0, 255)
                booleans = ('in_logic_vector', 'awaiting_anim')
            else:
                name = require_string(row['type_id'], f'{row_label}.type_id')
                if name.translate(ASCII_UPPER) not in anim_types:
                    raise ValidationError(f'{row_label}.type_id is outside the requested animation filter')
                if row['physical_leptons'] is not None:
                    _coordinate(row['physical_leptons'], f'{row_label}.physical_leptons', leptons=True)
                _coordinate(row['stored_leptons'], f'{row_label}.stored_leptons', leptons=True)
                if row['owner_entity'] is not None:
                    _bounded_int(row['owner_entity'], f'{row_label}.owner_entity', 1, (1 << 64) - 1)
                for field in ('effective_end', 'effective_loop_end', 'z_adjust'):
                    _bounded_int(row[field], f'{row_label}.{field}', -(1 << 31), (1 << 31) - 1)
                _bounded_int(row['draw_flags'], f'{row_label}.draw_flags', 0, (1 << 32) - 1)
                _bounded_int(row['translucency_ramp'], f'{row_label}.translucency_ramp', 0, 255)
                _animation_runtime(row['runtime'], f'{row_label}.runtime')
                booleans = ('in_logic_vector', 'completed', 'hidden')
            for field in booleans:
                if type(row[field]) is not bool:
                    raise ValidationError(f'{row_label}.{field} must be a boolean')
    return samples


def _observations(value: Any, profile: Mapping[str, Any], final: Mapping[str, Any], *,
                  building_state: bool = True, docking_state: bool = True,
                  walk_state: bool = True, disk_laser_state: bool = True) -> dict[str, Any]:
    label = 'observations'
    observations = require_object(value, label)
    gesture_input = 'gestures' in profile
    sidebar = 'observe_sidebar_steps' in profile
    effects = _observes_effects(profile)
    if any(profile.get(key, False) for key in ('observe_temporal', 'observe_cloak', 'observe_radiation_beams')) and not (walk_state and disk_laser_state):
        raise ValidationError('requested owner observations require the current v8 observation policy')
    if effects and not walk_state:
        raise ValidationError('effect observations require the current observation policy')
    if (gesture_input or sidebar) and not walk_state:
        raise ValidationError('gesture/sidebar observations require the current observation policy')
    require_exact_keys(observations, ('policy', 'owners', 'commands', 'frames',
                                     *(('audio',) if 'observe_audio' in profile else ()),
                                     *(('electric_bolt_draws',) if profile.get('observe_electric_bolts', False) else ()),
                                     *(('radiation_beam_draws',) if profile.get('observe_radiation_beams', False) else ()),
                                     *(('load_segments',) if profile.get('allow_load_segments', False) else ()),
                                     *(('gesture_input',) if gesture_input else ()),
                                     *(('sidebar',) if sidebar else ()),
                                     *(('type_filter',) if 'observe_types' in profile else ()),
                                     *(('rule_types',) if building_state else ())), label)
    segments = _load_segments(observations.get('load_segments'), profile)
    if 'observe_audio' in profile:
        _audio_observation(observations['audio'], profile)
    policy = ((OBSERVATION_POLICY if disk_laser_state else WALK_OBSERVATION_POLICY) if walk_state else
              DOCKING_OBSERVATION_POLICY if docking_state else
              BUILDING_OBSERVATION_POLICY if building_state else TRAJECTORY_OBSERVATION_POLICY)
    require_value(observations['policy'], policy, f'{label}.policy')
    if building_state:
        _rule_types(observations['rule_types'])
    type_filter = profile.get('observe_types')
    if type_filter is not None:
        if not (building_state and docking_state):
            raise ValidationError('type-filtered observations require the current observation policy')
        _require_equal(observations['type_filter'], type_filter, f'{label}.type_filter')
        known_types = {row['type_id'] for row in observations['rule_types']}
        if any(name not in known_types for name in type_filter):
            raise ValidationError('profile.observe_types contains a type absent from rule_types')
    owners = profile.get('observe_owners', [])
    _require_equal(observations['owners'], owners, f'{label}.owners')
    commands = require_array(observations['commands'], f'{label}.commands')
    requested = profile.get('commands', [])
    if len(commands) != len(requested):
        raise ValidationError('observations.commands differs from requested command count')
    binding_samples = 0
    for index, (value, request) in enumerate(zip(commands, requested)):
        row_label = f'{label}.commands[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('ordinal', 'issue_after_step', 'issued_simulation_tick',
                                 'envelope_execute_tick', 'owner', 'payload',
                                 *(('bindings',) if 'bindings' in row and profile['schema_version'] == PROFILE_V3 else ())), row_label)
        tick, _ = _segment_clock(request['issue_after_step'], segments)
        for key, expected in (('ordinal', index), ('issue_after_step', request['issue_after_step']),
                              ('issued_simulation_tick', tick),
                              ('envelope_execute_tick', tick), ('owner', request['owner'])):
            require_value(row[key], expected, f'{row_label}.{key}')
        binding_samples += _command_bindings(row, request, observations.get('rule_types', []), row_label)
    frames = require_array(observations['frames'], f'{label}.frames')
    ticks = profile['ticks']
    if len(frames) != ticks + 1:
        raise ValidationError(f'observations.frames must contain exactly {ticks + 1} rows including L0')
    seen = set()
    sample_count = binding_samples
    if gesture_input:
        sample_count += _gesture_observations(observations['gesture_input'], profile, segments)
    if 'observe_audio' in profile:
        sample_count += sum(_sound_state(row['restored_audio_state'], 'restored_audio_state', profile=profile)
                            for row in segments)
    if sidebar:
        sample_count += _sidebar_frames(observations['sidebar'], profile)
    previous_ms = -1
    expected_cells = profile.get('terrain_cells', [])
    for step, value in enumerate(frames):
        row_label = f'{label}.frames[{step}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('completed_steps', 'simulation_tick', 'binary_frame',
                                 'total_simulation_ms', 'actors', 'missing_actor_ids', 'terrain',
                                 *(('input',) if gesture_input else ()),
                                 *(('effects',) if effects else ()),
                                 *(('lasers',) if profile.get('observe_lasers', False) else ()),
                                 *(('electric_bolts',) if _observes_electric_step(profile, step) else ()),
                                 *(('radiation_beams',) if profile.get('observe_radiation_beams', False) else ()),
                                 *(('bombs',) if profile.get('observe_bombs', False) else ()),
                                 *(('crates',) if profile.get('observe_crates', False) else ()),
                                 *(('audio_state',) if 'observe_audio' in profile else ()),
                                 *(('houses',) if docking_state else ())), row_label)
        tick, binary_frame = _segment_clock(step, segments)
        for key, expected in (('completed_steps', step), ('simulation_tick', tick), ('binary_frame', binary_frame)):
            require_value(row[key], expected, f'{row_label}.{key}')
        milliseconds = _integer(row, 'total_simulation_ms')
        for segment in segments:
            if segment['after_step'] == step - 1:
                previous_ms = segment['after']['total_simulation_ms']
        if milliseconds <= previous_ms:
            raise ValidationError(f'{row_label}.total_simulation_ms did not increase')
        if step == 0:
            require_value(milliseconds, 0, f'{row_label}.total_simulation_ms')
        previous_ms = milliseconds
        actors = require_array(row['actors'], f'{row_label}.actors')
        present = set()
        previous_id = 0
        for index, value in enumerate(actors):
            actor_label = f'{row_label}.actors[{index}]'
            identity, owner = _actor(value, actor_label, building_state=building_state,
                                     docking_state=docking_state, walk_state=walk_state,
                                     action_line_inputs=profile.get('observe_action_line_inputs', False),
                                     disguise_inputs=profile.get('observe_disguise_inputs', False),
                                     lasers=profile.get('observe_lasers', False) or profile.get('observe_electric_bolts', False),
                                     bombs=profile.get('observe_bombs', False),
                                     temporal=profile.get('observe_temporal', False),
                                     cloak=profile.get('observe_cloak', False),
                                     spawns=profile.get('observe_spawns', False),
                                     damage_smoke=profile.get('observe_electric_bolts', False))
            if identity <= previous_id:
                raise ValidationError(f'{actor_label}.stable_id is repeated or out of order')
            if identity not in seen and owner not in owners:
                raise ValidationError(f'{actor_label}.owner is outside the requested Houses')
            if identity not in seen and type_filter is not None and value['type_id'] not in type_filter:
                raise ValidationError(f'{actor_label}.type_id is outside the requested type filter')
            previous_id = identity
            present.add(identity)
        seen.update(present)
        missing = require_array(row['missing_actor_ids'], f'{row_label}.missing_actor_ids')
        for index, identity in enumerate(missing):
            _bounded_int(identity, f'{row_label}.missing_actor_ids[{index}]', 1, (1 << 64) - 1)
        if list(sorted(set(missing))) != list(missing) or present & set(missing):
            raise ValidationError(f'{row_label}.missing_actor_ids must be sorted, unique and absent')
        if present | set(missing) != seen:
            raise ValidationError(f'{row_label} omitted a previously observed stable actor')
        terrain = require_array(row['terrain'], f'{row_label}.terrain')
        if len(terrain) != len(expected_cells):
            raise ValidationError(f'{row_label}.terrain count differs from the requested cells')
        for index, (value, expected) in enumerate(zip(terrain, expected_cells)):
            _terrain(value, expected, f'{row_label}.terrain[{index}]')
        sample_count += len(actors) + len(missing) + len(terrain)
        sample_count += sum(len(cell.get('terrain_instances', [])) for cell in terrain)
        if effects:
            sample_count += _effects(row['effects'], profile, f'{row_label}.effects')
        if profile.get('observe_lasers', False):
            sample_count += _lasers(row['lasers'], f'{row_label}.lasers',
                                    disk_laser_state=walk_state and disk_laser_state)
        if _observes_electric_step(profile, step):
            sample_count += _electric_bolts(row['electric_bolts'], f'{row_label}.electric_bolts')
        if profile.get('observe_radiation_beams', False):
            sample_count += _radiation_beams(row['radiation_beams'], f'{row_label}.radiation_beams')
        if profile.get('observe_bombs', False):
            sample_count += _bombs(row['bombs'], f'{row_label}.bombs')
        if profile.get('observe_crates', False):
            sample_count += _crate_slots(row['crates'], f'{row_label}.crates')
        if gesture_input:
            sample_count += _input_observation(row['input'], f'{row_label}.input',
                                                local_input=_observes_local_input(profile))
        if 'observe_audio' in profile:
            sample_count += _sound_state(row['audio_state'], f'{row_label}.audio_state', profile=profile)
            if any(actor['stable_id'] not in present for actor in row['audio_state']['actors']):
                raise ValidationError('sound-state actor is absent from the observed actor frame')
        if docking_state:
            sample_count += _houses(row['houses'], owners, f'{row_label}.houses',
                                    profile.get('observe_super_weapons', False),
                                    profile.get('observe_diplomacy', False))
        if building_state:
            sample_count += sum(len(actor['building']['animation_slots']) for actor in actors
                                if actor['category'] == 'Structure')
        if profile.get('observe_spawns', False):
            sample_count += sum(1 + len(actor['spawns']['slots']) for actor in actors
                                if actor['spawns'] is not None)
        if profile.get('observe_temporal', False):
            sample_count += sum(1 + len(actor['temporal']['cargo']['passengers'])
                                if actor['temporal']['cargo'] is not None else 1
                                for actor in actors)
        if profile.get('observe_cloak', False):
            sample_count += sum(actor['cloak'] is not None for actor in actors)
        if sample_count > MAX_OBSERVATION_SAMPLES:
            raise ValidationError('observations exceeds its retained sample budget')
    if profile.get('observe_electric_bolts', False):
        sample_count += _electric_bolt_draws(observations['electric_bolt_draws'], profile, segments,
                                             observations.get('audio', {}).get('tail_draw_count', 0))
        if sample_count > MAX_OBSERVATION_SAMPLES:
            raise ValidationError('observations exceeds its retained sample budget')
    if profile.get('observe_radiation_beams', False):
        sample_count += _radiation_beam_draws(observations['radiation_beam_draws'], profile, segments,
                                             observations.get('audio', {}).get('tail_draw_count', 0))
        if sample_count > MAX_OBSERVATION_SAMPLES:
            raise ValidationError('observations exceeds its retained sample budget')
    require_value(previous_ms, final['total_simulation_ms'], 'observations final total_simulation_ms')
    for index, segment in enumerate(segments):
        prior = (segments[index - 1]['after'] if index and segments[index - 1]['after_step'] == segment['after_step']
                 else frames[segment['after_step']])
        require_value(segment['before']['total_simulation_ms'], prior['total_simulation_ms'], 'load segment before time')
    return dict(observations)


def _crate_slots(value: Any, label: str) -> int:
    slots = require_array(value, label)
    if len(slots) > 256:
        raise ValidationError(f'{label} exceeds the native slot capacity')
    previous = -1
    for index, value in enumerate(slots):
        row_label = f'{label}[{index}]'
        row = require_object(value, row_label)
        require_exact_keys(row, ('slot', 'cell', 'start_frame', 'aux', 'duration', 'overlay'), row_label)
        slot = _bounded_int(row['slot'], f'{row_label}.slot', 0, 255)
        if slot <= previous:
            raise ValidationError(f'{label} slot identities must increase strictly')
        previous = slot
        cell = require_array(row['cell'], f'{row_label}.cell')
        if len(cell) != 2:
            raise ValidationError(f'{row_label}.cell requires two coordinates')
        for axis, coordinate in enumerate(cell):
            _bounded_int(coordinate, f'{row_label}.cell[{axis}]', -32768, 32767)
        if cell == [0, 0]:
            raise ValidationError(f'{row_label} cannot retain an empty slot')
        for field in ('start_frame', 'duration'):
            _bounded_int(row[field], f'{row_label}.{field}', -(1 << 31), (1 << 31) - 1)
        _bounded_int(row['aux'], f'{row_label}.aux', 0, (1 << 32) - 1)
        if row['overlay'] is not None:
            overlay = require_object(row['overlay'], f'{row_label}.overlay')
            require_exact_keys(overlay, ('id', 'data'), f'{row_label}.overlay')
            if overlay['id'] is not None:
                _bounded_int(overlay['id'], f'{row_label}.overlay.id', 0, 255)
            _bounded_int(overlay['data'], f'{row_label}.overlay.data', 0, 255)
    return len(slots)


def validate_capture(directory: Path, profile: Mapping[str, Any],
                     identities: Mapping[str, Mapping[str, Any]], *,
                     legacy_clock: bool = False, prior_observations: bool = False,
                     prior_trajectory: bool = False, building_only: bool = False,
                     docking_only: bool = False, walk_only: bool = False) -> _Capture:
    """Check child semantics/bytes against independently checked input identities.

    Identities describe original runtime paths. Retained copies have their own real
    snapshots; offline callers check their bytes before passing these identities.
    """
    _profile_extensions(profile, production_commands=not (legacy_clock or prior_observations or prior_trajectory))
    if (legacy_clock or prior_observations) and profile['schema_version'] != PROFILE_V1:
        raise ValidationError('historical child schemas require profile v1')
    require_directory(directory, 'child output')
    manifest_snapshot, manifest = load_json_file(directory / 'capture.json', 'capture manifest',
                                                maximum_length=MAX_RECEIPT_BYTES)
    expected_schema = (LEGACY_CHILD_SCHEMA if legacy_clock else
                       PRIOR_CHILD_SCHEMA if prior_observations else
                       TRAJECTORY_CHILD_SCHEMA if prior_trajectory else
                       BUILDING_CHILD_SCHEMA if building_only else
                       DOCKING_CHILD_SCHEMA if docking_only else
                       WALK_CHILD_SCHEMA if walk_only else CHILD_SCHEMA)
    require_value(manifest.get('schema_version'),
                  expected_schema, 'schema_version')
    if manifest.get('status') != 'COMPLETE':
        raise ValidationError(f'child did not complete: {manifest.get("failure", manifest.get("status"))}')
    extra_names = {'dropship-open.bgra', 'dropship-picked.bgra'} if 'dropship_loadout' in profile else set()
    if {path.name for path in directory.iterdir()} != {'capture.json', 'frame.bgra'} | extra_names:
        raise ValidationError('child output files differ from the requested capture artifacts')
    for key in ('native_comparator', 'parity_certification'):
        require_value(manifest.get(key), 'NONE', key)
    child_profile = require_object(manifest.get('profile'), 'profile')
    require_value(child_profile.get('sha256'), identities['profile']['sha256'], 'profile.sha256')
    # The camera profile echoes wheel distance as an f64 even for an integer
    # input. Keep every other field type-strict, including the UI percentages.
    request = dict(profile)
    if 'wheel_zoom' in (presentation := profile.get('presentation', {})):
        request['presentation'] = dict(presentation, wheel_zoom=float(presentation['wheel_zoom']))
    _require_equal(child_profile.get('request'), request, 'profile.request')
    inputs = require_object(manifest.get('inputs'), 'inputs')
    contract = require_object(manifest.get('contract'), 'contract')
    require_value(contract.get('sha256'), identities['contract']['sha256'], 'contract.sha256')
    for name in ('config', 'executable'):
        _identity(inputs.get(name), identities[name], f'inputs.{name}')

    ticks = _integer(profile, 'ticks')
    segments = _load_segments(require_object(manifest.get('observations', {}), 'observations').get('load_segments'), profile)
    require_value(manifest.get('exact_step_count'), ticks, 'exact_step_count')
    initial = require_object(manifest.get('initial'), 'initial')
    final = require_object(manifest.get('final'), 'final')
    for name in ('simulation_tick', 'binary_frame', 'total_simulation_ms'):
        require_value(initial.get(name), 0, f'initial.{name}')
        _integer(final, name)
    for state in (initial, final):
        _integer(state, 'deterministic_state_hash')
    for name, expected in zip(('simulation_tick', 'binary_frame'), _segment_clock(ticks, segments)):
        require_value(final.get(name), expected, f'final.{name}')
    if ticks == 0:
        _require_equal(dict(final), dict(initial), 'zero-step final state')
        for name in ('first_exact_step', 'last_exact_step'):
            require_value(manifest.get(name), None, name)
    else:
        if final['total_simulation_ms'] <= initial['total_simulation_ms']:
            raise ValidationError('simulation time did not advance')
        for name, before in (('first_exact_step', 0), ('last_exact_step', ticks - 1)):
            receipt = require_object(manifest.get(name), name)
            for key, expected in zip(('tick', 'binary_frame'), _segment_clock(before, segments, after_inputs=True)):
                require_value(receipt.get(f'{key}_before'), expected, f'{name}.{key}_before')
                require_value(receipt.get(f'{key}_after'), expected + 1, f'{name}.{key}_after')

    startup = require_object(manifest.get('startup'), 'startup')
    for key, expected in (('seed', profile.get('seed')), ('seed_source', 'Controlled'),
                          ('seed_authority_certifying', True),
                          ('classification', 'AcceptedExplicitFixedBattle')):
        require_value(startup.get(key), expected, f'startup.{key}')
    _integer(startup, 'correlation', 1)
    source = require_object(manifest.get('map_source'), 'map_source')
    if source.get('kind') == 'generated':
        # These are consumed .SED bytes, not bytes of an authored/generated map.
        # Name-only legacy Generated sources cannot certify a sealed capture.
        seed_name = require_string(source.get('seed_name'), 'map_source.seed_name')
        launch = require_object(profile.get('launch'), 'profile.launch')
        map_name = require_string(launch.get('selected_map_file'),
                                  'profile.launch.selected_map_file')
        require_value(seed_name, map_name, 'map_source.seed_name')
        if not seed_name.lower().endswith('.sed'):
            raise ValidationError('map_source.seed_name must end in .SED')
        seed_source = require_object(source.get('seed_source'), 'map_source.seed_source')
        require_sha256(seed_source.get('source_sha256'), 'map_source.seed_source.source_sha256')
        _integer(seed_source, 'payload_len', 1)
        if not require_string(seed_source.get('path'), 'map_source.seed_source.path'):
            raise ValidationError('empty map_source.seed_source.path')
    else:
        require_sha256(source.get('source_sha256'), 'map_source.source_sha256')
        _integer(source, 'payload_len', 1)
        if source.get('kind') == 'loose':
            path = require_string(source.get('path'), 'map_source.path')
            if not path:
                raise ValidationError('empty map source path')
        elif source.get('kind') == 'mix':
            for name in ('logical_name', 'source_archive'):
                if not require_string(source.get(name), f'map_source.{name}'):
                    raise ValidationError(f'empty map_source.{name}')
            require_int(source.get('entry_id'), 'map_source.entry_id')
        elif source.get('kind') == 'bundled':
            if not require_string(source.get('logical_name'), 'map_source.logical_name'):
                raise ValidationError('empty bundled map name')
        else:
            raise ValidationError('map source must be a loose, MIX, bundled, or consumed .SED file')
    lifecycle = require_object(manifest.get('lifecycle'), 'lifecycle')
    for key, expected in (('window_hidden', True), ('window_focused', False),
                          ('focus_violations', 0), ('input_violations', 0)):
        require_value(lifecycle.get(key), expected, f'lifecycle.{key}')
    render = require_object(manifest.get('render'), 'render')
    if 'cursor_position' in profile:
        _require_equal(render.get('cursor_position'), [float(value) for value in profile['cursor_position']],
                       'render.cursor_position')
    elif 'cursor_position' in render:
        raise ValidationError('render.cursor_position requires profile.cursor_position')
    if 'frame_wall_mean_ms' in render:
        mean = render['frame_wall_mean_ms']
        if type(mean) not in (int, float) or not 0 <= mean <= 3.4028234663852886e38 or not math.isfinite(mean):
            raise ValidationError('render.frame_wall_mean_ms must be finite and nonnegative')
    if legacy_clock or prior_observations:
        if 'observations' in manifest or 'camera' in render:
            raise ValidationError('historical child cannot declare v4 observations/camera')
        observations = None
    else:
        observations = _observations(manifest.get('observations'), profile, final,
                                     building_state=not prior_trajectory,
                                     docking_state=not (prior_trajectory or building_only),
                                     walk_state=not (prior_trajectory or building_only or docking_only),
                                     disk_laser_state=not walk_only)
        camera = require_object(render.get('camera'), 'render.camera')
        require_exact_keys(camera, ('requested_cell', 'top_left', 'zoom'), 'render.camera')
        _require_equal(camera['requested_cell'], profile.get('camera_cell'), 'render.camera.requested_cell')
        top_left = require_array(camera['top_left'], 'render.camera.top_left')
        if len(top_left) != 2:
            raise ValidationError('render.camera.top_left must contain exactly two coordinates')
        for key, value in (('top_left[0]', top_left[0]), ('top_left[1]', top_left[1]), ('zoom', camera['zoom'])):
            if (type(value) not in (int, float) or abs(value) > 3.4028234663852886e38
                    or not math.isfinite(value)):
                raise ValidationError(f'render.camera.{key} must be a finite number')
        if camera['zoom'] <= 0:
            raise ValidationError('render.camera.zoom must be positive')
    if legacy_clock:
        if 'presentation_clock' in render or 'neutral_input' in render:
            raise ValidationError('legacy child v2 cannot declare presentation_clock or neutral_input')
        clock = {'policy': 'legacy-wall-clock'}
    else:
        clock = _presentation_clock(render.get('presentation_clock'), ticks,
                                    segments if profile.get('allow_load_segments', False) else None,
                                    observe_tooltips=profile.get('observe_tooltips', False))
        neutral = require_object(render.get('neutral_input'), 'render.neutral_input')
        require_exact_keys(neutral, ('static_default_cursor', 'camera_input_idle'),
                           'render.neutral_input')
        for key in neutral:
            require_value(neutral[key], True, f'render.neutral_input.{key}')
    for key in ('ready', 'sidebar_view_present'):
        require_value(render.get(key), True, f'render.{key}')
    width, height = _integer(profile, 'width', 1), _integer(profile, 'height', 1)
    _require_equal(render.get('surface_extent'), [width, height], 'render.surface_extent')
    if 'presentation' in profile:
        # A zoomed battle frame is the window over the zoom.
        extent = require_array(render.get('internal_extent'), 'render.internal_extent')
        if len(extent) != 2:
            raise ValidationError('render.internal_extent must contain exactly two dimensions')
        for axis, limit in enumerate((width, height)):
            _bounded_int(extent[axis], f'render.internal_extent[{axis}]', 1, limit)
    else:
        _require_equal(render.get('internal_extent'), [width, height], 'render.internal_extent')
    unit_atlas = _unit_atlas(render.get('unit_atlas'))
    frame = require_object(manifest.get('frame'), 'frame')
    frame_snapshot = require_regular_file(directory / 'frame.bgra', 'frame',
                                          exact_length=width * height * 4)
    for key, expected in (('file_name', 'frame.bgra'), ('width', width), ('height', height),
                          ('row_stride', width * 4), ('byte_length', frame_snapshot.byte_length),
                          ('sha256', frame_snapshot.sha256), ('pixel_layout', 'BGRA8')):
        require_value(frame.get(key), expected, f'frame.{key}')
    if frame.get('surface_format') not in ('Bgra8Unorm', 'Bgra8UnormSrgb'):
        raise ValidationError('unsupported frame.surface_format')
    extra_frames = []
    if 'dropship_loadout' in profile:
        loadout = require_object(manifest.get('dropship_loadout'), 'dropship_loadout')
        require_exact_keys(loadout, ('open', 'picked', 'candidates', 'visible_candidates', 'money_before',
                                     'money_after', 'picks_accepted', 'attempts'), 'dropship_loadout')
        candidates = require_array(loadout['candidates'], 'dropship_loadout.candidates')
        if any(type(candidate) is not str or not candidate for candidate in candidates):
            raise ValidationError('dropship_loadout.candidates must contain type IDs')
        visible = require_array(loadout['visible_candidates'], 'dropship_loadout.visible_candidates')
        _require_equal(visible, candidates[:8], 'dropship_loadout.visible_candidates')
        for key in ('money_before', 'money_after'):
            _bounded_int(loadout[key], f'dropship_loadout.{key}', -(1 << 31), (1 << 31) - 1)
        attempts = require_array(loadout['attempts'], 'dropship_loadout.attempts')
        accepted = require_array(loadout['picks_accepted'], 'dropship_loadout.picks_accepted')
        if len(attempts) != len(profile['dropship_loadout']['picks']):
            raise ValidationError('dropship_loadout.attempts must cover every requested pick')
        observed_accepted = []
        for requested, attempt in zip(profile['dropship_loadout']['picks'], attempts):
            attempt = require_object(attempt, 'dropship_loadout.attempt')
            require_exact_keys(attempt, ('type_id', 'accepted'), 'dropship_loadout.attempt')
            require_value(attempt['type_id'], requested, 'dropship_loadout.attempt.type_id')
            if type(attempt['accepted']) is not bool:
                raise ValidationError('dropship_loadout.attempt.accepted must be boolean')
            if attempt['accepted']:
                if requested not in candidates:
                    raise ValidationError('accepted dropship pick is absent from candidates')
                observed_accepted.append(requested)
        _require_equal(accepted, observed_accepted, 'dropship_loadout.picks_accepted')
        for field, name in (('open', 'dropship-open.bgra'), ('picked', 'dropship-picked.bgra')):
            artifact = require_object(loadout[field], f'dropship_loadout.{field}')
            snapshot = require_regular_file(directory / name, name, exact_length=width * height * 4)
            for key, expected in (('file_name', name), ('width', width), ('height', height),
                                  ('row_stride', width * 4), ('byte_length', snapshot.byte_length),
                                  ('sha256', snapshot.sha256), ('pixel_layout', 'BGRA8'),
                                  ('surface_format', frame['surface_format'])):
                require_value(artifact.get(key), expected, f'dropship_loadout.{field}.{key}')
            extra_frames.append(snapshot)
    elif 'dropship_loadout' in manifest:
        raise ValidationError('unrequested dropship_loadout receipt')
    assert_snapshot_unchanged(manifest_snapshot, 'capture manifest')
    assert_snapshot_unchanged(frame_snapshot, 'frame')
    for snapshot in extra_frames:
        assert_snapshot_unchanged(snapshot, str(snapshot.path))
    evidence = {'manifest': manifest_snapshot.public_identity(),
                'frame': frame_snapshot.public_identity(), 'map_source': dict(source),
                'initial': dict(initial), 'final': dict(final), 'exact_step_count': ticks,
                'unit_atlas': unit_atlas}
    for metadata in ('cursor_position', 'frame_wall_mean_ms'):
        if metadata in render:
            evidence[metadata] = render[metadata]
    if not legacy_clock:
        evidence['presentation_clock'] = clock
        evidence['neutral_input'] = dict(neutral)
    if observations is not None:
        evidence['observations'] = observations
        evidence['camera'] = dict(camera)
    if extra_frames:
        evidence['dropship_loadout'] = dict(loadout)
    return _Capture(evidence, manifest_snapshot, frame_snapshot, frame['surface_format'], clock,
                    tuple(extra_frames))


def vera20k_executable(executable: Path | None = None, build_label: str | None = None,
                       build_profile: str | None = None) -> Path:
    """The release or fast vera20k to run: `executable`, the one in build label
    `build_label`, or the one this checkout recorded, of `build_profile` when given."""
    if executable is not None and (build_label is not None or build_profile is not None):
        raise ValidationError('executable is mutually exclusive with build_label and build_profile')
    if build_profile is not None and build_profile not in CAPTURE_PROFILES:
        raise ValidationError('build_profile must be release or fast')
    wanted = build_profile or ' or '.join(CAPTURE_PROFILES)
    if build_label is not None:
        executable, found = resolve_labeled_binary(ROOT, build_label, 'vera20k', build_profile)
        if executable is None:
            raise ValidationError(f'no verified {wanted} vera20k in build label {build_label!r}')
        if found not in CAPTURE_PROFILES:
            raise ValidationError(f'build label {build_label!r} holds a {found} vera20k; '
                                  'captures need release or fast')
    if executable is None:
        # A checkout may have recorded both builds, each from its own source
        # revision; never pick one silently.
        recorded = [path for profile in ((build_profile,) if build_profile else CAPTURE_PROFILES)
                    if (path := resolve_binary(ROOT, 'vera20k', profile)[0]) is not None]
        if len(recorded) > 1:
            raise ValidationError('release and fast vera20k are both recorded for this checkout; '
                                  'pass --build-profile')
        if not recorded:
            raise ValidationError(f'no verified {wanted} vera20k; build with tools.cargo_run first')
        executable, = recorded
    return executable


def capture(*, profile_path: Path, contract_path: Path, output: Path,
            working_directory: Path, executable: Path | None = None,
            build_label: str | None = None, build_profile: str | None = None) -> dict[str, Any]:
    profile_snapshot, profile = load_json_file(profile_path, 'map observation profile')
    _profile_extensions(profile)
    # Only wrapper resource budgets are interpreted here. Rust owns launch admission.
    timeout = _integer(profile, 'timeout_seconds', 1)
    contract = load_contract(contract_path)
    reject_denied_environment(contract)
    if timeout > contract.document['absolute_max_child_timeout_seconds']:
        raise ValidationError('profile timeout exceeds checked contract maximum')
    cwd = require_directory(working_directory, 'working directory')
    executable = vera20k_executable(executable, build_label, build_profile)
    snapshots = {'profile': profile_snapshot, 'contract': contract.snapshot,
                 'config': require_regular_file(cwd / 'VERA.INI', 'config'),
                 'executable': require_regular_file(executable, 'executable')}
    run = create_directory_exclusive(output, 'observation output')
    for name, filename in COPIES.items():
        write_bytes_exclusive(run / filename, snapshots[name].raw)
    child_output = run / 'child-output'
    command = [str(snapshots['executable'].path), '--tactical-capture', 'map-observe-v1',
               '--profile', str(profile_snapshot.path), '--contract', str(contract.path),
               '--output', str(child_output)]
    started = utc_now()
    child = run_child(command, cwd=cwd, temporary_directory=run, timeout_seconds=timeout)
    errors = list(child.errors)
    if child.timed_out:
        errors.append('observation child timed out')
    if child.exit_status != 0:
        errors.append(f'observation child exit status: {child.exit_status}')
    for name, snapshot in snapshots.items():
        try:
            assert_snapshot_unchanged(snapshot, name)
        except ValidationError as exc:
            errors.append(str(exc))
    capture_evidence = None
    try:
        capture_evidence = validate_capture(
            child_output, profile, {name: snapshot.public_identity()
                                    for name, snapshot in snapshots.items()}).evidence
    except (ValidationError, OSError) as exc:
        errors.append(str(exc))
    unexpected = {path.name for path in run.iterdir()} - {*COPIES.values(), 'child-output'}
    if unexpected:
        errors.append(f'unexpected wrapper output: {sorted(unexpected)}')
    # Runtime still consumes the originals; retained copies seal later validation.
    for name, filename in COPIES.items():
        try:
            copy = require_regular_file(run / filename, f'{name} copy')
            _content_identity(snapshots[name].public_identity(), copy, f'{name} copy')
        except ValidationError as exc:
            errors.append(str(exc))
    artifacts = {}
    for name, raw in (('stdout.log', child.stdout), ('stderr.log', child.stderr)):
        write_bytes_exclusive(run / name, raw)
        artifacts[name] = {'byte_length': len(raw), 'sha256': sha256_bytes(raw)}
    report = {'schema_version': RUN_SCHEMA,
              'status': 'VALID' if not errors else 'INVALID', 'errors': errors,
              'started_at_utc': started, 'finished_at_utc': utc_now(),
              'command': command, 'working_directory': str(cwd),
              'inputs': {name: value.public_identity() for name, value in snapshots.items()},
              'child': {'pid': child.pid, 'exit_status': child.exit_status,
                        'timed_out': child.timed_out, 'timeout_seconds': timeout,
                        'cleanup_scope': 'exact-child-pid-only'},
              'logs': artifacts, 'capture': capture_evidence,
              'native_comparator': 'NONE', 'parity_certification': 'NONE'}
    write_json_exclusive(run / 'run.json', report, maximum_length=MAX_RECEIPT_BYTES,
                         compact=True)
    return report


def _load_run(directory: Path, allow_legacy_inputs: bool,
              allow_legacy_clock: bool = False) -> _CheckedRun:
    directory = require_directory(directory, 'observation run')
    run_snapshot, report = load_json_file(directory / 'run.json', 'observation run receipt',
                                         maximum_length=MAX_RECEIPT_BYTES)
    schema = report.get('schema_version')
    legacy = schema == LEGACY_RUN_SCHEMA
    if schema not in (RUN_SCHEMA, WALK_RUN_SCHEMA, DOCKING_RUN_SCHEMA, BUILDING_RUN_SCHEMA,
                      TRAJECTORY_RUN_SCHEMA, PRIOR_RUN_SCHEMA,
                      LEGACY_CLOCK_RUN_SCHEMA, LEGACY_RUN_SCHEMA):
        raise ValidationError(f'unsupported observation wrapper schema: {schema!r}')
    if legacy and not allow_legacy_inputs:
        raise ValidationError('legacy run v1 has no sealed config/contract copies; '
                              'use --allow-legacy-inputs to revalidate the original files')
    legacy_clock = schema in (LEGACY_CLOCK_RUN_SCHEMA, LEGACY_RUN_SCHEMA)
    prior_observations = schema == PRIOR_RUN_SCHEMA
    prior_trajectory = schema == TRAJECTORY_RUN_SCHEMA
    building_only = schema == BUILDING_RUN_SCHEMA
    docking_only = schema == DOCKING_RUN_SCHEMA
    walk_only = schema == WALK_RUN_SCHEMA
    if legacy_clock and not allow_legacy_clock:
        raise ValidationError('legacy wall-clock evidence requires --allow-legacy-clock; '
                              'it has no deterministic presentation schedule')
    copies = {'profile': 'profile.json'} if legacy else COPIES
    expected_files = {*copies.values(), 'run.json', 'stdout.log', 'stderr.log', 'child-output'}
    if {path.name for path in directory.iterdir()} != expected_files:
        raise ValidationError(f'observation run must contain exactly {sorted(expected_files)}')
    require_value(report.get('status'), 'VALID', 'run.status')
    require_value(report.get('errors'), [], 'run.errors')
    for key in ('native_comparator', 'parity_certification'):
        require_value(report.get(key), 'NONE', f'run.{key}')
    recorded = require_object(report.get('inputs'), 'run.inputs')
    identities = {name: _recorded_identity(recorded.get(name), f'run.inputs.{name}')
                  for name in (*COPIES, 'executable')}
    inputs = {}
    provenance = {}
    for name, identity in identities.items():
        if name in copies:
            path = directory / copies[name]
            provenance[name] = 'SEALED_COPY'
        else:
            path = Path(identity['path'])
            provenance[name] = ('EXTERNALLY_REVALIDATED_UNSEALED' if name != 'executable'
                                else 'EXTERNALLY_REVALIDATED')
        inputs[name] = require_regular_file(path, f'{name} evidence')
        _content_identity(identity, inputs[name], f'run.inputs.{name}')
    # The current environment is irrelevant to an offline check. The recorded
    # contract is checked structurally, without requiring today's checkout bytes.
    contract = load_contract(inputs['contract'].path, require_repository_bytes=False)
    profile_snapshot, profile = load_json_file(inputs['profile'].path, 'retained profile')
    _profile_extensions(profile)
    timeout = _integer(profile, 'timeout_seconds', 1)
    if timeout > contract.document['absolute_max_child_timeout_seconds']:
        raise ValidationError('profile timeout exceeds checked contract maximum')
    child = require_object(report.get('child'), 'run.child')
    for key, expected in (('exit_status', 0), ('timed_out', False),
                          ('timeout_seconds', timeout), ('cleanup_scope', 'exact-child-pid-only')):
        require_value(child.get(key), expected, f'run.child.{key}')
    _integer(child, 'pid', 1)
    cwd = require_string(report.get('working_directory'), 'run.working_directory')
    if not Path(cwd).is_absolute():
        raise ValidationError('run.working_directory must be absolute')
    require_value(identities['config']['path'], str(Path(cwd) / 'VERA.INI'),
                  'run.inputs.config.path')
    expected_command = [identities['executable']['path'], '--tactical-capture', 'map-observe-v1',
                        '--profile', identities['profile']['path'],
                        '--contract', identities['contract']['path'],
                        '--output', str(directory / 'child-output')]
    _require_equal(report.get('command'), expected_command, 'run.command')
    checked = validate_capture(directory / 'child-output', profile, identities,
                               legacy_clock=legacy_clock, prior_observations=prior_observations,
                               prior_trajectory=prior_trajectory, building_only=building_only,
                               docking_only=docking_only, walk_only=walk_only)
    _require_equal(report.get('capture'), checked.evidence, 'run.capture')
    logs = require_object(report.get('logs'), 'run.logs')
    snapshots = [run_snapshot, *inputs.values(), contract.snapshot, profile_snapshot,
                 checked.manifest, checked.frame, *checked.extra_frames]
    for name in ('stdout.log', 'stderr.log'):
        snapshot = require_regular_file(directory / name, name)
        expected = {'byte_length': snapshot.byte_length, 'sha256': snapshot.sha256}
        _require_equal(logs.get(name), expected, f'run.logs.{name}')
        snapshots.append(snapshot)
    validation = _report('validation', 'VALID')
    validation.update(run=run_snapshot.public_identity(), inputs=dict(identities),
                      input_provenance=provenance, capture=checked.evidence,
                      presentation_clock=checked.clock)
    result = _CheckedRun(validation, checked, inputs, tuple(snapshots))
    result.check_unchanged()
    return result


def _report(kind: str, status: str) -> dict[str, Any]:
    return {'schema_version': f'vera20k.map-observation-{kind}.v1', 'status': status,
            'checked_at_utc': utc_now(), 'errors': [],
            'native_comparator': 'NONE', 'parity_certification': 'NONE'}


def validate_run(directory: Path, *, allow_legacy_inputs: bool = False,
                 allow_legacy_clock: bool = False) -> dict[str, Any]:
    """Recheck retained bytes and the original executable, never trust a VALID label."""
    try:
        return _load_run(directory, allow_legacy_inputs, allow_legacy_clock).report
    except (OSError, ValueError) as exc:
        report = _report('validation', 'INVALID')
        report.update(run_path=str(directory), errors=[str(exc)])
        return report


def inspect_run(directory: Path, *, owners: list[str] | None = None,
                types: list[str] | None = None, stable_ids: list[int] | None = None,
                fields: list[str] | None = None, max_rows: int = 200,
                expectations_path: Path | None = None,
                allow_legacy_inputs: bool = False,
                allow_legacy_clock: bool = False) -> dict[str, Any]:
    """Summarize checked evidence; explicit assertions assess observed outcomes."""
    from tools.map_observation_inspect import inspect_observations

    report = _report('inspection', 'INVALID')
    report.update(run_path=str(directory), run_validity='INVALID')
    try:
        checked = _load_run(directory, allow_legacy_inputs, allow_legacy_clock)
        report.update(run_validity='VALID', source_manifest=checked.capture.manifest.public_identity())
        observations = checked.capture.evidence.get('observations')
        if observations is None:
            raise ValidationError('run has no retained trajectory observations to inspect')
        expectation_snapshot = None
        expectations = None
        if expectations_path is not None:
            expectation_snapshot, expectations = load_json_file(
                expectations_path, 'map observation expectations', maximum_length=256 * 1024)
        result = inspect_observations(observations, owners=owners, types=types,
            stable_ids=stable_ids, fields=fields, max_rows=max_rows, expectations=expectations)
        try:
            checked.check_unchanged()
        except (OSError, ValueError):
            report['run_validity'] = 'INVALID'
            raise
        if expectation_snapshot is not None:
            assert_snapshot_unchanged(expectation_snapshot, 'map observation expectations')
            report['expectations_input'] = expectation_snapshot.public_identity()
        report.update(result)
        assertion_status = result['assertions']['status']
        report['status'] = 'INSPECTED' if assertion_status == 'NOT_REQUESTED' else assertion_status
    except (OSError, ValueError) as exc:
        report['errors'].append(str(exc))
    return report


def compare_runs(before: Path, after: Path, *,
                 allow_legacy_inputs: bool = False,
                 allow_legacy_clock: bool = False) -> dict[str, Any]:
    """Compare two checked production observations; MATCH is not native parity."""
    report = _report('comparison', 'INVALID')
    report.update(before_path=str(before), after_path=str(after), differences=[],
                  main_rng_differences=[])
    try:
        left_dir = require_directory(before, 'before run')
        right_dir = require_directory(after, 'after run')
        if left_dir.samefile(right_dir):
            raise ValidationError('before and after must be distinct observation directories')
        left = _load_run(left_dir, allow_legacy_inputs, allow_legacy_clock)
        right = _load_run(right_dir, allow_legacy_inputs, allow_legacy_clock)
        # Trajectories remain sealed in the source bundles. Do not duplicate
        # two potentially large transcripts into the comparison report.
        comparison_runs = []
        for checked in (left, right):
            evidence = dict(checked.report)
            if 'observations' in checked.capture.evidence:
                evidence['capture'] = {key: value for key, value in checked.report['capture'].items()
                                       if key != 'observations'}
                trajectory = checked.capture.evidence['observations']
                evidence['observation_transcript'] = {
                    'manifest': checked.capture.manifest.public_identity(),
                    'policy': trajectory['policy'], 'frame_count': len(trajectory['frames']),
                    'command_count': len(trajectory['commands']),
                }
            comparison_runs.append(evidence)
        report.update(before=comparison_runs[0], after=comparison_runs[1])
        # Compare actual inputs, not just their declared digest strings. Different
        # binaries are intentional; their original bytes were checked above.
        for name in COPIES:
            if left.inputs[name].raw != right.inputs[name].raw:
                raise ValidationError(f'{name} input bytes differ; observations are not comparable')
        require_value(right.capture.clock['policy'], left.capture.clock['policy'],
                      'presentation_clock.policy')
        _require_equal(_presentation_schedule(right.capture.clock),
                       _presentation_schedule(left.capture.clock), 'presentation_clock')
        compared_fields = ('initial', 'final', 'map_source', 'exact_step_count', 'unit_atlas')
        if ('observations' in left.capture.evidence) != ('observations' in right.capture.evidence):
            raise ValidationError('observation policies differ between child generations')
        if 'observations' in left.capture.evidence:
            if left.capture.evidence['observations']['policy'] != right.capture.evidence['observations']['policy']:
                raise ValidationError('observation policies differ between child generations')
            compared_fields += ('observations', 'camera')
        differences = [difference for name in compared_fields
                       for difference in _differences(left.capture.evidence[name],
                                                      right.capture.evidence[name], name)]
        differences.extend(_differences(left.capture.clock, right.capture.clock,
                                        'presentation_clock'))
        differences.extend(_differences(left.capture.frame_format, right.capture.frame_format,
                                        'frame.surface_format'))
        if left.capture.frame.raw != right.capture.frame.raw:
            differences.append({'field': 'frame.bytes',
                                'before': left.capture.frame.sha256,
                                'after': right.capture.frame.sha256})
        # Catch mutations while the other bundle was being checked as well.
        left.check_unchanged()
        right.check_unchanged()
        main_rng = [row for row in differences if MAIN_RNG_FIELD.search(row['field'])]
        differences = [row for row in differences if not MAIN_RNG_FIELD.search(row['field'])]
        report.update(status='MISMATCH' if differences else 'MATCH', differences=differences,
                      main_rng_differences=main_rng)
    except (OSError, ValueError) as exc:
        report['errors'].append(str(exc))
    return report


def _check_output_outside_runs(output: Path, directories: list[Path]) -> None:
    # Evidence directories are immutable, including when a requested check fails.
    for directory in directories:
        if output.resolve().is_relative_to(directory.resolve()):
            raise ValidationError('validation output must be outside observation directories')


def export_audio(directory: Path, output: Path) -> dict[str, Any]:
    """Export checked device-pulled f32 PCM, without another asset decode/mix.

    Each observed Source format span becomes a float WAV. Any final incomplete
    channel frame stays in the original receipt and is counted in this export.
    """
    _check_output_outside_runs(output, [directory])
    checked = _load_run(directory, False, False)
    audio = checked.capture.evidence.get('observations', {}).get('audio')
    if audio is None:
        raise ValidationError('run did not request PCM observation')
    files = []
    payloads = []
    for event in audio['outputs']:
        pcm = event['pcm']
        raw = bytes.fromhex(pcm['hex'])
        for index, span in enumerate(pcm['formats']):
            end = (pcm['formats'][index + 1]['first_sample'] if index + 1 < len(pcm['formats'])
                   else pcm['sample_count'])
            count = end - span['first_sample']
            channels, rate = span['channels'], span['sample_rate']
            usable = count - count % channels
            data = raw[span['first_sample'] * 4:(span['first_sample'] + usable) * 4]
            if channels * 4 > 65535 or rate * channels * 4 > 0xffffffff:
                raise ValidationError('recorded PCM format exceeds WAVE field bounds')
            # RIFF WAVE_FORMAT_IEEE_FLOAT preserves every retained f32 bit.
            fmt = struct.pack('<HHIIHH', 3, channels, rate, rate * channels * 4, channels * 4, 32)
            chunks = b'fmt ' + struct.pack('<I', len(fmt)) + fmt
            chunks += b'fact' + struct.pack('<II', 4, usable // channels)
            chunks += b'data' + struct.pack('<I', len(data)) + data
            wav = b'RIFF' + struct.pack('<I', 4 + len(chunks)) + b'WAVE' + chunks
            name = f'submission-{event["submission"]}-event-{event["event"]}-span-{index}.wav'
            payloads.append((name, wav))
            files.append({'file_name': name, 'submission': event['submission'], 'event': event['event'], 'sound_id': event['sound_id'],
                          'owner': event['owner'],
                          **({'owner_role': event['owner_role']} if 'owner_role' in event else {}),
                          **({key: event[key] for key in AUDIO_FINISH_FIELDS} if 'event_serial' in event else {}),
                          **({key: event[key] for key in AUDIO_PLAYBACK_FIELDS} if 'playback_clips' in event else {}),
                          'resolved_samples': event['resolved_samples'], 'channels': channels, 'sample_rate': rate,
                          'sample_count': usable, 'unframed_tail_samples': count - usable,
                          'pcm_sha256': sha256_bytes(data), 'sha256': sha256_bytes(wav)})
    checked.check_unchanged()
    create_directory_exclusive(output, 'audio export')
    for name, wav in payloads:
        write_bytes_exclusive(output / name, wav)
    report = {'schema_version': 'vera20k.map-audio-export.v1', 'status': 'EXPORTED',
              'source_manifest': checked.capture.manifest.public_identity(), 'point': audio['point'],
              **({key: audio[key] for key in AUDIO_POOL_FINISH_FIELDS}
                 if 'live_event_count_at_finish' in audio else {}),
              **({'coordinate_request_count_at_finish': audio['coordinate_request_count_at_finish']}
                 if 'coordinate_request_count_at_finish' in audio else {}),
              'files': files, 'native_comparator': 'NONE', 'parity_certification': 'NONE'}
    write_json_exclusive(output / 'audio.json', report)
    return report


def main(argv: list[str] | None = None) -> int:
    arguments = list(sys.argv[1:] if argv is None else argv)
    operation = arguments.pop(0) if arguments and arguments[0] in ('validate', 'compare', 'export-audio', 'export-dropship', 'inspect') else 'capture'
    parser = argparse.ArgumentParser(description=__doc__,
                                     epilog='Offline commands: validate --run DIR; '
                                            'compare --before DIR --after DIR; export-dropship --run DIR '
                                            '(writes two PNGs); inspect --run DIR '
                                            '[--owner HOUSE --type TYPE --expect JSON] (need --output JSON).')
    parser.add_argument('--output', type=Path, required=True)
    if operation == 'capture':
        parser.add_argument('--profile', type=Path, required=True)
        parser.add_argument('--contract', type=Path, required=True)
        parser.add_argument('--cwd', type=Path, default=Path.cwd())
        binary = parser.add_mutually_exclusive_group()
        binary.add_argument('--executable', type=Path)
        binary.add_argument('--build-label')
        parser.add_argument('--build-profile', choices=CAPTURE_PROFILES,
                            help='Cargo profile of the recorded or labelled vera20k; required '
                                 'when both are recorded')
    else:
        parser.add_argument('--allow-legacy-inputs', action='store_true')
        parser.add_argument('--allow-legacy-clock', action='store_true',
                            help='Allow offline wall-clock v2 children; not comparable with diagnostic-clock children')
        if operation in ('validate', 'export-audio', 'export-dropship', 'inspect'):
            parser.add_argument('--run', type=Path, required=True)
        else:
            parser.add_argument('--before', type=Path, required=True)
            parser.add_argument('--after', type=Path, required=True)
        if operation == 'inspect':
            parser.add_argument('--owner', dest='owners', action='append', help='Filter House names (repeatable)')
            parser.add_argument('--type', dest='types', action='append', help='Filter actor INI type names (repeatable)')
            parser.add_argument('--actor', dest='stable_ids', type=int, action='append', help='Filter stable actor IDs (repeatable)')
            parser.add_argument('--field', dest='fields', action='append', help='Actor field path to follow (repeatable)')
            parser.add_argument('--max-rows', type=int, default=200, help='Timeline row limit; assertions still inspect all requested samples')
            parser.add_argument('--expect', type=Path, help='Absolute path to observed-outcome assertions JSON')
    args = parser.parse_args(arguments)
    try:
        if operation == 'capture':
            report = capture(profile_path=args.profile, contract_path=args.contract,
                             output=args.output, working_directory=args.cwd,
                             executable=args.executable, build_label=args.build_label,
                             build_profile=args.build_profile)
            result_path = args.output / 'run.json'
            status = 0 if report['status'] == 'VALID' else 1
        else:
            directories = [args.run] if operation in ('validate', 'export-audio', 'export-dropship', 'inspect') else [args.before, args.after]
            _check_output_outside_runs(args.output, directories)
            if operation == 'export-dropship':
                checked = _load_run(args.run, args.allow_legacy_inputs, args.allow_legacy_clock)
                if len(checked.capture.extra_frames) != 2:
                    raise ValidationError('run has no dropship loadout frames')
                from tools.shell_capture_diff import write_png_rgb
                width = checked.capture.evidence['dropship_loadout']['open']['width']
                height = checked.capture.evidence['dropship_loadout']['open']['height']
                checked.check_unchanged()
                create_directory_exclusive(args.output, 'dropship PNG export')
                for snapshot in checked.capture.extra_frames:
                    rgb = bytearray(width * height * 3)
                    rgb[0::3] = snapshot.raw[2::4]
                    rgb[1::3] = snapshot.raw[1::4]
                    rgb[2::3] = snapshot.raw[0::4]
                    write_png_rgb(args.output / (snapshot.path.stem + '.png'), width, height, rgb)
                print(f'EXPORTED: {args.output}')
                return 0
            if operation == 'export-audio':
                report = export_audio(args.run, args.output)
                print(f'EXPORTED: {args.output}')
                return 0
            if operation == 'inspect':
                report = inspect_run(args.run, owners=args.owners, types=args.types,
                                     stable_ids=args.stable_ids, fields=args.fields, max_rows=args.max_rows,
                                     expectations_path=args.expect,
                                     allow_legacy_inputs=args.allow_legacy_inputs,
                                     allow_legacy_clock=args.allow_legacy_clock)
            elif operation == 'validate':
                report = validate_run(args.run, allow_legacy_inputs=args.allow_legacy_inputs,
                                      allow_legacy_clock=args.allow_legacy_clock)
            else:
                report = compare_runs(args.before, args.after,
                                      allow_legacy_inputs=args.allow_legacy_inputs,
                                      allow_legacy_clock=args.allow_legacy_clock)
            result_path = write_json_exclusive(args.output, report, maximum_length=MAX_RECEIPT_BYTES,
                                              compact=True)
            status = {'VALID': 0, 'MATCH': 0, 'INSPECTED': 0, 'PASS': 0,
                      'MISMATCH': 1, 'FAIL': 1, 'INVALID': 2}[report['status']]
    except (OSError, ValueError) as exc:
        print(f'map observation: {exc}', file=sys.stderr)
        return 2
    print(f'{report["status"]}: {result_path}')
    return status


if __name__ == '__main__':
    raise SystemExit(main())
