//! Slice 6 — verb API + dispatch-adoption integration tests.
//!
//! Two jobs:
//!   1. `replay_hash_stable_through_slice6` — the behavior-preserving gate. A
//!      scripted skirmish drives every retasking command site (Move / Stop /
//!      Attack / ForceAttack / ForceAttackCell / AttackMove) and asserts the
//!      end-of-run `state_hash()` equals the committed baseline. At the slice's
//!      introduction, this exposed wrong aircraft dock teardown subsets and dropped
//!      legacy-field clears. Changes require causal behavior or hash-composition
//!      evidence before updating the Rust regression receipt.
//!   2. The verb-write + retaliation-gate tripwires (added below the gate).
//!
//! The `tools/spatial_oracle/*_replay/` and `foot_bridge_layer*.replay.json`
//! receipts cited below left the tree; `git show 1b1a8b43e:<path>` retrieves them.

use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::{MissionId, MissionType};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::current_speed_for_test;
use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::world::Simulation;

fn slice6_rules() -> RuleSet {
    // Two attack-capable vehicles + an infantry; ranges short enough that no
    // auto-combat fires during the scripted window (commands drive everything,
    // while constructor and Walk head-selection draws still use Scenario RNG).
    let ini: IniFile = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n\n\
         [VehicleTypes]\n0=MTNK\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=GACNST\n\n\
         [E1]\nImage=GI\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=M60\n\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
         [GACNST]\nStrength=1000\nArmor=wood\nFoundation=4x3\n\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    );
    // Explicit authored GI inputs use the production fixed-ART reader and binder;
    // zero-count constructor records do not admit native Ready/idle actions.
    let art = IniFile::from_str(crate::rules::retail_ini_fixture::GI_ART_EXCERPT);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn cmd_envelope(
    sim: &Simulation,
    owner: &str,
    execute_tick: u64,
    payload: Command,
) -> CommandEnvelope {
    let owner_id = sim
        .test_parts()
        .interner
        .get(owner)
        .unwrap_or_else(|| panic!("owner '{owner}' not interned"));
    CommandEnvelope::new(owner_id, execute_tick, payload)
}

fn unit(owner: &str, type_id: &str, cx: u16, cy: u16, cat: EntityCategory) -> MapEntity {
    MapEntity {
        owner: owner.to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: cx,
        cell_y: cy,
        facing: 64,
        category: cat,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    }
}

// Schema171: live type acceleration preserves retasked track progression;
// fresh turning defers admission.
// See docs/research/TRACK_PROCESS_REPLAY_REGRESSION_NOTES.md, PR415 attribution.
// Infantry ctor 517BBD supplies PrimaryFacing ROT 127 (asserted below).
// 2026-09-23 Drive/Ship Process path request (behavior, not composition):
// Drive/Ship orders from every producer (player, Approach, rally, miners) are
// accepted by the Unit setter without an order-time A*, PowerOn or redirect.
// This fixture has no native zone topology, so the first Process searches in
// the legacy inline lane, not the Find_Path owner. The pins move with that
// state; the RNG stream pins, per-tick replay equality and route tripwires in
// this file are unchanged. The old values are in the commit that moved them.
// Schema202 folds the object's rearm timer (TechnoClass+0x2EC, started at the
// construction frame as the constructor does) in place of the AttackTarget
// cooldown/burst-delay counters and the cloak copy: composition only.
// Before(202) reproduces the v201 pin; per-tick replay, the RNG stream pins and
// the route tripwires are unchanged.
// 2026-09-25 combat chain 1 (snapshot 204): state only. Both RNG streams,
// every entity's cell and health match 947c7044 on all 16 frames (traced);
// the pins move with retained object state and the schema 204 folds (house
// ROF bias, bullet OnBridge). Old values: the commit that moved them.
// 2026-09-25 combat chain 2 (snapshot 205): the tanks take Guard on Unlimbo
// (UnitClass::Enter_Idle_Mode 0x00738970) and draw its cadence from frame 0,
// which moves the infantry's native paid-Walk sub-cell pick (walk_paid_step
// slice6 rows regenerated natively). Old values: the commit that moved them.
// Schema208 folds every object's crash latch and its AI edge (Foot+0x425/
// +0x426) and a Fly's fall counter: composition only. Before(208) reproduces
// the v207 pin (the ore-field schema moved nothing here);
// the RNG stream pins are unchanged.
// 2026-09-26 retired weapon identity (snapshot 212, composition only): the
// entity hash no longer folds `current_weapon_ref`, the weapon id of the last
// live selection, so this one step re-pins every projection in this test, the
// constructor-rate probe included. Ceremony: with only that fold line deleted
// from the previous tree, these pins fail and nothing else in the lib suite
// moves; their `left` values are pasted here, and the full retirement
// reproduces every one. Per-tick record/replay equality, the RNG streams and
// the actors' health are unchanged: the only change to these pins is the
// removed fold. Old values: the commit that moved them.
// Schema217 composition only for this fixture: the native constructor cursor,
// native object IDs and retained fallback-cell Land now enter the hash. The
// repair diagnostic reproduced the prior current pin with Before(217), and
// all earlier projections, replay/behavior checks and RNG receipts still passed.
// These Rust regression receipts do not establish native gameplay parity.
// Schema220 retires the two VERA rally copies (the house's `rally_point` and
// each building's `rally_target`; the rally is the factory's ArchiveTarget):
// composition only, as no rally is set here. Before(220) folds their empty
// values and reproduces the prior current pin; every earlier projection,
// per-tick replay and the RNG receipts are unchanged.
// 2026-09-28 one body facing (snapshot 237, composition only; #580): each
// object's hash folds its body FacingClass (`+0x388`) in place of the retired
// 8-bit facing mirror, turn target and optional turn interpolator, and a
// building's `+0x388` moves from the turret slot into it, in every projection.
// No schema can rebuild the mirror or the target, so this one step re-pins
// every projection in this test, the constructor-rate probe included. Ceremony:
// on origin/main 99935d1d and on this change, a probe hash folding no facing,
// and one folding only each object's body heading word at the hashed frame (the
// old tree's interpolator, else its mirror), matched at all 16 ticks, RNG
// streams included (the probe patch was not committed): every other fold and
// every object's heading are unchanged, so the only change to these pins is the
// fold. Drive's never-written turn target (`DriveTurnState`) left the fold in
// the same step: with its four default fields folded back in their old place,
// this change reproduced every facing-only pin (final 0x6CAD_D2FC_438A_0BC2),
// RNG streams included. Old values: the commit that moved them.
// 2026-09-29 retired ground move phase (snapshot 244, composition only; #726):
// the locomotor's VERA-only `GroundMovePhase` and its stashed twin leave the
// object and piggyback folds in every projection; no schema can rebuild the
// retired value, so this one step re-pins every projection in this test.
// Ceremony: on the parent commit with only those two folds removed, and on
// this change, a soft-assert probe of every pin in this test printed identical
// values, and per-tick replay and the RNG receipts passed at all 16 ticks
// (the probe patch was not committed): the only change to these pins is the
// fold. Old values: the commit that moved them.
// 2026-09-29 one locomotor enum (snapshot 248, composition only; #725):
// LocomotorKind keeps only the eight installable classes, so the active kind,
// the installed slot and the stash fold renumbered discriminants, and the
// dormant Tunnel and DropPod states leave the object and payload folds, in
// every projection. No schema rebuilds the old numbering, so this one step
// re-pins every projection in this test. Ceremony: on the parent commit and on
// this change, a probe printing every object's position, exact Z, health,
// mission, NavCom, attack and movement targets, locomotor kind and layer and
// all three RNG states matched at all 16 ticks (the probe patch was not
// committed). Old values: the commit that moved them.
// 2026-09-30 no cached GetCurrentSpeed (composition only; #844): the
// Foot owner's Rust-only `cached_current_speed` leaves the object fold.
// Ceremony: the parent commit with only that fold removed printed this
// exact value, as this change does, with the RNG pins above unchanged
// (the probe patch was not committed): the only change to this pin is
// the fold. Old value: the commit that moved it.
// 2026-09-30 bridge-response prerequisites (behavior + supplied ART): native
// Guard/Hunt idle runs at mission dispatch, before first stationary Ready.
// Frame0 omits the old global idle draws, changing the later admitted Walk
// head. Explicit GI ART now admits Ready. The paired production-call receipts
// in foot_bridge_layer.replay.json localize both changes; all40 original
// numeric paid-step vectors remain unchanged. Hash the live mission counters,
// whose native first-visit ordering is asserted below, without inverting them.
// 2026-09-30 one locomotor object (snapshot 258, composition only; #680): the
// active locomotor and its piggyback stash hash through one fold of every
// LocomotorState field. The active fold gains BalloonHover, HoverAttack,
// SpeedType, MovementZone, the sub-cell destination and the Hover speed
// request and drops the installed slot, which is the stash's own kind; the
// stash drops its retired separators. Ceremony: the parent commit with only
// that fold changed printed this exact value, as this change does, with the
// RNG pins above unchanged (the probe patch was not committed): the only
// change to this pin is the fold. Old value: the commit that moved it.
// 2026-09-30 unread movement bookkeeping (snapshot 260, composition only;
// #685): the fold drops bridge_occupancy and the ground cell enter order;
// the enter-order counter (and so AirTracker order values) advances only
// for AirTracker entries; Foot+0x68B is write-1-only. Ceremony: the
// parent and this change, each with those five inputs removed from the
// hash, printed the same value, with the RNG pins above unchanged (the
// probe patch was not committed). Old value: the commit that moved it.
// Snapshot264: private native Stage and Infantry Doing/sequence timing.
// Complete before/candidate/final receipts in foot_bridge_layer.replay.json
// (techno_stage264_followup) attribute every changed actor field and retain
// all819 frame rows, all three RNG states and ordered raw draw callers.
// Incoming main preserves candidate state; its source-line changes remain
// recorded. This Rust replay pin does not establish native whole-world parity.
// Incoming-main integration: v24 diagnostics match all main actor fields and
// all three RNG streams at all 17 boundaries except tank 1 MissionCom: Stop
// clears TarCom/NavCom at frame10 without queuing Stop13; Attack retains its
// frame5 timer and ends with11 visits instead of5. Frames0..9 hashes match
// exactly; final changed fields are only current/start/dispatch/counter.
// Native Event IDLE: tools/spatial_oracle/fv_cell_attack/paid_conditional*.json.
// Native Hover host (snapshot 269): the locomotor fold drops the three
// SimFixed Hover copies and hashes the whole HoverLocomotionClass object in
// place of its head. Ceremony: this change with the old composition (three
// zero words, head only; probe not committed) printed the previous pin, so
// no hashed state moved. Previous: 0x38A2_A509_33EC_5219.
// 2026-09-30 one FootClass::Mark owner (#922): Mark no longer writes the
// AircraftTracker, which native Mark never touches, so a ground object keeps
// its constructor-seeded enter order (its stable id) where the old lifecycle
// Mark reset it to 0 on every Foot and Building Mark. Ceremony, rerun after
// merging main: this change with only that reset restored printed the old
// value for all three replay pins (bridge, global, slice 6), with the RNG pins
// above unchanged (the probe patch was not committed). Previous:
// 0x3983_6E86_AD68_DCF0.
// 2026-10-01 Drive/Ship legacy lane removal (behavior, fixture inputs): a
// Drive/Ship visit always runs the native Process, whose Find_Path reads map
// cells, zones and Map Size, so the fixture now supplies a clear 64x64 map
// (`arena_fixture::supply_native_map`). With those inputs the E1 also leaves
// the Walk fixture fallback for native Walk admission. The RNG stream pins,
// mission counters and per-frame replay equality are unchanged. Previous:
// 0x9703_A2A8_E0FF_2C81.
// 2026-10-01 Walk route owner (hash composition only): Walk keeps no
// MovementTarget route cells and no locomotor sub-cell destination, both of
// which the state hash folded. Ceremony: main and this change, each with only
// those fields dropped from the hash (probe not committed), printed the same
// value for all three replay pins (bridge, global, slice 6). Previous: 0xBB09_43C9_DBB1_8884.
// Historical retained-path integration compared all17 main7412/candidate
// observations after omitting newly retained actor fields and RNG source
// locations; gameplay observations matched and only hash composition moved.
// That pre-#962/#963 candidate pin was 0x2A95_6763_E046_638A. The bounded Rust
// receipt remains tools/spatial_oracle/astar_path_finishing_replay/receipt.json.
// Main963 retained-path composition: the same-binary control reproduces
// 0x5BA5_F8CB_B5F7_2FF5 by omitting only navigation history, House threat, Foot530
// and cached Techno508 hash feeds. All17 control/current observations
// match exactly except tick hashes, including full actor state and all
// three RNG streams/draws/caller positions. The temporary gate was removed.
// Rust-only receipt: tools/spatial_oracle/astar_path_finishing_replay/main963/receipt.json.
// 2026-10-01 Stop through the Unit setter (#952): tank 1's Stop at frame 10
// now takes Unit 0x00741970's one-word PathHead clear (Path[0] = -1,
// 741C4F..741C78) and keeps the stale suffix behind it, where the old second
// body exhausted the queue. Both leave no remaining direction; the hash folds
// the queue's cursor and bytes. Previous: 0xCA13_8857_9211_B978.
// 2026-10-01 Every Foot's route has one owner (hash composition only):
// MovementTarget keeps no route cells, layers or cursor. Ceremony: main
// 80b56aa1 with only those fields dropped from the hash (probe not committed)
// printed this value; the bridge and global pins did not move. Previous:
// 0xD06C_DAC2_416D_EDE1.
// 2026-10-02 Building body has one retained owner (hash composition):
// same-binary control restores only the former two absent Up/Down
// folds and reproduces the preceding pin. All819 control/current
// boundaries match after only tick hashes are omitted: full actors,
// commands, lifecycle/Logic and three RNG streams/draws/callers.
// Rust-only receipt: tools/spatial_oracle/building_construction_replay/receipt.json.
// Previous: 0x67C241E9F79C8F43. Native proof is the separate construction corpus.
// 2026-10-02 Engineer/House retained state (Rust-only hash composition):
// The same-binary four-feed control reproduces the preceding main pin.
// All819 complete current/control boundaries match except tick hashes,
// including House/Factory state and three full RNG streams/draws/callers.
// Scope and receipt: tools/spatial_oracle/engineer_repair_replay/receipt.json.
// 2026-10-02 Unit deployment/body ownership: snapshot280 replaces the legacy
// DeployPhase hash with Techno130/134, adds Unit6E0, and advances the existing
// Foot538 counter for voxel Units. Mission, health and all three RNG pins
// remain unchanged. The same-binary hash control reproduces incoming
// 1AD1402910CE62D8; all 17 off/on boundaries differ only in tick hash. Receipt:
// tools/spatial_oracle/unit_simple_deploy_replay/receipt.json. This is Rust
// attribution; unit_simple_deploy separately pins native body cadence.
// Shared Techno Door hash composition after main339b57d18 integration:
// one diagnostic binary restores incoming B20E11E0579BC4E4 when only the Door
// hash feed is omitted. Behavior and RNG assertions reach the final pin in
// both modes. The temporary control is removed; native expected values stay
// unchanged. Receipt: tools/spatial_oracle/anytown_damage/unit_unlimbo.md.
// 2026-10-02 IFV owner migration: u8 last-shot hashing becomes signed i32
// current-weapon hashing and the redundant None override feed is removed.
// All 17 recorded boundaries retain gameplay/RNG after guarded field migration;
// tools/spatial_oracle/ifv_turret_replay/receipt.json records this Rust attribution.
// Shared Door composition after main1009: same test binary, 17 complete
// off/on boundaries equal except tick_result.state_hash. Omitting only Door
// restores incoming main; the temporary control is removed. Bounded Rust
// attribution: tools/spatial_oracle/anytown_damage/unit_unlimbo.md.
// Snapshot286: the entity-level absent Teleport tag is removed; the complete
//class payload owns its fold. Restoring only that old0 tag recovers the prior
//hash exactly, with all existing pose/gameplay and absolute RNG tripwires intact.
// See tools/spatial_oracle/infantry_teleport_destination.md. Rust hash ratchet only.
// Snapshot288: the complete Drive/Ship payload owns its retained Option fold.
// Same-binary old-feed control recovers43BC438F280E7D17; all17 complete rows
// match except state_hash, including all3 RNG states. Control removed.
// Rust attribution: tools/spatial_oracle/drive_instance_replay/other/slice6/receipt.json.
// Barracks output after main7e9: shared TechnoUnlimbo6F6DAA retains the
// constructor facing Some(0); private Foot6B3/Factory5D feeds enter the hash.
// The Drive/Ship payload migration remains. All618 same-binary Rust rows
// match except tick_result.state_hash; the control recovers incoming pins.
// tools/spatial_oracle/factory_infantry_output_replay/main7e9/receipt.json.
// Rocket locomotor port: the entity-level absent rocket_state tag is removed;
// the Rocket payload owns its fold. Restoring only that old 0 tag recovers
// incoming 0xF008D6D1349CCD9C in the same test binary. Control removed.
// Snapshot303: HoverAttack, target_pad and pad_index leave the hash. A control
// binary (main with a hash that skips only those fields) gives this value in
// the same test, with every tripwire above green. Control removed.
// Snapshot306: the legacy CellClass counters, flags, occlusion caches and
// visibility marks leave the hash (the ground bits stay), and SightAdmission
// drops fog_of_war. A control binary (main with a hash that skips only those
// fields) gives this value in the same test, with every tripwire above green.
// Control removed.
// Snapshot307: the session's LocalSize copy leaves the hash. A control binary
// (main with a hash that skips only that tuple) gives this value in the same
// test, with every tripwire above green. Control removed.
// Snapshot318 hashes MoveSound's signed i32 countdown instead of u8. The
// fixture's vectors are empty, but qualifying Foot visits retain countdown3
// while inactive (4DAA87; foot_move_sound.json empty_qualifies). No sound is
// selected and no Main draw is paid. This remains a Rust regression pin.
// Snapshot320 retains native Techno constructor disguise identity/timer state
// for every actor, replacing the absent component. These fixtures acquire no
// disguise; their gameplay and absolute RNG pins remain the independent gates.
// Snapshot324 replaces the disabled/fired trigger-latch fold with retained
// definition/live-instance/registration/attachment/dispatch state. This fixture
// has no authored Tags; replay, retasking and all three RNG gates precede this
// structural Rust hash pin and remain unchanged.
// Snapshot332 drops the C4 walk-up intent, whose empty value every entity's
// fold hashed. This fixture orders no C4; replay, retasking and all three RNG
// gates remain unchanged.
// Infantry Approach: the GI's Attack now walks him to a cell in M60 range of
// the tank (pinned in the loop) instead of the tank's own cell, so his NavCom
// and path change. Replay, retasking and all three RNG gates remain unchanged.
// 2026-10-14: hash composition and coverage only. state_hash folds
// through the pinned StateHasher instead of std's DefaultHasher (a
// temporary control folding the finished replay through DefaultHasher
// still gave the previous 0xC4B5_83A9_D807_77FD), fog grids and entities fold
// as per-House and per-entity digests, cell grids and footprint lists
// fold as packed byte records, and the edge cache also covers
// uninitialized cells: code that writes no simulation state.
// Snapshot349 drops the move-order adapter (`MovementTarget`, #689), whose
// presence and speed stamp every entity's fold hashed. Hash composition
// only: a control binary (main with a hash that skips only that fold)
// gives this value in the same test, with every tripwire above green.
// Control removed. Previous: 0xA729_2F39_E67E_51D9.
// Snapshot350 drops the locomotor's altitude copy (#692), which every
// locomotor's fold hashed. Hash composition only: a control binary (main
// with a hash that skips only that fold) gives this value in the same
// test, with every tripwire above green.
// Control removed. Previous: 0xE3F1_10CD_1C40_81A1.
// Snapshot377 retains raw Type Sight and native250/254/260 admission.
// The exact-zero gate70AF87 replaces frame-produced empty source caches and
// default fog owner planes. This is a Rust state ratchet; retask behavior,
// per-frame replay and absolute RNG tripwires remain independent.
// Snapshot385 retains native Drive+64 in the existing payload hash, including
// its false value. This Rust ratchet includes that state byte; the fixture
// keeps its separate replay, gameplay and absolute RNG expectations.
// Foot4DA886, reached by Infantry51BC9F as well as Unit73647B, now advances
// the moving E1's existing+538 counter seven times in this fixture. That
// retained counter already hashes; this Rust replay ratchet moves without
// a schema or RNG change. It is not a native whole-world golden.
// The synthetic vehicle's absent Crusher/SpeedType now resolves to Wheel.
// Its retained locomotor/rules hash changes; mission and RNG pins do not.
// Snapshot419 drops the Drive/Ship head-to and handoff occupation
// footprints, which only the removed vehicle-occupation index read and every
// retained Drive/Ship runtime's fold hashed. Hash composition only: a
// temporary control feeding the hasher what those fields held at the end
// (the stopped tank's head-to cell 5,4 and handoff cell 4,4, ground plane)
// gave the previous value in the same test binary, with every tripwire above
// green. Control removed. Previous: 0xD310_CFBA_7572_D1FA.
// Snapshot 428 drops the Infantry terminal policy, which every entity's fold
// hashed (absent for each here). Hash composition only: a temporary control
// feeding the hasher that absent policy gave the previous value in the same
// test binary, with every tripwire above green. Control removed.
// Previous: 0x5788_A215_EFC5_0407.
// Snapshot 443 hashes the exact session mode, mode class, network MaxAhead
// and map start header in place of the mode-nonzero bool. Hash composition
// only: a temporary control hashing the bool gave the previous value in the
// same test binary, with every tripwire above green. Control removed.
// Previous: 0x000C_DEC1_A4D5_BC42.
// Snapshot 449 hashes the Techno disguise firing blink timer (+1EC/+1F4,
// #2183), which every entity carries. Hash composition only: a temporary
// control on #2183's merge without that hash gave the previous value, with
// every tripwire above green. Control removed.
// Previous: 0xDE7B_17EE_FC74_D0AF.
// Unit Is_Ready_To_Commence's moving defer (`0x007442C2..0x00744327`) now
// reads GetHeight: the tank's Attack stays queued behind its Move while it
// drives (pinned in the loop), so its MissionCom differs. All three RNG
// streams and the per-frame replay are unchanged. Previous:
// 0xF35B_3382_2DEF_1F00.
// #2543 removed the entity hash's determines_waypoint_edge input with the
// frozen type fact it read; every object here hashed it as false. Hash
// composition only: a temporary control restoring that false gave the
// previous value, with every tripwire above green. Control removed.
// Previous: 0x51BE_2569_5006_2383.
// 2026-10-24 shared ammo/reload: entity hashing now includes count
// presence, signed unlimited ammo and the raw constructor reload clock.
// Against raw c753af366, all 17 recorded non-hash observations, RNG
// draws/caller sequences and the other 12 final hash domains matched
// after the new zero clock; backtrace line shifts mapped to unchanged
// source. This remains a Rust regression pin, not a native game golden.
// Previous: 0x619E_E645_0B3E_881C.
// Hash composition includes constructor planning registration and the shared ammo reload clock.
// The native-speed migration (60da53f9c) hashes binary64 Foot/Drive fractions.
// A temporary projection to the old fixed fields recovers the previous pin,
// including Stop's rounded fixed0.3; gameplay and absolute RNG checks hold.
// #3099 adds the permanent-stealth grant byte for every entity, false here.
// Omitting only that hash fold recovers 0x5725_6E95_8F9E_04F8; the unchanged
// replay, gameplay and absolute RNG assertions pass with either composition.
// #3234 removed the entity hash's sensor deposit, a None byte for every object
// here. It sat in the same run of zero bytes as that grant byte, so the pin
// returns to the value above. Hash composition only: a temporary control
// restoring the byte gave the previous value, with every tripwire above green.
// Control removed. Previous: 0x00C5_304C_C361_38CE.
// The dynamic terrain cells now fold without their presentation-only tile
// variant, render offset and radar colours (tag v2): hash composition only.
// A temporary control restoring the v1 fold gave the previous value, with
// every tripwire above green. Control removed. Previous: 0x5725_6E95_8F9E_04F8.
// #3710 folds the game options' room bans (all off here): hash composition
// only. A temporary control omitting that fold gave the previous value, with
// every tripwire above green. Control removed. Previous: 0xD3E2_D02E_809A_1CCD.
// An Ares game also folds two retained Ares states for every actor here:
// AttachEffectClass::Update10058E00 (TechnoClass_Update hook 0x6F9E50 ->
// 1004B320) settles the type-effect state at Disabled on each actor's first
// update, since no type sets AttachEffect.Duration, and RecalculateStats
// 100460A0's attached-cloak byte folds even while false. Hash composition
// only: a temporary control skipping just those two folds in an Ares game
// gave the stock value, every per-frame replay diagnostic field matched
// the stock game's, and every tripwire above stayed green. Control removed.
// An Ares game now also folds each Unit's TechnoExt AltOccupation (hooks
// 0x7441B6/0x744216): hash composition only. A temporary control skipping
// that fold gave the previous value, with every tripwire above green.
// Control removed. Previous: 0xF21F_9A9D_57BE_D7E7.
// Both games now fold each entity's UpdateVisceroid direction (UnitClass+0x6D4,
// `idle_wander`): hash composition only. A temporary control skipping that fold
// gave the previous values in both games. Control removed. Previous:
// 0x5171_FBD3_06C4_D828 (Ares), 0xD8C3_5827_8CA8_5375 (stock).
// An Ares game no longer folds RecalculateStats100460A0's attached-cloak
// byte while it is false: the byte moved into the object's Ares part, which a
// game without Ares never writes, so the fold asks first. Hash composition
// only, in an Ares game alone: the stock value above is unchanged, and the
// tripwires below stayed green in both games.
// Previous Ares: 0x7D9F_30F7_1CBF_1016.
// 2026-12-06 Phobos radiation site state (hash composition only; #5764):
// `hash_radiation` folds each site's cell attribution and the allocator's
// `next_site_id` after `iter_cells`. No site exists here, so the attribution
// fold adds no bytes, but the unconditional `next_site_id` adds a zero word.
// Control: omitting only that fold returns the previous value, with every
// actor observation, all three RNG streams and every other hash-owner digest
// unchanged. Previous: 0x3A0E_D950_8413_8E77.
// #6275 hashes navigation in fixed regions and batches hierarchy cell IDs.
// Restoring only those two folds recovered both stock path baselines,
// including 0x6804_F700_0F28_EB04 with the corridor enabled.
// #6424 introduced the 41-part frame hash and #6449 changed the entity
// digest. On both stock routes, actor observations, visibility and all
// three RNG streams matched on each side of those changes.
// #6593 writes an explicit path end marker on map entry. Omitting only
// that write recovered every previous frame hash on both stock routes,
// ending at 0x17F8_B7BE_63D6_FAFC (corridor) and 0x2151_B8F9_7E66_FE2C.
fn original_path_baseline_hash(ares: bool) -> u64 {
    if ares {
        0x949A_7C55_B2F8_4F0B
    } else {
        // Before the navigation hash change this was 0xE885_E068_703E_7775.
        0x3CFB_7DDB_1828_4195
    }
}

#[test]
fn replay_hash_stable_through_slice6() {
    let mut rules = slice6_rules();
    assert!(rules.general.astar_corridor);
    // Corridor A* changes the tank's fourth and fifth path directions.
    // The GI approaches the same cell from an eastward first step instead
    // of northeast. Both routes consume the same three RNG streams below.
    check_retask_replay(&rules, "slice6", 0x5EC6_AD2F_A195_16FB);
    rules.general.astar_corridor = false;
    check_retask_replay(
        &rules,
        "slice6_original",
        original_path_baseline_hash(rules.ares()),
    );
}

fn check_retask_replay(rules: &RuleSet, name: &str, expected_hash: u64) {
    let mut sim = Simulation::new();
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let grid = (*sim.path_grid_snapshot().unwrap()).clone();
    // id 1: Americans MTNK (the unit we retask). id 2: enemy MTNK (Soviet, hostile
    // by default — no alliance entry). id 3: Americans E1 (second attacker).
    let mut diagnostic = super::global_parity_harness_tests::replay_diagnostic_file(name);
    let mut seed = || {
        sim.spawn_from_map(
            &[
                unit("Americans", "MTNK", 3, 3, EntityCategory::Unit),
                unit("Soviet", "MTNK", 25, 3, EntityCategory::Unit),
                unit("Americans", "E1", 5, 5, EntityCategory::Infantry),
            ],
            Some(rules),
        )
    };
    let (_, seed_draws) = if diagnostic.is_some() {
        crate::sim::rng::trace_draws(seed)
    } else {
        (seed(), Vec::new())
    };
    super::global_parity_harness_tests::record_replay_diagnostic(
        &mut diagnostic,
        &sim,
        None,
        &[],
        &seed_draws,
    );

    // (execute_tick, command) — apply_due_commands fires each when self.session.tick+1 == tick.
    let script: &[(u64, Command)] = &[
        (
            1,
            Command::Move {
                entity_id: 1,
                target_rx: 10,
                target_ry: 10,
            },
        ),
        (
            3,
            Command::AttackMove {
                entity_id: 1,
                target: None,
                destination: Some(crate::sim::combat::TargetKind::Cell(15, 3)),
            },
        ),
        (
            5,
            Command::ForceAttackCell {
                attacker_id: 1,
                target_rx: 18,
                target_ry: 3,
            },
        ),
        (
            7,
            Command::Attack {
                attacker_id: 1,
                target_id: 2,
            },
        ),
        (
            9,
            Command::Attack {
                attacker_id: 3,
                target_id: 2,
            },
        ),
        (11, Command::Stop { entity_id: 1 }),
    ];

    let mut log = ReplayLog::new(ReplayHeader {
        version: 1,
        pixel_conversion_bounds: sim.test_parts().session.pixel_conversion_bounds(),
        tick_hz: 15,
        seed: sim.test_parts().session.seed(),
        map_name: "slice6_retask".to_string(),
        rules_hash: rules.simulation_config_hash(),
    });
    let mut stopped_head = None;
    // Numeric paid-step parity is pinned at its actual post-admission
    // boundary by walk_step::tests::paid_walk_matches_original_numeric_facing_and_boundary_vectors.
    // Its historical Slice6 rows supply head1728,1216/facing10855; they do not
    // establish this replay's live head choice after mission/idle RNG changes.
    let mut paid_head = None;
    let mut paid_coord = None;
    for tick in 0..16u64 {
        let due: Vec<CommandEnvelope> = script
            .iter()
            .filter(|(t, _)| *t == tick + 1)
            .map(|(t, c)| cmd_envelope(&sim, "Americans", *t, c.clone()))
            .collect();
        let mut advance = || sim.advance_tick(&due, Some(rules), Some(&grid), None, 67);
        let (result, draws) = if diagnostic.is_some() {
            crate::sim::rng::trace_draws(advance)
        } else {
            (advance(), Vec::new())
        };
        super::global_parity_harness_tests::record_replay_diagnostic(
            &mut diagnostic,
            &sim,
            Some(&result),
            &due,
            &draws,
        );
        assert!(result.frame_committed, "retask frame {tick} must commit");
        assert_eq!(
            result.executed_commands,
            due.len(),
            "scripted envelope at {tick} must be consumed"
        );
        log.record_tick(tick, due, result.state_hash);
        if tick >= 11 {
            let parts = sim.test_parts();
            let infantry = parts.substrate.entities.get(3).unwrap();
            let coord = crate::sim::movement::ground_pose::position_world_coord(&infantry.position);
            let head = infantry.locomotor.as_ref().unwrap().step_head().unwrap();
            if let Some(first) = paid_head {
                assert_eq!(head, first, "a paid Walk retains its admitted head");
            } else {
                paid_head = Some(head);
            }
            if let Some(previous) = paid_coord {
                assert_ne!(coord, previous, "each paid visit moves toward its head");
                let distance = |position: crate::sim::components::DriveCoord| {
                    let dx = i64::from(position.x) - i64::from(head.x);
                    let dy = i64::from(position.y) - i64::from(head.y);
                    dx * dx + dy * dy
                };
                assert!(distance(coord) < distance(previous));
            }
            paid_coord = Some(coord);
            assert_eq!(
                current_speed_for_test(
                    parts.substrate.entities,
                    parts.interner,
                    parts.houses,
                    3,
                    rules
                ),
                10
            );
        }

        if tick >= 10 {
            let parts = sim.test_parts();
            // The GI's Attack (tick 9) takes Infantry Approach (`0x00522340`
            // into the Foot body): a cell within M60 range of the tank, not
            // the tank's own cell.
            let gi = parts.substrate.entities.get(3).unwrap();
            let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) =
                gi.navigation.nav_com()
            else {
                panic!("the GI approaches a cell: {:?}", gi.navigation.nav_com());
            };
            let aim = crate::sim::movement::ground_pose::position_world_coord(
                &parts.substrate.entities.get(2).unwrap().position,
            );
            let dx = i64::from(rx) * 256 + 128 - i64::from(aim.x);
            let dy = i64::from(ry) * 256 + 128 - i64::from(aim.y);
            assert!(
                dx * dx + dy * dy <= 1280 * 1280,
                "({rx}, {ry}) beyond the fixture's M60 Range=5"
            );

            // Unit Is_Ready_To_Commence's moving defer (`0x007442C2..
            // 0x00744327`): the ForceAttackCell (frame 5) and Attack (frame 7)
            // orders queue Attack while the tank drives the segment it had
            // committed toward its Move destination, on Move, with no `+0xB8`
            // bypass. So Attack stays queued, behind the Move committed at
            // frame 1, and Stop keeps it there.
            let (tank, tank_hot) = parts
                .substrate
                .entities
                .get_with_hot(1)
                .expect("retasked tank lives");
            let tank_mission = tank_hot.mission();
            assert_eq!(
                tank_mission.current(),
                MissionId::from_known(MissionType::Move)
            );
            assert_eq!(
                tank_mission.queued(),
                MissionId::from_known(MissionType::Attack)
            );
            assert_eq!(tank_mission.mission_start_frame(), 1);
            assert_eq!(tank_mission.movement_bypass_latch(), 0);
            assert!(
                !sim.mission_ready_to_commence_for_test(1, rules),
                "the queued Attack waits for the drive to stop"
            );
            let drive = tank
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .expect("Drive owner");
            if tick == 10 {
                stopped_head = drive.head_to();
                assert!(
                    stopped_head.is_some(),
                    "Stop must exercise an already committed segment"
                );
            }
            assert!(
                tank.navigation.nav_com().is_none(),
                "Stop clears owner NavCom"
            );
            assert!(
                drive.destination().is_none(),
                "Stop clears the class destination"
            );
            assert!(
                drive.head_to().is_none() || drive.head_to() == stopped_head,
                "Stop must not select a new head from abandoned orders"
            );
            // The Unit setter's one-word PathHead clear (Path[0] = -1,
            // 741C4F..741C78): the stale suffix behind it is never read.
            assert!(
                tank.navigation
                    .path_replay()
                    .remaining_directions()
                    .is_empty(),
                "Stop clears the live path head"
            );
            assert!(
                sim.entities().attack_target_of(tank.stable_id()).is_none(),
                "Stop retires the previous attack"
            );
        }
    }

    // Unlike the old single-run hash gate, execute every recorded command a
    // second time through ReplayRunner and compare each committed frame.
    let mut replay = Simulation::new();
    crate::sim::arena_fixture::supply_native_map(&mut replay);
    replay.spawn_from_map(
        &[
            unit("Americans", "MTNK", 3, 3, EntityCategory::Unit),
            unit("Soviet", "MTNK", 25, 3, EntityCategory::Unit),
            unit("Americans", "E1", 5, 5, EntityCategory::Infantry),
        ],
        Some(rules),
    );
    let replayed = ReplayRunner::run_fixture_with_overlay_registry(
        &mut replay,
        &log,
        Some(rules),
        Some(&grid),
        None,
        67,
    );
    assert_eq!(replayed.len(), log.ticks.len());
    for (frame, (actual, recorded)) in replayed.iter().zip(&log.ticks).enumerate() {
        assert_eq!(*actual, recorded.state_hash, "retask replay frame {frame}");
    }
    let replay_parts = replay.test_parts();
    let sim_parts = sim.test_parts();
    assert_eq!(
        replay_parts.scenario_rng.logical_state(),
        sim_parts.scenario_rng.logical_state()
    );
    assert_eq!(
        replay_parts.main_rng.logical_state(),
        sim_parts.main_rng.logical_state()
    );
    assert_eq!(
        replay_parts.mapgen_rng.logical_state(),
        sim_parts.mapgen_rng.logical_state()
    );
    for (id, health) in [(1, 300), (2, 300), (3, 125)] {
        assert_eq!(
            sim_parts
                .substrate
                .entities
                .health(id)
                .expect("actor lives")
                .current(),
            health,
            "retask window must not turn into a combat/death fixture"
        );
    }
    super::global_parity_harness_tests::print_replay_summary(name, &sim);
    assert_eq!(
        [1, 2, 3].map(|id| sim_parts.substrate.entities.mission_ai_counter(id).unwrap()),
        [15, 16, 7],
        "the tank's Move counts every visit since frame 1; Unit/Infantry Commence precedes the Techno counter increment"
    );
    // Original Unit736473 / Infantry51BC51 Commence clears C4 before
    // Techno6FA64E increments it; the mission_counter corpus pins that owner.
    assert_eq!(
        (
            sim_parts.scenario_rng.state(),
            sim_parts.main_rng.state(),
            sim_parts.mapgen_rng.state()
        ),
        (
            0x650C_CCE5_32C8_9F6E,
            0x4CB6_FE1C_CB45_47FF,
            0x1CE8_1848_7043_6163
        ),
        "absolute stream pins supplement per-frame replay equality"
    );
    assert_eq!(
        sim_parts
            .substrate
            .entities
            .body_facing(3)
            .unwrap()
            .rot_per_frame(),
        0x7F00
    );
    assert_eq!(
        sim.state_hash(),
        expected_hash,
        "scripted-retask state drifted: establish the changed behavior, RNG producer, or hash composition before updating"
    );
}
