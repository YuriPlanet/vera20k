//! `TechnoClass::Greatest_Threat @ 0x006F8DF0` — how an object picks what to
//! shoot when nobody told it to.
//!
//! This is the passive-acquisition scanner: the expanding-ring cell walk, the
//! one-candidate-per-cell rule, and the weighted score that ranks what the walk
//! finds. It is reached from `TechnoClass::AI_Update @ 0x006F9E50` through the
//! passive driver at `0x00709820` (vtable `+0x39C`) and the per-class `+0x3C4`
//! wrappers (`UnitClass @ 0x00743190`, `BuildingClass @ 0x00445F00`,
//! `FootClass @ 0x004D9920`).
//!
//! ## Shape of the native scan
//!
//! 1. Radius. `TechnoClass::Threat_Range @ 0x00707E60` (vtable `+0x31C`) turns
//!    the mission's mask into a lepton radius — that part lives in
//!    [`super::threat_range`]; a healer on Guard takes 0x200 instead
//!    (`0x006F9024..0x006F903E`). A zero radius means "no cutoff of the scan's
//!    own". The walk then uses the current weapon's range for a
//!    non-Gattling turreted type, GuardRange for an underwater, organic,
//!    self-healing type, or the wider of weapon slots 0/1 otherwise. It adds
//!    one cell and AirRangeBonus (`0x006F9068..0x006F9148`).
//! 2. Airborne pre-pass. A mask with the AA bit (`4`) sweeps the airborne
//!    bucket grid first (`0x006F91A7`), evaluating **every** airborne object in
//!    reach — aircraft and jumpjets — with the Unit and Infantry class bits
//!    added (`0x006F91C2`). They are therefore scored before any ground cell
//!    and win ties; a mask of exactly 5 walks no rings after it.
//! 3. Ring walk. `for r in 0..radius`: a row pass over `(cx-r..=cx+r, cy-r)`
//!    then `(…, cy+r)`, then a column pass over `(cx-r, cy+1-r..cy+r-1)` then
//!    `(cx+r, …)`. At `r == 0` the centre cell is visited twice — that is the
//!    literal loop, and it is harmless because the second visit re-picks the
//!    same candidate at the same score.
//! 4. Each cell contributes **at most one** candidate:
//!    `TechnoClass::Scan_Cell_For_Target @ 0x006F8960` walks a single object
//!    list — the bridge-deck list `CellClass+0xE8` when it is non-empty, else
//!    the ground list `CellClass+0xE4` — and stops at the first hostile entry.
//!    If that one entry is then rejected by the candidate gate, the cell yields
//!    nothing; the objects behind it are never looked at.
//! 5. The best is kept only on a **strictly greater** score (init −1), so ties
//!    go to whatever the walk reached first.
//! 6. After each ring, `if (best && (r == radius/4 || r == radius/2)) return`
//!    (`0x006F9AE2..0x006F9B0A`). A close-enough target ends the scan early —
//!    this is why a defence shoots the attacker at its feet rather than the
//!    juicier one three cells further out. Phobos'
//!    `[General] DisableOveroptimizationInTargeting` hooks `0x006F9AF4` and
//!    resumes at `0x006F9B1B`, past both compares, so the walk visits every
//!    ring up to its bound ([`is_early_return_ring`]).
//!
//! ## The score
//!
//! `TechnoClass::Calculate_Threat_Score @ 0x0070CD10` is a weighted sum around
//! a `100000.0` base, truncated to an integer by the caller. Five coefficients
//! select between two sets on the scorer house's `HouseClass+0x1FB` byte
//! (`0x0070CD4E`): clear takes the `[General] Dumb*Coefficient` set, set takes
//! the scorer TYPE's own `MyEffectivenessCoefficient=` family. The byte is set
//! by `HouseClass::Constructor @ 0x004F644E` for any house built from a
//! `HouseTypeClass`, which is every house `ScenarioClass::Create_Houses @
//! 0x00687F10` makes, and nothing ever clears it — so the per-type set is live
//! from the first frame of the match. See [`HOUSE_SELECTS_OWN_COEFFICIENTS`].
//!
//! ## Shroud
//!
//! There is no shroud gate here, and the gate VERA used to apply
//! (`FogState::is_cell_visible` on the candidate's cell) has been removed.
//! `Evaluate_Candidate` was read end to end: its only visibility arms are the
//! cloak/sensor test at `0x006F7DA9` and the "discovered by the local player"
//! test at `0x006F81BE..0x006F81F4`, and the latter is behind
//! `g_GameMode == 0` — campaign only, since a skirmish runs mode 5. In the
//! campaign a human player's scanner skips a non-aircraft candidate the player
//! has neither owned nor discovered (the Techno history bytes, not the cell's
//! shroud). Retail therefore lets a skirmish unit acquire an enemy standing in
//! unexplored ground, and fires on it: no fire path reads shroud either
//! (GetFireError `0x006FC0B0` has no shroud code, and `IsFogged @
//! 0x005865E0` is a constant false).
//!
//! ## Other residuals
//!
//! DistributedFire collects accepted air/ring scores here; its private
//! GameEntity owner implements709550 and the world commits class assignment.
//! Flat scans deliberately clear candidates without appending.
//!
//! - The ring walk's wall fallback ([`wall_threat_score`], `0x006F8C10`)
//!   lets a computer house whose difficulty row has `DestroyWalls=yes` pick
//!   an enemy wall cell. Retail RULESMD sets `no` on all three rows and no
//!   retail map sets the key, so stock games never take it.
//! - The threat mask (the callsite literal, the class overrides and the
//!   flags word) is [`super::threat_mask`]'s; its residuals are listed there.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, map/ and sim/ only.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::ops::ControlFlow;

use super::combat_targeting::AttackerSnapshot;
#[cfg(test)]
use super::combat_weapon::get_weapon;
use super::combat_weapon::{
    AttackerFacts, SelectedWeapon, TargetFacts, attacker_facts_with_gattling_stage,
    controlled_transport_house,
    current_weapon, fixed_weapon_index_with_slots, get_weapon_against, is_ally_by_object, is_armed,
    is_occupied, occupied_reach_cells_upgraded, passive_scan_class_bits,
    primary_warhead_spares_medium_and_wood, resolve_weapon_index_against, selected_weapon,
    selected_weapon_from_type, techno_target_facts, weapon_record_against,
};
use super::phobos_multiweapon::{WeaponSelectionWorld, what_weapon_should_i_use_with_world};
use super::threat_mask::{self, InfantryScanner};
use super::threat_range::{PhobosTargetType, ScanMission, ScanRange, scan_range};
use crate::map::cell_index::{
    MAX_CELL_SIDE, NativeCellIdentity, square_ring_cells, square_rings_covering_rect,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::{ObjectCategory, ObjectType, TargetZoneScanType, VhpScan};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
};
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::game_entity::{DistributedFireCandidate, GameEntity};
use crate::sim::house_diplomacy::{AskerAllies, HouseAlliances};
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::movement::coord_cell;
use crate::sim::movement::ground_pose::{
    object_center_xy, object_get_coords, object_world_z_leptons, position_world_coord,
    position_world_xy,
};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::occupancy::{CellObjectMember, OccupancyGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::{ProjectileCoord, cell_ref_target_coord};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::map_rect;
use crate::sim::world::map_size_diamond;
use crate::util::lepton::{lepton_to_cell, lepton_to_cell_packed};
use crate::util::native_x87::{
    MaskedX87Chop53 as ScoreX87, MaskedX87Ordering, MaskedX87Value, NativeF64Bits,
};

/// `TechnoClass::Calculate_Threat_Score`'s additive base, `DAT_007F4E90`.
const THREAT_SCORE_BASE: f64 = 100_000.0;

/// Foot `+0x688`: a stopped object that could not fire at its target narrows
/// its next scans (`FootClass::Greatest_Threat @ 0x004D9920`). The Foot
/// constructor clears it (`0x004D33A8`). Independent of Techno's
/// passive-target byte `+0x50C`.
///
/// - [`Self::mark_stopped_cannot_fire`]: Drive (`0x004B2E9F`), Ship
///   (`0x006A24F2`) and Hover (`0x0051684D`) stop with a target they cannot
///   fire at, before the team's Scan_Limit and target clear; the team action
///   (`0x006EC3BD`) also sets it after each member's class target clear.
/// - [`Self::finish_scan`]: the Foot scan clears it after an empty completed
///   base scan (`0x004D9951..0x004D9955`); class overrides that return before
///   Foot's leave it.
/// - [`Self::clear_for_rescue`]: `Mission_Rescue` resets it before its direct
///   mask-0 scan (`0x004DE03E`).
pub(crate) use vera20k_sim_world::sim::combat::RetargetAfterStop;

/// The five weights of `TechnoClass::Calculate_Threat_Score @ 0x0070CD10`, in
/// the order the native body loads them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ThreatCoefficients {
    /// `A` — the scorer's own weapon effectiveness against the candidate.
    pub my_effectiveness: f64,
    /// `B` — the candidate's weapon effectiveness against the scorer, negated
    /// when the candidate is already aiming at the scorer.
    pub target_effectiveness: f64,
    /// `C` — the candidate type's `SpecialThreatValue=`.
    pub target_special_threat: f64,
    /// `D` — the candidate's live health ratio.
    pub target_strength: f64,
    /// `E` — distance beyond the scorer's weapon range, in whole cells on the
    /// `NullCoord` branch and in LEPTONS on the supplied-coordinate one; see
    /// [`ThreatReference`].
    pub target_distance: f64,
}

impl ThreatCoefficients {
    /// The `HouseClass+0x1FB` branch at `0x0070CD4E`, which reads the byte on
    /// the SCORER's owner (`0x0070CD48: EAX = [EDI+0x21C]`, EDI = `this` = the
    /// attacker) and takes the scorer TYPE's own coefficients when it is set.
    ///
    /// Pass [`HOUSE_SELECTS_OWN_COEFFICIENTS`] for it; the clear branch is kept
    /// because it is the native alternative, not because VERA can reach it.
    pub(crate) fn resolve(
        rules: &RuleSet,
        scorer_type: &ObjectType,
        scorer_house_byte_set: bool,
    ) -> Self {
        let general = &rules.general;
        if scorer_house_byte_set {
            // CalculateThreatScore70CD10 loads the five stored type
            // doubles. ReadINI71551E..715720 already resolved their defaults.
            let coefficients = scorer_type.threat_coefficients();
            Self {
                my_effectiveness: coefficients.my_effectiveness(),
                target_effectiveness: coefficients.target_effectiveness(),
                target_special_threat: coefficients.target_special_threat(),
                target_strength: coefficients.target_strength(),
                target_distance: coefficients.target_distance(),
            }
        } else {
            Self {
                my_effectiveness: general.dumb_my_effectiveness_coefficient,
                target_effectiveness: general.dumb_target_effectiveness_coefficient,
                target_special_threat: general.dumb_target_special_threat_coefficient,
                target_strength: general.dumb_target_strength_coefficient,
                target_distance: general.dumb_target_distance_coefficient,
            }
        }
    }
}

/// `HouseClass+0x1FB` for every house VERA can create: **set**.
///
/// The byte has three writers in the whole image and none of them clears it
/// after construction:
/// - `HouseClass::Constructor @ 0x004F54A0` zeroes it at `0x004F5740`
///   (`MOV [EBP+0x1FB], BL` with `EBX == 0`) and then sets it at `0x004F644E`
///   (`MOV byte [EBP+0x1FB], 1`) behind `0x004F6448 CMP ESI,EBX / JZ` — ESI is
///   the constructor's `HouseTypeClass*` argument, the same pointer stored to
///   `HouseClass+0x34` and used for the country name copy a few lines later.
/// - `HouseClass::Mark_Has_Buildings @ 0x00509130` (`*(byte*)(this+0x1FB) = 1`
///   and nothing else), called only from `BuildingClass::Limbo @ 0x00445DEF`
///   and `BuildingClass::Unlimbo @ 0x00440A17`.
///
/// All four `HouseClass` constructions in `ScenarioClass::Create_Houses @
/// 0x00687F10` (`0x00687FC3`, `0x006881A0`, `0x006882FE`, `0x00688351`) push a
/// `HouseTypeClass*` taken from the type array at `0x00A83C9C` — by country
/// index for the player houses, by name lookup (`0x005117D0`) for the fixed
/// special houses. So the byte is 1 from the frame a house is created, the
/// Limbo/Unlimbo marker only re-sets an already-set byte, and the scorer TYPE's
/// own `MyEffectivenessCoefficient=` family is the live set for the whole
/// match — including the opening minute before the MCV deploys.
///
/// This replaces an earlier "does the house own a live building right now?"
/// derivation, which took the `[General] Dumb*Coefficient` branch at match
/// start and again after a house lost its last structure. Native takes neither.
pub(crate) const HOUSE_SELECTS_OWN_COEFFICIENTS: bool = true;

fn load_threat_double(value: f64) -> MaskedX87Value {
    ScoreX87::load_f64(NativeF64Bits::from_bits(value.to_bits()))
}

fn spill_threat_double(value: MaskedX87Value) -> MaskedX87Value {
    ScoreX87::load_f64(ScoreX87::store_f64_masked_chop(value))
}

/// Term C (`0x0070CEDC..0x0070CEF9`): the candidate type's
/// `SpecialThreatValue=` (`TechnoTypeClass+0x2C0`) weighted and added; then
/// `enemy_bonus`, `EnemyHouseThreatBonus=` when the scorer house's enemy
/// owns the candidate (`0x0070CEFD..0x0070CF19`).
fn special_threat_terms(
    score: MaskedX87Value,
    coefficient: MaskedX87Value,
    special_threat_value: f64,
    enemy_bonus: Option<f64>,
) -> MaskedX87Value {
    let score = spill_threat_double(ScoreX87::add(
        ScoreX87::mul(coefficient, load_threat_double(special_threat_value)),
        score,
    ));
    match enemy_bonus {
        Some(bonus) => spill_threat_double(ScoreX87::add(score, load_threat_double(bonus))),
        None => score,
    }
}

/// `TechnoClass::Calculate_Threat_Score`'s third parameter, in the only two
/// shapes its three callsites pass (`get_xrefs_to 0x0070CD10`).
///
/// The parameter is a `CoordStruct*`, and the first thing the distance term
/// does with it is compare all three words against the `NullCoord` globals
/// `0x00B0EA90/94/98` (`CMP EAX,ECX` / `CMP ECX,[0x00b0ea94] @ 0x0070CFA9` /
/// `CMP EDX,[0x00b0ea98] @ 0x0070CFB5`, then `JZ 0x0070D023 @ 0x0070CFBC`).
/// **The two branches are not the same computation at a different starting
/// point — they are the same geometry at a 256x different SCALE**, so which one
/// runs decides whether distance barely matters or dominates the whole score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThreatReference {
    /// `PUSH 0xb0ea90` — the sentinel, taken by `TechnoClass::ShouldRetaliate`
    /// at both its callsites (`0x00708A81`, `0x00708A92`) and by every
    /// `Evaluate_Candidate` callsite except the mask-0 flat walk
    /// (`PUSH 0xb0ea90 @ 0x006F929A` on the ring walk, `@ 0x006F9C18` on the
    /// aircraft pre-walk).
    ///
    /// Native then measures scorer-to-candidate through both objects' own
    /// `vt+0x48` (`0x0070D02C`, `0x0070D03A`): a building's foundation centre
    /// (`BuildingClass::GetCoords @ 0x00447AC0`), any other object's Location
    /// (`ObjectClass::GetCoords @ 0x005F65A0`), both from
    /// [`object_get_coords`]. It converts the distance to **whole CELLS**:
    /// `CDQ ; AND EDX,0xff ; ADD EAX,EDX ; SAR EAX,0x8` at
    /// `0x0070D094`-`0x0070D09D`.
    NullCoord,
    /// `Greatest_Threat`'s actual coordinate argument, forwarded by the flat
    /// walk at6F9D64. Hunt supplies Object coords; Rescue supplies ArchiveTarget
    /// coords (4DE056). The distance remains in leptons (70D021), while the
    /// weapon range remains in cells. An exact [0,0,0] value takes NullCoord's
    /// object-distance/cell branch; [0,0,1] is a real coordinate.
    Coords([i32; 3]),
}

/// A scorer loaded once for [`calculate_threat_score_prepared`]: retaliation
/// scores the same victim against two candidates, and the live values match
/// what [`calculate_threat_score`] reads when it loads the scorer itself.
pub(crate) struct ThreatScorer<'a> {
    scorer: &'a GameEntity,
    scorer_status: crate::sim::entity_store::HotStatus,
    scorer_mission: crate::sim::mission::MissionCom,
    scorer_type: &'a ObjectType,
    scorer_coords: DriveCoord,
}

impl<'a> ThreatScorer<'a> {
    pub(crate) fn new(
        scorer: &'a GameEntity,
        scorer_status: crate::sim::entity_store::HotStatus,
        scorer_mission: crate::sim::mission::MissionCom,
        scorer_type: &'a ObjectType,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> Self {
        let scorer_coords = object_get_coords(scorer, scorer_status.on_bridge(), terrain);
        Self {
            scorer,
            scorer_status,
            scorer_mission,
            scorer_type,
            scorer_coords,
        }
    }
}

/// `TechnoClass::Calculate_Threat_Score @ 0x0070CD10`. The distance term's
/// scale is chosen by `reference`; see [`ThreatReference`].
///
/// Term order and the per-term 64-bit store are the native ones: every
/// intermediate is written back to the `[ESP+0x10]` double between terms, and
/// only the final `beyond*E + acc + 100000` is evaluated on the x87 stack.
///
/// `scorer_enemy_house` is the scorer house's current enemy (`+0x5600`,
/// written by `HouseClass::UpdateAngerNodes @ 0x00504842`); a candidate it
/// owns earns `[General] EnemyHouseThreatBonus=` (`0x0070CEE6..0x0070CF19`).
#[cfg(any(test, debug_assertions))]
pub(crate) fn calculate_threat_score(
    entities: &EntityStore,
    scorer_id: u64,
    candidate_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
    coefficients: ThreatCoefficients,
    reference: ThreatReference,
    scorer_enemy_house: Option<InternedId>,
    frame: i32,
) -> Option<MaskedX87Value> {
    let (scorer_slot, scorer) = entities.get_in_hot_slot(scorer_id)?;
    let scorer_status = entities.status_at(scorer_slot);
    let scorer_mission = entities.mission_at(scorer_slot);
    let scorer_type = interner.object_type(scorer.type_ref(), rules)?;
    let scorer = ThreatScorer::new(scorer, scorer_status, scorer_mission, scorer_type, terrain);
    calculate_threat_score_prepared(
        entities,
        &scorer,
        candidate_id,
        rules,
        interner,
        terrain,
        alliances,
        world,
        coefficients,
        reference,
        scorer_enemy_house,
        frame,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn calculate_threat_score_prepared(
    entities: &EntityStore,
    scorer: &ThreatScorer<'_>,
    candidate_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
    coefficients: ThreatCoefficients,
    reference: ThreatReference,
    scorer_enemy_house: Option<InternedId>,
    frame: i32,
) -> Option<MaskedX87Value> {
    let (candidate_slot, candidate) = entities.get_in_hot_slot(candidate_id)?;
    let candidate_core = entities.core_at(candidate_slot);
    let candidate_status = candidate_core.status();
    let candidate_health = candidate_core.health();
    let candidate_mission = entities.mission_at(candidate_slot);
    let pair = ThreatPair {
        frame,
        scorer: scorer.scorer,
        scorer_status: scorer.scorer_status,
        scorer_type: scorer.scorer_type,
        scorer_coords: scorer.scorer_coords,
        candidate,
        candidate_health,
        candidate_mission,
        candidate_slot: Some(candidate_slot),
        candidate_type: interner.object_type(candidate.type_ref(), rules)?,
        candidate_coords: object_get_coords(candidate, candidate_status.on_bridge(), terrain),
        candidate_allies_scorer: is_ally_by_object(
            alliances,
            interner,
            candidate.owner(),
            scorer.scorer.owner(),
        ),
    };
    // A: the scorer's selected weapon against the candidate.
    let candidate_as_target = techno_target_facts(
        candidate,
        entities.cloak(candidate.stable_id()),
        candidate_status,
        pair.candidate_type,
        terrain,
        is_ally_by_object(
            alliances,
            interner,
            scorer.scorer.owner(),
            candidate.owner(),
        ),
        frame,
        rules,
        interner,
    )
    .with_health(candidate_health.current());
    let scorer_weapon = crate::sim::combat::phobos_multiweapon::resolve_selected_weapon_with_world(
        rules,
        scorer.scorer,
        pair.scorer_type,
        &attacker_facts_with_gattling_stage(
            scorer.scorer,
            scorer.scorer_mission,
            pair.scorer_type,
            entities.gattling(scorer.scorer.stable_id()).stage(),
        ),
        Some(&candidate_as_target),
        entities,
        interner,
        terrain,
        alliances,
        world,
    );
    threat_score(
        &pair,
        scorer_weapon.as_ref(),
        None,
        entities,
        rules,
        interner,
        terrain,
        alliances,
        world,
        coefficients,
        reference,
        scorer_enemy_house,
    )
}

/// Scanner-as-target facts reused across a scan's candidate scores. Phobos
/// health thresholds read the scanner's live health, so it must match
/// [`calculate_threat_score`]'s per-candidate fallback.
#[allow(clippy::too_many_arguments)]
fn scanner_threat_target_facts<'a>(
    entities: &'a EntityStore,
    scanner: &'a GameEntity,
    scanner_status: crate::sim::entity_store::HotStatus,
    scanner_obj: &'a ObjectType,
    terrain: Option<&'a ResolvedTerrainGrid>,
    frame: i32,
    rules: &'a RuleSet,
    interner: &'a StringInterner,
) -> TargetFacts<'a> {
    let facts = techno_target_facts(
        scanner,
        entities.cloak(scanner.stable_id()),
        scanner_status,
        scanner_obj,
        terrain,
        false,
        frame,
        rules,
        interner,
    );
    match entities.get_with_core(scanner.stable_id()) {
        Some((_, core)) => facts.with_health(core.health().current()),
        None => facts,
    }
}

/// The two objects [`threat_score`] weighs, their types, and whether the
/// candidate's house counts the scorer's as an ally (the B term's question).
struct ThreatPair<'e, 'r> {
    /// The game frame the web timers are read at.
    frame: i32,
    scorer: &'e GameEntity,
    scorer_status: crate::sim::entity_store::HotStatus,
    scorer_type: &'r ObjectType,
    scorer_coords: DriveCoord,
    candidate: &'e GameEntity,
    candidate_health: super::Health,
    candidate_mission: crate::sim::mission::MissionCom,
    candidate_slot: Option<crate::sim::entity_store::EntitySlot>,
    candidate_type: &'r ObjectType,
    candidate_coords: DriveCoord,
    candidate_allies_scorer: bool,
}

/// [`calculate_threat_score`] with the scorer's selected weapon against the
/// candidate (its A term) already chosen: a target scan has chosen it for the
/// candidate's verses gate.
#[allow(clippy::too_many_arguments)]
fn threat_score(
    pair: &ThreatPair<'_, '_>,
    scorer_weapon: Option<&SelectedWeapon<'_>>,
    scorer_as_target_base: Option<TargetFacts<'_>>,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    world: Option<&WeaponSelectionWorld<'_>>,
    coefficients: ThreatCoefficients,
    reference: ThreatReference,
    scorer_enemy_house: Option<InternedId>,
) -> Option<MaskedX87Value> {
    let &ThreatPair {
        frame,
        scorer,
        scorer_status,
        scorer_type,
        scorer_coords,
        candidate,
        candidate_health,
        candidate_mission,
        candidate_slot,
        candidate_type,
        candidate_coords,
        candidate_allies_scorer,
    } = pair;
    let coeff_a = load_threat_double(coefficients.my_effectiveness);
    let coeff_b = load_threat_double(coefficients.target_effectiveness);
    let coeff_c = load_threat_double(coefficients.target_special_threat);
    let coeff_d = load_threat_double(coefficients.target_strength);
    let coeff_e = load_threat_double(coefficients.target_distance);
    let mut score = ScoreX87::load_i32(0);

    // B: the candidate's selected weapon against the scorer. Unarmed
    // non-structures cannot have upgrades or garrison weapons, so skip
    // building attacker/target facts for them altogether.
    if candidate.category().is_structure() || candidate_type.weapon_record_count() > 0
    {
        let scorer_as_target = match scorer_as_target_base {
            Some(base) => base.with_ally(candidate_allies_scorer),
            None => {
                let mut facts = techno_target_facts(
                    scorer,
                    entities.cloak(scorer.stable_id()),
                    scorer_status,
                    scorer_type,
                    terrain,
                    candidate_allies_scorer,
                    frame,
                    rules,
                    interner,
                );
                if let Some((_, core)) = entities.get_with_core(scorer.stable_id()) {
                    facts = facts.with_health(core.health().current());
                }
                facts
            }
        };
        if let Some(selected) =
            crate::sim::combat::phobos_multiweapon::resolve_selected_weapon_with_world(
                rules,
                candidate,
                candidate_type,
                &attacker_facts_with_gattling_stage(
                    candidate,
                    candidate_mission,
                    candidate_type,
                    entities.gattling(candidate.stable_id()).stage(),
                ),
                Some(&scorer_as_target),
                entities,
                interner,
                terrain,
                alliances,
                world,
            )
        {
            let verses = ScoreX87::load_f64(
                selected
                    .warhead
                    .interaction(crate::sim::shield::warhead_armor_for_target(
                        interner,
                        rules,
                        scorer,
                        &selected.warhead,
                    ))
                    .multiplier(),
            );
            let mut term = ScoreX87::mul(coeff_b, verses);
            let candidate_target = candidate_slot.map_or_else(
                || entities.attack_target_of(candidate.stable_id()),
                |slot| entities.attack_target_at(slot).target(),
            );
            if candidate_target
                .is_some_and(|target| target == super::TargetKind::Entity(scorer.stable_id()))
            {
                term = ScoreX87::neg(term);
            }
            score = spill_threat_double(term);
        }
    }

    score = special_threat_terms(
        score,
        coeff_c,
        candidate_type.special_threat_value,
        (scorer_enemy_house == Some(candidate.owner()))
            .then_some(rules.general.enemy_house_threat_bonus),
    );

    // A: the scorer's selected weapon against the candidate, retained for the
    // native range term below.
    if let Some(selected) = scorer_weapon {
        let verses = ScoreX87::load_f64(
            selected
                .warhead
                .interaction(crate::sim::shield::warhead_armor_for_target(
                    interner,
                    rules,
                    candidate,
                    &selected.warhead,
                ))
                .multiplier(),
        );
        score = spill_threat_double(ScoreX87::add(ScoreX87::mul(coeff_a, verses), score));
    }

    // D: live candidate health ratio (`ObjectClass::GetHealthRatio @ 0x005F5C60`).
    let health_ratio = candidate_health.ratio(candidate_type.strength);
    score = spill_threat_double(ScoreX87::add(ScoreX87::mul(health_ratio, coeff_d), score));

    // E: distance beyond the scorer's selected weapon range. With no weapon
    // selected native falls back to the scorer type's `GuardRange`
    // (`TechnoTypeClass+0x5B8`, `0x0070CF81`) — NOT `Sight`.
    //
    // The RANGE is always shifted to whole cells (`SAR EAX,0x8 @ 0x0070CF99`,
    // stored to `[ESP+0xC]` and reloaded as EDI at `0x0070D0A0`). The DISTANCE
    // is shifted only on the `NullCoord` branch, so the subtraction at
    // `SUB EAX,EDI @ 0x0070D0A9` mixes leptons with cells whenever a caller
    // supplies a coordinate. That is not a bug being reproduced blind: it is
    // what makes a hunting unit overwhelmingly nearest-first, because with
    // stock `[General] TargetDistanceCoefficientDefault=-10` against the
    // `100000` base at `0x0070D0C4`, anything past roughly 39 cells drives the
    // score negative and `Evaluate_Candidate`'s tail clamps it to 1.
    // Both objects' GetCoords (vt+0x48: a building's foundation centre):
    // `0x0070CFC7` for the candidate against a supplied coordinate,
    // `0x0070D02C`/`0x0070D03A` for both on the NullCoord branch. Either sum
    // is `(dx² + dz²) + dy²`.
    let (scorer_coord, null_coord) = match reference {
        ThreatReference::NullCoord | ThreatReference::Coords([0, 0, 0]) => (scorer_coords, true),
        ThreatReference::Coords([x, y, z]) => (DriveCoord { x, y, z }, false),
    };
    let candidate_coord = candidate_coords;
    let distance_leptons = crate::util::native_x87::distance_3d_leptons(
        [scorer_coord.x, scorer_coord.z, scorer_coord.y],
        [candidate_coord.x, candidate_coord.z, candidate_coord.y],
    );
    let distance = if null_coord {
        // `CDQ ; AND EDX,0xff ; ADD EAX,EDX ; SAR EAX,0x8` at `0x0070D094`.
        lepton_to_cell(distance_leptons)
    } else {
        // `JMP 0x0070D0A0 @ 0x0070D021` — the shift is on the other branch.
        distance_leptons
    };
    let range_cells = scorer_weapon.map_or_else(
        || {
            scorer_type
                .guard_range
                .map_or(0, |range| range.to_num::<i32>())
        },
        // Weapon+B4 leptons (`0x0070CF6F`), which `CDQ ; AND EDX,0xff ;
        // ADD EAX,EDX ; SAR EAX,8` (`0x0070CF90..0x0070CF99`) divides by 256
        // toward zero.
        |selected| {
            let range = if rules.phobos() && !rules.ra2() && is_occupied(scorer, scorer_type) {
                // Phobos (hook at `0x0070CF6F`) asks
                // `WeaponTypeExt::GetRangeWithModifiers`, which answers an
                // occupied building's range with `OccupyWeaponRange` in
                // leptons before applying the range modifiers. The original
                // Red Alert 2 has no such key.
                rules.garrison_rules.occupy_weapon_range.wrapping_mul(256)
            } else {
                selected.weapon.range_leptons
            };
            crate::sim::attach_effect_state::range_with_modifiers(
                scorer,
                &selected.weapon.id,
                range,
                rules,
                Some(entities),
                interner,
            ) / 256
        },
    );
    let beyond_range = distance.wrapping_sub(range_cells).max(0);
    score = ScoreX87::add(
        ScoreX87::mul(ScoreX87::load_i32(beyond_range), coeff_e),
        score,
    );
    Some(ScoreX87::add(score, load_threat_double(THREAT_SCORE_BASE)))
}

/// `EvaluateCandidate6F7CF7..6F7D13`, before its weapon-verses check.
fn rejects_vhp_candidate(mode: VhpScan, estimated_health: i32) -> bool {
    mode == VhpScan::Strong && estimated_health <= 0
}

/// Native `_ftol` at6F870B precedes VHPScan and the later integer modifiers.
fn truncate_score(score: MaskedX87Value) -> i32 {
    // Native reads low EAX, including wrapping signed64 results and masked
    // conversion-indefinite. A checked i32 conversion wrongly rejects them.
    ScoreX87::ftol_i32_low_masked(score)
}

/// `EvaluateCandidate6F8719..6F875F`; original-byte corpus: vhp_scan.json.
fn adjust_vhp_score(mode: VhpScan, estimated_health: i32, strength: i32, score: i32) -> i32 {
    if mode != VhpScan::Normal {
        score
    } else if estimated_health <= 0 {
        score / 2
    } else if estimated_health <= strength / 2 {
        score.wrapping_mul(2)
    } else {
        score
    }
}

/// Final6F8928..6F8939 acceptance, after all integer score modifiers.
fn finish_score(score: i32) -> Option<i32> {
    if score == 0 {
        return None;
    }
    Some(score.max(1))
}

/// Phobos' `GreatestThreat` starts every mode from `-1` and its `bestVal < 0`
/// arm accepts the first value, including a negative or NaN one. Native scores
/// are positive, so the same start keeps native's greatest and least ordering.
fn initial_best_score() -> f64 {
    -1.0
}

fn keeps_score(order: super::ThreatOrder, score: f64, best: f64) -> bool {
    // Phobos' `bestVal < 0` arm keeps accepting while the best is negative;
    // native scores never go below 0, so only Phobos' own double values reach
    // it. A NaN score leaves `best` NaN after the first accept, and every
    // later comparison is false, as in C++.
    match order {
        super::ThreatOrder::Greatest | super::ThreatOrder::Farthest => score > best || best < 0.0,
        super::ThreatOrder::Least | super::ThreatOrder::Nearest => score < best || best < 0.0,
    }
}

/// `ObjectClass::Distance_To @ 0x005F6440`: XY-only distance from the
/// scanner's GetCoords to the candidate's, with a target building's
/// foundation discounted.
fn phobos_object_distance(scanner: &GameEntity, candidate: &GameEntity) -> i32 {
    let from = crate::sim::movement::ground_pose::object_center_xy(scanner);
    let to = crate::sim::movement::ground_pose::object_center_xy(candidate);
    let target_foundation = (candidate.category().is_structure()).then(|| {
        let (width, height) = candidate.seldom.type_facts.foundation().dimensions();
        (i32::from(width), i32::from(height))
    });
    crate::util::native_x87::object_planar_distance(from, to, target_foundation)
}

/// `MapClass::IsLinkedBridgeDestroyed @ 0x00587410` for `pTechno->GetMapCoords`
/// (Phobos target types 33 and 37). The complete native query is VERA's
/// `repair_query::can_repair`, whose Y-major 5x5 tile/overlay selection and
/// directed record walks are already pinned by the `587410` oracle.
fn phobos_linked_bridge_destroyed(ctx: &ScanContext<'_>, candidate: &GameEntity) -> bool {
    let Some(terrain) = ctx.terrain else {
        return false;
    };
    let Some(world) = ctx.fire_world else {
        return false;
    };
    let Some(bridge_state) = world.bridge_state else {
        // A world-less scan has no MapClass+0x54 record vector; fail closed
        // instead of guessing the linked bridge state.
        return false;
    };
    let records = bridge_state.endpoint_records();
    let center = coord_cell(position_world_coord(&candidate.position));
    crate::sim::bridge_state::repair_query::can_repair(
        &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
        world.overlays,
        records,
        center,
    )
}

/// The leader-distance score of Phobos' `calcThreatMode` 2/3: the same
/// integer `DistanceFrom` the native comparison uses.
fn phobos_distance_score(ctx: &ScanContext<'_>, candidate: &GameEntity) -> f64 {
    f64::from(phobos_object_distance(ctx.scanner, candidate))
}

/// Phobos' `GreatestThreat` `calcThreatMode` 0/1 value (`Ext/Script/
/// Mission.Attack.cpp`): `ThreatPosed`, positive `SpecialThreatValue`, the
/// target house's enemy bonus and damage, then distance attenuation and
/// `VHPScan`. This is deliberately separate from gamemd's
/// `Calculate_Threat_Score`: Phobos does not include the effectiveness terms,
/// the target's own weapon or the quarry/VHP integer tail.
fn phobos_threat_score(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_health: super::Health,
    candidate_obj: &ObjectType,
) -> f64 {
    let mut object_threat = f64::from(candidate_obj.threat_posed);
    if candidate_obj.special_threat_value > 0.0 {
        object_threat += candidate_obj.special_threat_value
            * ctx
                .rules
                .general
                .threat_coefficient_defaults()
                .target_special_threat();
    }
    let target_house_is_scanner_enemy = ctx
        .fire_world
        .and_then(|world| world.houses.get(&candidate.owner()))
        .and_then(|house| house.enemy_house())
        == Some(ctx.scanner.owner());
    if target_house_is_scanner_enemy {
        object_threat += ctx.rules.general.enemy_house_threat_bonus;
    }
    let health = f64::from(candidate_health.current());
    // Phobos calls `GetHealthPercentage`, whose x87 quotient is rounded to the
    // C++ `double` it returns.
    let health_ratio = f64::from_bits(
        ScoreX87::store_f64_masked_chop(candidate_health.ratio(candidate_obj.strength)).bits(),
    );
    object_threat += health * (1.0 - health_ratio);
    // `ObjectClass::Distance_To @ 0x005F6440`: XY-only, with the target
    // building's foundation discounted.
    let distance = f64::from(phobos_object_distance(ctx.scanner, candidate));
    let mut value = object_threat * 128.0 / (distance / 256.0 + 1.0);
    if ctx.attacker_obj.vhp_scan == VhpScan::Normal {
        let estimated_health = ctx
            .entities
            .estimated_health(candidate.stable_id())
            .map_or(0, |estimated| estimated.get());
        if estimated_health <= 0 {
            value /= 2.0;
        } else if estimated_health <= candidate_obj.strength / 2 {
            value *= 2.0;
        }
    }
    value
}

/// The ring index at which the native walk returns early once it holds a
/// candidate (`0x006F9AE2..0x006F9B0A`; both divides truncate toward zero).
/// Phobos' `[General] DisableOveroptimizationInTargeting` takes the whole test
/// away — see the caller's `early_return`.
fn is_early_return_ring(ring: i32, radius: i32) -> bool {
    ring == radius / 4 || ring == radius / 2
}

/// Walk bound in cells, `iStack_34` in `Greatest_Threat`.
///
/// A non-zero radius (`Threat_Range`'s, or a Guard healer's 0x200) is itself
/// the bound, truncated to cells toward zero (`0x006F9042..0x006F904D`). A zero
/// one — plain Guard on a type with no `GuardRange=` — selects a range:
/// `GetWeaponRange(CurrentWeaponNumber)` for a non-Gattling type with
/// `TurretCount > 0` (`0x006F9068..0x006F908E`), else `GuardRange` for an
/// underwater, organic, self-healing type (`0x006F9090..0x006F90DC`), else
/// Phobos' `GetMultiWeaponRange` when `MultiWeapon` is on (`0x6F90DE` hook,
/// with no `IsGattling` guard), else the wider range of weapon slots 0/1. The
/// selected range and AirRangeBonus each truncate to cells toward zero, then
/// the bound adds both and one cell.
/// This bounds the SEARCH; the candidate's own InRange still gates acceptance.
/// An occupied building replaces that prior bound with one ring beyond its
/// reach (`0x006F917D..0x006F91A7`; tools/garrison_oracle/weapon_range.json).
fn scan_radius_cells(
    scanner: &GameEntity,
    obj: &ObjectType,
    rules: &RuleSet,
    range: ScanRange,
    weapon_range: i32,
    entities: &EntityStore,
    interner: &StringInterner,
) -> i32 {
    if is_occupied(scanner, obj) {
        return occupied_reach_cells_upgraded(scanner, obj, rules, Some(entities)).wrapping_add(1);
    }
    match range {
        ScanRange::Hard(leptons) => lepton_to_cell(leptons),
        ScanRange::CanFireAt => {
            let leptons = if obj.turret_count > 0 && !obj.is_gattling {
                // The walk bound takes the current slot natively
                // (`0x006F9068..0x006F908E`), whatever the Phobos switch says;
                // GetGuardRange's own fallback is a different shape.
                crate::sim::combat::threat_range::turret_guard_weapon_range(
                    scanner, obj, entities, rules, interner,
                )
            } else if obj.underwater && obj.organic && obj.self_healing {
                obj.guard_range.map_or(0, |range| range.to_bits() >> 8)
            } else if rules.phobos() && obj.multi_weapon {
                // Phobos hook `0x6F90DE` replaces the zero-radius fallback
                // with `GetMultiWeaponRange` whenever `MultiWeapon` is on;
                // unlike GetGuardRange's hook it has no `IsGattling` guard.
                crate::sim::combat::threat_range::multi_weapon_range(
                    scanner, obj, entities, rules, interner,
                )
            } else {
                weapon_range
            };
            let air_bonus = obj.air_range_bonus.map_or(0, |bonus| bonus.to_bits() >> 8);
            lepton_to_cell(leptons)
                .wrapping_add(lepton_to_cell(air_bonus))
                .wrapping_add(1)
        }
        // Mask 0 computes no walk bound because it runs no walk — the jump at
        // `0x006F8FE2` skips `iStack_34` along with the rings.
        // [`greatest_threat`] takes the flat-list branch before it reaches
        // here; zero is returned so that any future caller which does ask
        // walks nothing rather than walking the map.
        ScanRange::NoCutoff => 0,
    }
}

/// Everything one scan needs that does not change between candidates,
/// shared by every worker that scores them side by side ([`flat_scores`]).
/// What the scan changes as it goes is its [`ScanState`].
struct ScanContext<'a> {
    entities: &'a EntityStore,
    /// The live scanner, `Greatest_Threat`'s `this`.
    scanner: &'a GameEntity,
    scanner_slot: crate::sim::entity_store::EntitySlot,
    scanner_status: crate::sim::entity_store::HotStatus,
    scanner_mission: crate::sim::mission::MissionCom,
    /// Precomputed scanner world center coordinate (`object_get_coords`).
    scanner_coords: DriveCoord,
    /// Precomputed scanner physical location coordinate (`position_world_coord`).
    scanner_world_coord: DriveCoord,
    /// Whether the scanner's physical cell resolves to a real allocated cell
    /// (never stamps the fallback cell).
    scanner_cell_real: bool,
    /// Pre-resolved one-way alliance row for `attacker.owner`.
    asker_allies: Option<AskerAllies<'a>>,
    /// Precomputed scanner target facts (with `is_ally: false`) for B-term
    /// scoring in `threat_score`.
    scanner_as_target_base: TargetFacts<'a>,
    /// Precomputed `is_armed` for the scanner (used on `ScanRange::CanFireAt`).
    scanner_armed: bool,
    /// Whether `threat_avoidance` can adjust scores for this scanner.
    scanner_supress: bool,
    /// Whether the session spares harvesters from passive acquisition.
    no_harvester_auto_attack: bool,
    /// Overlay/alliance state the InRange line-of-fire walk consults
    /// (0x006F7642). Target selection runs the same `TechnoClass::InRange`
    /// the fire site does, so it has to see the same walls and cliffs or a
    /// unit picks a target it can never legally shoot.
    los: crate::sim::combat::line_of_fire::LineOfFireInputs<'a>,
    rules: &'a RuleSet,
    interner: &'a StringInterner,
    attacker: &'a AttackerSnapshot,
    attacker_obj: &'a ObjectType,
    fog: Option<&'a FogState>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    require_playfield_membership: bool,
    range: ScanRange,
    coefficients: ThreatCoefficients,
    zone_grid: Option<&'a ZoneGrid>,
    /// `Greatest_Threat`'s mask after the scanner's override and the
    /// preamble ([`scanner_mask`]).
    mask: u32,
    /// Actual Greatest_Threat arg2, used as the ring center and forwarded to
    /// Calculate_Threat_Score only by the flat Techno walk.
    scan_coord: [i32; 3],
    standing: ScannerStanding<'a>,
    /// The Cell lists, borrowed as they are: the cell walk reads the retained
    /// `+0xE8`/`+0xE4` head (`0x006F89BF..0x006F89CB`), which current position,
    /// alive state and virtual +78 cannot reconstruct (an initial Jumpjet
    /// Process can retain a ground-list member apart from its airborne
    /// registration). G10's building-in-cell test reads them too.
    cells: &'a OccupancyGrid,
    /// `GetWeaponDamageValue(-1) @ 0x006F3970` is negative: the scanner's
    /// weapon heals. The walks and Evaluate_Candidate ask it of every class
    /// (`0x006F7F3A`, `0x006F8A36`, `0x006F8B72`, `0x006F9C9F`); the preamble
    /// asks only infantry and units ([`threat_mask::preamble_rewrite`]).
    healer: bool,
    /// vt+0x330: an `Engineer=` infantryman (InfantryClass `0x005224D0`
    /// reads InfantryType `+0xEC3`; every other class answers 0).
    engineer: bool,
    /// Berserk (`+0x298`).
    berserk: bool,
    /// Infantry+6D8, read only by Evaluate_Candidate6F7EE6 and the
    /// cell stopping gate6F8ADC. The later offers/air/global gates omit it.
    psycho: bool,
    /// The house (`+0x21C`) of whoever mind-controls (`+0x2C0`) the
    /// `OpenTopped=` transport (`+0x11C`, TechnoType `+0x5E4`) the scanner
    /// rides: `BL` and `EBP` in Evaluate_Candidate (`0x006F7EA2..0x006F7ED8`),
    /// `[ESP+0x1C]` and `EBX` in the cell walk (`0x006F89D1..0x006F8A0A`),
    /// `[ESP+0x13]` in the global walks (`0x006F8FA8..0x006F8FD7`).
    controller_house: Option<InternedId>,
    /// The world GetFireError reads for Evaluate_Candidate's probe
    /// (`0x006F7CE8`) and the scan's other world reads ([`ScanWorld`]).
    fire_world: Option<ScanWorld<'a>>,
    /// Frame and alliances for the Phobos mind-control threat gate
    /// (`0x6F88BF`). Kept separate from `fire_world` so callers with a
    /// world-less scan (`Harvester.CanGuardArea.RequireTarget`) still run it.
    threat_gate: Option<ThreatGateContext<'a>>,
    /// The scanner's selection-ladder facts (`attacker_facts`), read once.
    scanner_facts: AttackerFacts,
    /// Scenario+0 bit `0x800` while the scan runs: campaign's retained map
    /// `[SpecialFlags] HarvesterImmune=`, or a nonzero game mode's Harvester
    /// Truce session bit (`0x00687C16..0x00687C29`). World-less fixtures
    /// (walk and score unit tests) leave it off.
    harvester_immune: bool,
    /// The game frame the web timers are read at; 0 in world-less fixtures.
    frame: i32,
    /// `WebDuration=` of the scanner's webbing warhead, the secondary's
    /// first ([`scanner_web_duration`]); `None` without one.
    scanner_web_duration: Option<i32>,
    /// VERA-only: when the scanner's weapon slot and resolved weapon do not
    /// depend on the candidate, resolved once per scan so `evaluate_candidate`
    /// skips `techno_target_facts`, `what_weapon_should_i_use`, and
    /// `resolve_weapon_index_against`.
    fixed_weapon: Option<(i32, Option<SelectedWeapon<'a>>)>,
    /// VERA-only: for multi-weapon scanners (`fixed_weapon.is_none()`), slot 0
    /// and slot 1 weapons resolved once per scan so `evaluate_candidate` avoids
    /// repeating `weapon_record_against` and `selected_weapon` per candidate.
    slot_weapons: Option<[Option<(Option<&'a WeaponType>, Option<SelectedWeapon<'a>>)>; 2]>,
    /// VERA-only: [`crate::sim::scenario_session::ScenarioSession::truce_harvester_types`]
    /// resolved once per scan, so the HarvesterImmune gate
    /// (`0x006F8009..0x006F8047`) compares ids instead of re-uppercasing each
    /// name per candidate. Empty while the bit is clear, the ordinary
    /// skirmish path.
    harvester_unit_ids: Vec<InternedId>,
    /// VERA-only: the leader's `GetGuardRange(1)` for the Phobos `AreaThreats`
    /// target type, resolved once per scan by
    /// [`crate::sim::combat::threat_range::object_threat_range`]. Zero for
    /// every scan that cannot ask it.
    area_threat_range: i32,
}

/// Frame and alliance context for the Phobos mind-control threat gate.
#[derive(Clone, Copy)]
pub(crate) struct ThreatGateContext<'a> {
    pub(crate) frame: i32,
    pub(crate) alliances: &'a HouseAlliances,
}

/// The world GetFireError reads for Evaluate_Candidate's probe
/// (`0x006F7CE8`) and the scan's other world reads. Every production caller
/// supplies it; `None` only in unit tests of the walk and the score, which
/// then skip those reads.
#[derive(Clone, Copy)]
pub(crate) struct ScanWorld<'a> {
    pub(crate) playfield_bounds: Option<PlayfieldBounds>,
    pub(crate) playfield_size_height: Option<i32>,
    pub(crate) display: &'a DisplayLayers,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) raw_occupation: &'a RawCellOccupationGrid,
    pub(crate) entities: &'a EntityStore,
    pub(crate) spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub(crate) bombs: &'a crate::sim::bomb::BombList,
    pub(crate) voxel_anims: &'a VoxelAnimStore,
    pub(crate) interner: &'a StringInterner,
    pub(crate) type_tech_levels: &'a TypeTechLevels,
    pub(crate) terrain_objects: &'a TerrainObjectStore,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) rng: &'a SimRng,
    pub(crate) alliances: &'a HouseAlliances,
    pub(crate) active_wave_links: &'a ActiveWaveLinks,
    pub(crate) teams: &'a dyn TeamRoster,
    pub(crate) houses: &'a Houses,
    pub(crate) bridge_state: Option<&'a crate::sim::bridge_state::BridgeRuntimeState>,
    pub(crate) zone_grid: Option<&'a ZoneGrid>,
    pub(crate) path_grid: Option<&'a PathGrid>,
    pub(crate) terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) overlays: Option<&'a OverlayGrid>,
    pub(crate) power_states: &'a PowerStates,
}

impl<'a> ScanWorld<'a> {
    /// The Scenario stream (Scenario+0x218), copied at the scan's first draw.
    fn scenario_rng(&self) -> SimRng {
        (*self.rng).clone()
    }

    /// `HouseClass::Cost_Of` of `obj` for `owner`.
    fn cost_of(&self, owner: InternedId, obj: &ObjectType, rules: &RuleSet) -> i32 {
        cost_of(self.interner, self.houses, owner, obj, rules)
    }

    /// `owner` is `MultiplayPassive` (HouseType `+0x1A6`).
    fn house_is_passive(&self, owner: InternedId) -> bool {
        self.houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive())
    }

    /// Whether `scanner` may enter `building` as an occupier.
    fn can_dock_occupier_garrison(
        &self,
        scanner: &GameEntity,
        building: &GameEntity,
        building_status: crate::sim::entity_store::HotStatus,
        building_health: crate::sim::combat::Health,
        building_mission: crate::sim::mission::MissionCom,
        scanner_obj: &ObjectType,
        building_obj: &ObjectType,
        occupants: &crate::sim::passenger::BuildingOccupants,
        rules: &RuleSet,
    ) -> bool {
        crate::sim::passenger::can_dock_occupier_garrison(
            scanner,
            building,
            building_status,
            building_health,
            building_mission,
            scanner_obj,
            building_obj,
            occupants,
            rules,
            self.playfield_bounds,
            self.interner,
            self.type_tech_levels,
            self.alliances,
            self.houses,
            self.terrain,
        )
    }

    /// The scanner's house and the session rules its gates read.
    fn standing(&self, attacker: &AttackerSnapshot) -> ScannerStanding<'a> {
        let house = self.houses.get(&attacker.owner);
        let policy = self.session.rule_policy();
        let campaign_discovery = policy.uses_campaign_discovery();
        ScannerStanding {
            house,
            human: house.is_none_or(|house| house.is_controlled_by_human(policy)),
            player_disguise_rules: house
                .is_none_or(|house| house.uses_player_economy_or_combat_rules(policy)),
            bot_player_economy: house.is_some_and(|house| house.bot_uses_player_economy(policy)),
            requires_player_discovery: campaign_discovery
                && !self.session.execution_topology().is_lockstep(),
            respects_passive_houses: !campaign_discovery,
            team: (!attacker.category.is_structure())
                .then(|| self.teams.team_for_member(attacker.stable_id))
                .flatten()
                .map(|(_, is_base_defense)| is_base_defense),
        }
    }

    /// Scenario+0 bit `0x800`.
    fn harvester_immune(&self) -> bool {
        self.session.harvester_immune()
    }

    /// [`crate::sim::scenario_session::ScenarioSession::truce_harvester_types`].
    fn truce_harvester_types(&self, rules: &RuleSet, interner: &StringInterner) -> Vec<InternedId> {
        self.session.truce_harvester_types(rules, interner)
    }

    fn binary_frame(&self) -> u32 {
        self.session.binary_frame()
    }

    /// The scenario's map width and height.
    fn map_size(&self) -> (u16, u16) {
        (self.session.map_width(), self.session.map_height())
    }

    /// MapRect ([`map_rect`]).
    fn map_rect(&self) -> Option<[i32; 4]> {
        map_rect(self.playfield_bounds, self.playfield_size_height)
    }

    /// Size's `In_Bounds` diamond ([`map_size_diamond`]).
    fn size_diamond(&self) -> Option<(i32, i32)> {
        map_size_diamond(self.playfield_bounds, self.playfield_size_height)
    }

    /// [`super::can_fire_at_target`] on the live stores.
    #[allow(clippy::too_many_arguments)]
    fn can_fire_at_target(
        &self,
        rules: &RuleSet,
        interner: &StringInterner,
        attacker_id: u64,
        target: &super::TargetKind,
        terrain: &ResolvedTerrainGrid,
        alliances: Option<&HouseAlliances>,
        los: &super::line_of_fire::LineOfFireInputs<'_>,
    ) -> bool {
        let selection_world = crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
            houses: self.houses,
            bombs: self.bombs,
            occupancy: Some(self.occupancy),
        };
        crate::sim::combat::in_range::can_fire_at_target_with_world(
            self.entities,
            self.terrain_objects,
            self.overlays,
            self.session.binary_frame(),
            rules,
            interner,
            attacker_id,
            target,
            terrain,
            alliances,
            los,
            Some(&selection_world),
        )
    }

    fn display_layer_of(&self, id: u64) -> Option<crate::sim::world::display_layers::DisplayLayer> {
        self.display.layer_of(id)
    }

    /// The terrain objects in cell `(rx, ry)`.
    fn terrain_members_at(self, cell: (u16, u16)) -> impl Iterator<Item = u64> + 'a {
        self.terrain_objects.members_at(cell)
    }

    /// [`nearby_passable_cell`] on the live map.
    fn nearby_passable_cell(&self, seed: (i32, i32), args: NearbyArgs) -> Option<(u16, u16)> {
        nearby_passable_cell(
            self.playfield_bounds,
            self.playfield_size_height,
            self.occupancy,
            self.raw_occupation,
            self.entities,
            self.terrain_objects,
            self.zone_grid,
            self.path_grid,
            self.terrain,
            self.overlays,
            self.session.binary_frame(),
            seed,
            args,
        )
    }

    /// Fire checks use the same frozen inputs as target selection.
    pub(in crate::sim) fn fire_subject<'r>(
        &self,
        rules: &'r RuleSet,
        fog: Option<&'r FogState>,
        firer: &'r GameEntity,
        obj: &'r ObjectType,
        target: super::TargetKind,
        weapon_index: i32,
    ) -> super::fire_error_world::FireSubject<'r>
    where
        'a: 'r,
    {
        super::fire_error_world::FireSubject {
            occupancy: self.occupancy,
            entities: self.entities,
            spawn_managers: self.spawn_managers,
            bombs: self.bombs,
            voxel_anims: self.voxel_anims,
            interner: self.interner,
            terrain_objects: self.terrain_objects,
            session: self.session,
            alliances: self.alliances,
            active_wave_links: self.active_wave_links,
            houses: self.houses,
            terrain: self.terrain,
            overlays: self.overlays,
            power_states: self.power_states,
            rules,
            fog: fog.map(|v| v.fire_view(self.alliances)),
            firer,
            obj,
            target: Some(target),
            weapon_index,
        }
    }
}

/// What one scan changes as it walks: its answer memos, the Scenario stream
/// it draws from and what it reports. Candidates scored side by side
/// ([`flat_scores`]) each start from a copy, so each worker has its own.
#[derive(Clone, Default)]
struct ScanState {
    /// VERA-only: the scanner's half of the G2b probe's facts, read at the
    /// first probe. A scan changes nothing of the scanner.
    probe_firer: Option<super::fire_error_world::FirerPart>,
    /// VERA-only: the Scenario stream (Scenario+0x218) the scan draws from,
    /// copied from the world at its first draw and handed back through
    /// [`ThreatScanOutcome`] for the caller to commit. Only the computer's
    /// disguise detection draws. Keep the thousand-byte table out of
    /// every other scan and its answer as it moves through worker queues.
    scenario_rng: Option<Box<SimRng>>,
    /// VERA-only: the draws so far, so side-by-side scoring can tell which
    /// candidate drew ([`flat_scores`]).
    scenario_draws: u32,
    /// VERA-only: [`ThreatScanOutcome`]'s `met_idle_disguise`.
    met_idle_disguise: bool,
}

impl ScanContext<'_> {
    /// [`disguise_detection_roll`] on the Scenario stream (Scenario+0x218)
    /// for the scanner's house.
    fn computer_detects_disguise(&self, state: &mut ScanState) -> bool {
        let Some(world) = self.fire_world else {
            return false;
        };
        state.scenario_draws += 1;
        disguise_detection_roll(
            state
                .scenario_rng
                .get_or_insert_with(|| Box::new(world.scenario_rng())),
            self.standing.house,
            self.rules,
        )
    }

    fn alliances(&self) -> Option<&HouseAlliances> {
        self.los.alliances
    }

    /// Whether the scanner's house counts `candidate`'s house as an ally.
    #[inline]
    fn is_ally(&self, _state: &mut ScanState, candidate: &GameEntity) -> bool {
        self.is_ally_owner_direct(candidate.owner())
    }

    /// [`Self::is_ally`] for any object `owner` owns.
    #[inline]
    fn is_ally_owner(&self, _state: &mut ScanState, owner: InternedId) -> bool {
        self.is_ally_owner_direct(owner)
    }

    /// O(1) alliance lookup against the pre-resolved [`AskerAllies`] row.
    #[inline]
    fn is_ally_owner_direct(&self, owner: InternedId) -> bool {
        owner == self.attacker.owner
            || self
                .asker_allies
                .is_some_and(|allies| allies.is_allied(owner))
    }

    /// Whether `owner`'s house counts the scanner's as an ally, the question
    /// the threat score's B term asks.
    #[inline]
    fn allies_scanner(&self, _state: &mut ScanState, owner: InternedId) -> bool {
        is_ally_by_object(self.alliances(), self.interner, owner, self.attacker.owner)
    }

    /// Whether the cell walk stops at the first non-ally and offers it: a
    /// scanner that neither heals, nor is an engineer, nor attacks allies
    /// ([`Self::cell_walk_stops_at`], [`Self::offers`]).
    fn offers_first_non_ally(&self) -> bool {
        !self.healer && !self.engineer && !self.attacks_allies() && !self.psycho
    }

    /// The walks' house gates: `OnlyTargetHouseEnemy` (arg3) admits only the
    /// objects of the owner's current enemy, and none without one
    /// (`0x006F9D1C..0x006F9D3B`); mask `0x4000` (a healer's) admits only
    /// allied ones (`HouseClass::IsAlliedWith @ 0x004F9A50`,
    /// `0x006F9D3D..0x006F9D5A`).
    fn house_gates_admit(&self, state: &mut ScanState, candidate: &GameEntity) -> bool {
        self.house_gates_admit_owner(state, candidate.owner())
    }

    /// [`Self::house_gates_admit`] for any object `owner` owns.
    fn house_gates_admit_owner(&self, state: &mut ScanState, owner: InternedId) -> bool {
        if self.attacker.scan_mission.only_target_house_enemy()
            && self.standing.enemy() != Some(owner)
        {
            return false;
        }
        self.mask & 0x4000 == 0 || self.is_ally_owner(state, owner)
    }

    /// The controller's house asks about `candidate` (`0x006F7FF4`,
    /// `0x006F8AC7`).
    fn controller_allies(&self, candidate: &GameEntity) -> bool {
        self.controller_house.is_some_and(|house| {
            crate::sim::combat::combat_weapon::is_ally_by_object(
                self.alliances(),
                self.interner,
                house,
                candidate.owner(),
            )
        })
    }

    /// The walks pass an ally on for an `AttackFriendlies=` scanner
    /// (TechnoType `+0x6C0`), a berserk one or a controlled transport's
    /// passenger: the aircraft walks (`0x006F9B99..0x006F9BD2`,
    /// `0x006F91FB..0x006F9267`) and, with
    /// [`Self::scans_allies`], [`Self::offers`].
    fn attacks_allies(&self) -> bool {
        self.attacker_obj.attacks_friendlies() || self.berserk || self.controller_house.is_some()
    }

    /// A healer, or a computer house's engineer (`0x006F9C9B..0x006F9CE7`,
    /// `0x006F8B6E..0x006F8BBA`).
    fn scans_allies(&self) -> bool {
        self.healer || (self.engineer && !self.standing.human)
    }

    /// The Techno walk's ally skip (`0x006F9C92..0x006F9D0D`) and the cell
    /// walk's post-walk test (`0x006F8B5F..0x006F8BE0`): a non-ally, or an
    /// ally for a scanner that scans or attacks allies.
    fn offers(&self, state: &mut ScanState, candidate: &GameEntity) -> bool {
        self.offers_owner(state, candidate.owner())
    }

    /// [`Self::offers`] for any object `owner` owns.
    fn offers_owner(&self, state: &mut ScanState, owner: InternedId) -> bool {
        !self.is_ally_owner(state, owner) || self.scans_allies() || self.attacks_allies()
    }

    /// The selected weapon's warhead for a healer scan, when one is resolved
    /// for this scan. Multi-weapon scanners prefer the negative-damage slot.
    fn healing_warhead(&self) -> Option<&crate::rules::warhead_type::WarheadType> {
        if let Some((_, Some(selected))) = &self.fixed_weapon {
            return Some(selected.warhead);
        }
        let slots = self.slot_weapons.as_ref()?;
        let mut first = None;
        for (_, selected) in slots.iter().flatten() {
            let Some(selected) = selected.as_ref() else {
                continue;
            };
            if selected
                .weapon
                .damage
                .wrapping_add(selected.weapon.ambient_damage)
                < 0
            {
                return Some(selected.warhead);
            }
            first.get_or_insert(selected.warhead);
        }
        first
    }

    /// Phobos `HealthRatio_Wrapper` / `AresScheme::Prefix`: an active,
    /// damaged shield that this scan's healing warhead cannot penetrate makes
    /// a full-health candidate look damaged.
    fn healing_shield_blocks(&self, candidate: &GameEntity) -> bool {
        let Some(warhead) = self.healing_warhead() else {
            return false;
        };
        crate::sim::shield::shield_blocks_healing_target(self.rules, candidate, Some(warhead))
    }

    /// The cell walk's arms (`0x006F8A30..0x006F8B3C`): whether it stops at
    /// `candidate`, a Techno other than the scanner.
    fn cell_walk_stops_at(
        &self,
        state: &mut ScanState,
        candidate: &GameEntity,
        candidate_health: super::Health,
    ) -> bool {
        // Only the healer and engineer arms read the type.
        let obj = || self.interner.object_type(candidate.type_ref(), self.rules);
        // HealthRatio (`0x005F5C60`) against a Rules threshold.
        let ratio =
            |threshold| obj().map(|obj| candidate_health.compare_ratio(obj.strength, threshold));
        if self.healer {
            // `0x006F8A3F..0x006F8A6B`: a damaged ally (C0: below 1.0, or
            // unordered). A full-health ally with an unpenetrated, damaged
            // shield is damaged for a negative-damage weapon too.
            let raw_damaged = matches!(
                ratio(1.0),
                Some(MaskedX87Ordering::Less | MaskedX87Ordering::Unordered)
            );
            return (raw_damaged || self.healing_shield_blocks(candidate))
                && self.is_ally(state, candidate);
        }
        // `0x006F8A76..0x006F8AB2`: a non-ally, unless the scanner rides a
        // controlled transport; anything, for a berserk scanner.
        if (!self.is_ally(state, candidate) && self.controller_house.is_none())
            || self.attacker_obj.attacks_friendlies()
            || self.berserk
        {
            return true;
        }
        // `0x006F8AB8..0x006F8ACE`: what the transport's controller allies.
        if self.controller_allies(candidate) {
            return true;
        }
        //6F8AD0..6F8AE4 stops at the first Techno for Psycho Infantry,
        //even when the later6F8B5F..6F8BE0 offer rejects that ally. The
        //objects behind it are hidden; this is not global attacks_allies.
        if self.psycho {
            return true;
        }
        // `0x006F8AD0..0x006F8B3C`: an Area Guard (`+0xAC`) engineer stops at
        // a building at or below ConditionRed (`Rules+0x1708`, C0|C3) that
        // costs its owner something (BuildingType vt+0x84, `0x0045EDD0`).
        self.engineer
            && self.scanner_mission.current().known() == Some(MissionType::AreaGuard)
            && ratio(self.rules.general.condition_red)
                .is_some_and(|order| order != MaskedX87Ordering::Greater)
            && candidate.category().is_structure()
            && obj()
                .zip(self.fire_world)
                .is_some_and(|(obj, world)| world.cost_of(candidate.owner(), obj, self.rules) > 0)
    }

    /// G10, `0x006F7EA2..0x006F7FFB`: whether the ally arm refuses
    /// `candidate`.
    fn ally_arm_refuses(
        &self,
        state: &mut ScanState,
        candidate: &GameEntity,
        candidate_status: crate::sim::entity_store::HotStatus,
        candidate_health: super::Health,
        candidate_obj: &ObjectType,
        warhead: Option<&crate::rules::warhead_type::WarheadType>,
    ) -> bool {
        // `0x006F7EDA..0x006F7F1C`: an `AttackFriendlies=` scanner, an
        // `InfantryClass+0x6D8` infantryman,
        // a berserk one or a controlled transport's passenger skips its own house's
        // test; the passenger refuses what the controller's house allies
        // (`0x006F7FE9..0x006F7FFB`).
        if self.psycho || self.attacks_allies() {
            return self.controller_allies(candidate);
        }
        if !self.is_ally(state, candidate) {
            return false;
        }
        // `0x006F7F36..0x006F7F49`: only a healer or an engineer takes an
        // ally, and only a damaged one (`0x006F7F4F..0x006F7F67`: C3, equal or
        // unordered, refuses). Phobos `HealthRatio_Wrapper`: a full-health
        // ally with an active, unpenetrated, damaged shield is damaged.
        let order = candidate_health.compare_ratio(candidate_obj.strength, 1.0);
        let raw_refuses = matches!(
            order,
            MaskedX87Ordering::Equal | MaskedX87Ordering::Unordered
        );
        let shield_damaged = matches!(order, MaskedX87Ordering::Equal)
            && warhead.is_some_and(|warhead| {
                crate::sim::shield::shield_blocks_healing_target(
                    self.rules,
                    candidate,
                    Some(warhead),
                )
            });
        if (!self.healer && !self.engineer) || (raw_refuses && !shield_damaged) {
            return true;
        }
        if !self.attacker.category.is_unit() {
            return false;
        }
        if candidate.category().is_aircraft() {
            // `0x006F7F85..0x006F7FB7`: a vehicle takes an aircraft on the
            // ground (GetHeight, vt+0x1C8), and not on a building's cell (the
            // cell at its GetCoords, `0x00565730`; `0x0047C520` walks `+0xE4`).
            let candidate_on_bridge = candidate_status.on_bridge();
            let coords = object_get_coords(candidate, candidate_on_bridge, self.terrain);
            return crate::sim::movement::air_movement::current_fly_height(
                candidate,
                candidate_on_bridge,
                self.terrain,
            ) > 0
                || self
                    .cells
                    .first_building_on_layer(
                        lepton_to_cell(coords.x) as u16,
                        lepton_to_cell(coords.y) as u16,
                        MovementLayer::Ground,
                    )
                    .is_some();
        }
        // `0x006F7FC5..0x006F7FDD`: anything else answers vt+0x80. Ares 3.0
        // TechnoClass_CanAutoTargetObject_Heal (1004E490, hook 0x6F7FC5)
        // jumps past it to 0x006F7FDF, so a healing vehicle may take any
        // damaged ally.
        !self.rules.ares() && !vehicle_like(self, candidate, candidate_status, candidate_obj)
    }

    /// The candidate's owner is `MultiplayPassive` (HouseType `+0x1A6`).
    fn owner_is_passive(&self, candidate: &GameEntity) -> bool {
        self.fire_world
            .is_some_and(|world| world.house_is_passive(candidate.owner()))
    }

    /// The exception both passive-house gates share (`0x006F8292..0x006F835E`,
    /// `0x006F83B1..0x006F847D`): outside the campaign, a computer house's
    /// infantryman outside a base-defence team may take a building it would
    /// capture as an engineer (`NeedsEngineer=` `+0x1552`, another owner) or
    /// enter as an occupier (`Occupier=` `+0xEB4`, `0x00457CE0`).
    fn passive_building_exception(
        &self,
        candidate: &GameEntity,
        candidate_status: crate::sim::entity_store::HotStatus,
        candidate_obj: &ObjectType,
    ) -> bool {
        if self.standing.human
            || !self.standing.respects_passive_houses
            || !candidate.category().is_structure()
            || !self.attacker.category.is_infantry()
            || self.standing.team == Some(true)
        {
            return false;
        }
        let capture = candidate_obj.needs_engineer
            && self.attacker_obj.engineer
            && candidate.owner() != self.attacker.owner;
        capture
            || (self.attacker_obj.occupier
                // This exception is for entry. Without the matching mission conversion,
                // an attack-moving Conscript would fire on an empty farmhouse.
                && self.standing.house.is_none_or(|house| house.garrisons_attack_targets(self.rules))
                && self.fire_world.is_some_and(|world| {
                    let Some(scanner) = self.entities.get(self.attacker.stable_id) else {
                        return false;
                    };
                    let Some(candidate_hot) = self.entities.hot_of(candidate.stable_id()) else {
                        return false;
                    };
                    world.can_dock_occupier_garrison(
                        scanner,
                        candidate,
                        candidate_status,
                        candidate_hot.health(),
                        candidate_hot.mission(),
                        self.attacker_obj,
                        candidate_obj,
                        candidate.passenger_role().occupants(),
                        self.rules,
                    )
                }))
    }
}

/// What one walk passes `Evaluate_Candidate` besides the candidate: the
/// flags word (arg2), the zone (arg6) and the coordinate (arg7).
#[derive(Debug, Clone, Copy)]
struct WalkArgs {
    /// The flags word ([`threat_mask::flags_for`]), which the flat walk and
    /// the ring walk widen with `4` before their Techno/cell walks when the
    /// mask has `0x10` (`0x006F9C56..0x006F9C63`, `0x006F938B..0x006F9393`);
    /// the ring walk's air pre-pass adds `0x8002` (`0x006F91C2`).
    flags: u32,
    /// `[ESP+0x3C]` in `Greatest_Threat` — the scanner's own movement-zone
    /// component id, or `None` for native's `-1` "gate off".
    ///
    /// Native seeds the slot with `-1` (`OR EBP,0xffffffff @ 0x006F8DFF`,
    /// `MOV [ESP+0x3c],EBP @ 0x006F8E15`) and overwrites it at `0x006F8EC4`
    /// with `MapClass::GetZoneID(my cell, myType->MovementZone, 1)` when the
    /// mask has bit0 CLEAR (`TEST BL,0x1 ; JNZ 0x006F8EC8` at
    /// `0x006F8E48`) and `What_Am_I()` is neither `6` (Building) nor `2`
    /// (Aircraft) — the two classes with no movement zone (`CMP EAX,0x6 ; JZ`
    /// at `0x006F8E54`, `CMP EAX,0x2 ; JZ` at `0x006F8E60`).
    ///
    /// It reaches [`evaluate_candidate`] as `Evaluate_Candidate`'s **arg6**
    /// only on the mask-0 flat walk (`PUSH ECX @ 0x006F9D69`); every ring-walk
    /// callsite fills the same slot with the literal `-1`
    /// (`PUSH -0x1 @ 0x006F92A3`, `@ 0x006F9C21`), so the gate is a property of
    /// the flat walk, not of the shared candidate ladder.
    zone: Option<u32>,
    /// `Evaluate_Candidate`'s **arg7**, the coordinate
    /// `Calculate_Threat_Score` measures its distance term from — and, through
    /// the sentinel test at `0x0070CFA0`-`0x0070CFBC`, the term's SCALE.
    ///
    /// Like [`Self::zone`] this is a property of the walk and not of
    /// the shared candidate ladder, and the two walks disagree in the same
    /// direction: the flat walk forwards `Greatest_Threat`'s own arg2
    /// (`PUSH EBP @ 0x006F9D64`, loaded `MOV EBP,[ESP+0x74] @ 0x006F9C76`),
    /// which for `Mission_Hunt` is a copy of the hunter's Coords, while the
    /// ring walk and the aircraft pre-walk push the `NullCoord` sentinel
    /// (`PUSH 0xb0ea90` at `0x006F929A` and `0x006F9C18`).
    reference: ThreatReference,
}

/// The scanner's house and team, as `Greatest_Threat`'s gates read them.
#[derive(Debug, Clone, Copy)]
struct ScannerStanding<'a> {
    /// The owner (`+0x21C`); `None` without a world.
    house: Option<&'a crate::sim::house_state::HouseState>,
    /// `HouseClass::IsControlledByHuman @ 0x0050B730` of the owner.
    human: bool,
    /// Whose units use the player's disguise detection, including Brutal VERA
    /// and bot seats on player economy rules.
    player_disguise_rules: bool,
    /// Whether a bot seat's house takes the player's `[Normal]` combat row.
    bot_player_economy: bool,
    /// The local player's discovery bytes may filter acquisition.
    requires_player_discovery: bool,
    /// Native passive-owner restrictions and their building exception.
    respects_passive_houses: bool,
    /// A Foot in a team (`+0x14 & 4`, `FootClass+0x5D4`), and whether its
    /// TeamType is `IsBaseDefense=` (`+0xF6`).
    team: Option<bool>,
}

impl<'a> ScannerStanding<'a> {
    /// With no world (unit tests of the walk and the score) the scanner is a
    /// human player's outside any team, the case those fixtures describe.
    fn resolve(world: Option<ScanWorld<'a>>, attacker: &AttackerSnapshot) -> Self {
        let Some(world) = world else {
            return Self {
                house: None,
                human: true,
                player_disguise_rules: true,
                bot_player_economy: false,
                requires_player_discovery: false,
                respects_passive_houses: true,
                team: None,
            };
        };
        world.standing(attacker)
    }

    /// The owner's current enemy (`House+0x5600`).
    fn enemy(&self) -> Option<InternedId> {
        self.house.and_then(|house| house.enemy_house())
    }
}

/// `0x006F851C..0x006F854B`: a computer attacker sees through a blinking
/// disguise when `RandomRanged(0, 99)` is at most its house's
/// `[General] DisabledDisguiseDetectionPercent=` entry (Rules+0xE10) for its
/// difficulty (`+0x184`).
fn disguise_detection_roll(
    rng: &mut SimRng,
    house: Option<&crate::sim::house_state::HouseState>,
    rules: &RuleSet,
) -> bool {
    let roll = rng.next_range_i32_inclusive(0, 99);
    // VERA improvement: VERA AI's own chance (docs/en/vera-ai.md).
    roll <= house.map_or(0, |house| {
        house.difficulty_value(house.ai_rules(rules).disabled_disguise_detection_percent())
    })
}

/// Result of the concrete Greatest_Threat dispatch. World callers use the
/// entry fact to apply Foot4D9955's latch write without clearing it when an
/// Infantry class gate returned before reaching Foot4D9920.
#[derive(Debug, Clone, Default)]
pub(crate) struct ThreatScanOutcome {
    /// An object, or a wall cell from the ring walk's fallback.
    target: Option<super::TargetKind>,
    foot_wrapper_entered: bool,
    collected: Option<Vec<DistributedFireCandidate>>,
    /// The Scenario stream after the scan's draws, `None` when it drew
    /// nothing ([`ScanContext::computer_detects_disguise`]).
    scenario_rng: Option<Box<SimRng>>,
    /// VERA-only: the scan refused a disguised candidate only because it was
    /// not blinking. A later blink could trigger a roll or direct acquisition
    /// (`techno_ai::scan_batch`).
    met_idle_disguise: bool,
}

impl ThreatScanOutcome {
    pub(crate) fn take_collected(&mut self) -> Option<Vec<DistributedFireCandidate>> {
        self.collected.take()
    }

    /// Apply a disguise roll only when the caller accepts the scan.
    pub(crate) fn commit_scenario_rng(&mut self, stream: &mut SimRng) {
        if let Some(after) = self.scenario_rng.take() {
            *stream = *after;
        }
    }

    /// The scan drew from the Scenario stream.
    pub(crate) const fn drew_scenario_rng(&self) -> bool {
        self.scenario_rng.is_some()
    }

    /// See [`Self::met_idle_disguise`]'s field.
    pub(crate) const fn met_idle_disguise(&self) -> bool {
        self.met_idle_disguise
    }

    pub(crate) const fn target(&self) -> Option<super::TargetKind> {
        self.target
    }

    /// The pick when it is an object, as every pick but a wall cell is.
    pub(crate) const fn object(&self) -> Option<u64> {
        match self.target {
            Some(target) => target.object_id(),
            None => None,
        }
    }

    pub(crate) const fn foot_wrapper_entered(&self) -> bool {
        self.foot_wrapper_entered
    }
}

/// `TechnoClass::Greatest_Threat @ 0x006F8DF0` — the scan a passive object runs
/// to choose a target. Returns its winner and whether Foot was reached.
///
/// `scan_coord` is the scan's arg2. `None` stands for the scanner's own
/// GetCoords (vt+0x48), which `TechnoClass::AI_Update`'s passive scan passes
/// (`0x006FA6D4`); Mission_Hunt and the direct team and aircraft callers pass
/// the Location, the same point for the Foot and Aircraft scanners they serve.
///
/// ## Two topologies, selected by the caller's threat mask
///
/// The mask is `Greatest_Threat`'s own second argument, a literal at every
/// callsite (see [`super::threat_range::ScanMission`]), and the first thing the
/// body does with it is
/// `MOV AL,[ESP+0x70] ; TEST AL,0x3 ; JZ 0x006F9B6E` at `0x006F8FDC`-
/// `0x006F8FE2`. With bit0 or bit1 set the function runs the radius block, the
/// airborne pre-pass (`0x006F91A7`) and the expanding-ring cell walk. With
/// **neither** set — Hunt's mask 0 (`FootClass::Mission_Hunt @ 0x004D5373`)
/// or a team's quarry mask (`0x006ED15E`) — the jump lands past all three, and
/// the scan that actually runs is the flat walk over the global object array;
/// see [`global_list_scan`].
///
/// Modelling that as a wider *radius* would be wrong twice over: the ring walk
/// does not enumerate every object (one candidate per cell, and it stops at the
/// `radius/4` and `radius/2` bands), and mask 0 does not reach the ring walk at
/// all.
///
/// ## The mask is a callsite literal that two overrides may still rewrite
///
/// Every callsite pushes a constant, but a `FootClass` dispatch does not land
/// here directly — it lands in the per-class `+0x3C4` overrides first, and both
/// of them can change what arrives:
///
/// - `UnitClass::Greatest_Threat @ 0x00743190` ORs the attacker's own
///   projectile class bits into the mask (`FUN_00772A90`, AA → `4`,
///   AG → `0xB8`) whenever `mask & 0x1B978 == 0`, which mask 0 satisfies. The
///   topology is untouched — neither `4` nor `0xB8` carries `TEST AL,0x3` — but
///   the derived flags word `[ESP+0x14]` that becomes `Evaluate_Candidate`'s
///   arg2 does change, and an AA-capable hunter additionally runs the aircraft
///   list pre-walk at `0x006F9B7E`. See the class-bit residual in this module's
///   header; it now reaches the flat walk too.
/// - `FootClass::Greatest_Threat @ 0x004D9920` rewrites the mask to
///   `(mask & ~2) | 1` — mask 0 becomes mask 1, so the RING walk runs — while
///   `FootClass+0x688` is set, and clears that byte at `0x004D9955` only when
///   the coerced scan **returned 0** (`TEST EAX,EAX ; JNZ 0x004D995B` at
///   `0x004D9951` jumps past the store otherwise).
///
/// The Foot override changes the mask before the range, zone and topology
/// decisions. World dispatch applies its empty-result latch write only when
/// the concrete class reached Foot. Drive/Ship stopped-target tails and
/// Team6EC3A0 write the same private, persisted byte; Rescue clears it before
/// its direct scan. Hover5164D0 still requires its native path/arrival
/// continuation; the generic Hover finalizer cannot substitute for it.
/// 69B170 writes Session+688, not Foot state.
///
/// `zone_grid` supplies `MapClass`'s per-movement-zone connectivity for the
/// flat walk's gate ([`WalkArgs::zone`]) and the ring walk's per-cell gate
/// ([`scan_cell_for_target`]).
pub(crate) fn greatest_threat(
    entities: &EntityStore,
    occupancy: &OccupancyGrid,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker: &AttackerSnapshot,
    attacker_obj: &ObjectType,
    fog: Option<&FogState>,
    terrain: Option<&ResolvedTerrainGrid>,
    require_playfield_membership: bool,
    zone_grid: Option<&ZoneGrid>,
    los: crate::sim::combat::line_of_fire::LineOfFireInputs<'_>,
    fire_world: Option<ScanWorld<'_>>,
    scan_coord: Option<[i32; 3]>,
    threat_gate: Option<ThreatGateContext<'_>>,
) -> ThreatScanOutcome {
    // The scan runs on a live scanner: its one caller,
    // `combat_targeting::greatest_threat_for_entity`, resolves it first.
    let Some((scanner_slot, scanner)) = entities.get_in_hot_slot(attacker.stable_id) else {
        return ThreatScanOutcome::default();
    };
    // VERA: a Wasm module's `DisableTargeting` (`ext_state::modifiers`).
    if scanner.module_targeting_disabled() {
        return ThreatScanOutcome::default();
    }
    let scanner_status = entities.status_at(scanner_slot);
    let scanner_mission = entities.mission_at(scanner_slot);
    let scanner_coords = object_get_coords(scanner, scanner_status.on_bridge(), terrain);
    let scan_coord = scan_coord.unwrap_or([scanner_coords.x, scanner_coords.y, scanner_coords.z]);
    let facts = attacker_facts_with_gattling_stage(
        scanner,
        scanner_mission,
        attacker_obj,
        entities.gattling_at(scanner_slot).stage(),
    );
    let standing = ScannerStanding::resolve(fire_world, attacker);
    // Resolve slots 0 and 1 once for this scanner so healer check, mask
    // override, fixed-weapon check, web-duration check, armed check, and
    // suppression check reuse them without repeating `get_weapon`.
    let slot0 = get_weapon_against(scanner, attacker_obj, 0, entities, rules, interner, None);
    let slot1 = get_weapon_against(scanner, attacker_obj, 1, entities, rules, interner, None);
    let scanner_weapon_at = |index: i32| -> Option<&WeaponType> {
        match index {
            0 => slot0,
            1 => slot1,
            _ => get_weapon_against(
                scanner,
                attacker_obj,
                index,
                entities,
                rules,
                interner,
                None,
            ),
        }
    };
    let healer = super::fire_error::weapon_damage_value(
        rules.phobos(),
        scanner.category() == crate::map::entities::EntityCategory::Unit,
        scanner.building_upgrades().count() > 0,
        scanner.category() == crate::map::entities::EntityCategory::Structure
            && attacker_obj.occupants_fire(),
        attacker_obj.turret_count,
        attacker_obj.is_gattling,
        attacker_obj.multi_weapon,
        attacker_obj.gunner,
        attacker_obj.weapon_count,
        facts.current_weapon_number,
        |slot| {
            scanner_weapon_at(slot).map(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage))
        },
    ) < 0;
    let controller_house = if scanner.has_attachments() {
        controlled_transport_house(entities, rules, interner, scanner)
    } else {
        None
    };
    let lost_building = || {
        let building = standing.house?.lost_building()?;
        let from = scanner_coords;
        let (building_entity, building_status) = entities.get_with_status(building)?;
        let to = object_get_coords(building_entity, building_status.on_bridge(), terrain);
        let distance = crate::util::native_x87::distance_3d_leptons(
            [from.x, from.z, from.y],
            [to.x, to.z, to.y],
        );
        (distance < 0xF00).then_some(building)
    };
    let (mask, foot_wrapper_entered) = match scanner_mask(
        rules,
        attacker,
        attacker_obj,
        facts,
        scanner_weapon_at,
        standing.human,
        healer,
        scanner,
        entities,
        interner,
        lost_building,
    ) {
        ControlFlow::Continue(scan) => scan,
        // An override returned before Foot `0x004D9920`.
        ControlFlow::Break(target) => {
            return ThreatScanOutcome {
                target: target.map(super::TargetKind::Entity),
                foot_wrapper_entered: false,
                collected: None,
                scenario_rng: None,
                met_idle_disguise: false,
            };
        }
    };
    // Ares FootClass_SelectAutoTarget_Cloaked (Ares.dll 100491E0, hook
    // 0x4D9920, Foot's own entry): a human player's Foot on Guard whose type
    // has `CanPassiveAquire.Guard=no`, or `CanPassiveAquire.Cloak=no` while
    // it can cloak (IsCloakable vt+0x288, or the rank's CLOAK ability),
    // returns no target before the latch and the scan.
    if rules.ares()
        && foot_wrapper_entered
        && standing.human
        && scanner_mission.effective().known() == Some(crate::sim::mission::MissionType::Guard)
    {
        let combat = attacker_obj.techno_combat().combat();
        let blocked = !combat.can_passive_acquire_guard()
            || (!combat.can_passive_acquire_cloak()
                && (crate::sim::world::techno_ai_cloak::ares_foot_is_cloakable(
                    scanner,
                    attacker_obj,
                    rules.ares(),
                )
                .unwrap_or(false)
                    || crate::sim::combat::veterancy::has_weapon_ability(
                        scanner.veterancy.rank_kind(),
                        attacker_obj,
                        crate::rules::object_type::Ability::Cloak,
                    )));
        if blocked {
            return ThreatScanOutcome {
                target: None,
                foot_wrapper_entered: false,
                collected: None,
                scenario_rng: None,
                met_idle_disguise: false,
            };
        }
    }
    let result = |target: Option<u64>, collected, state: ScanState| ThreatScanOutcome {
        target: target.map(super::TargetKind::Entity),
        foot_wrapper_entered,
        collected,
        scenario_rng: state.scenario_rng,
        met_idle_disguise: state.met_idle_disguise,
    };
    // Base GreatestThreat6F8F80..6F8FA5 clears these two lists, retaining
    // history. Class returns before the base must preserve the prior lists.
    let mut collected = attacker_obj.distributed_fire.then(Vec::new);
    // Only a radius path without GuardRange needs the live range readers:
    // Threat_Range707ED0 or the zero-radius walk bound6F90DE. Mask0 and a
    // retained GuardRange bypass them. AreaGuardRange=0 is an explicit zero
    // for an Area Guard scanner and takes the same guard-weapon fallback.
    // `guard_weapon_range` owns the fallback's shape (the original's wider of
    // slots 0 and 1, or Phobos' current turret); do not duplicate that or
    // GetWeaponRange's rank/cargo logic here.
    let current_mission = scanner_mission.current().known();
    // An AA patrol fires without giving chase. A large GuardRange must
    // not let an unreachable aircraft outrank one the missile can hit.
    let air_guard = attacker.scan_mission == ScanMission::AirGuard;
    let weapon_range = if air_guard
        || (mask & 3 != 0
            && crate::sim::combat::threat_range::guard_range_leptons(
                attacker_obj,
                current_mission == Some(MissionType::AreaGuard),
            ) == 0)
    {
        crate::sim::combat::threat_range::guard_weapon_range(
            scanner,
            attacker_obj,
            entities,
            rules,
            interner,
        )
    } else {
        0
    };
    // Phobos' attack and move actions ask the team leader for
    // `GetGuardRange(1)` once per scan, for the AreaThreats target type; the
    // answer does not depend on the candidate, so it is resolved here rather
    // than in the candidate loop.
    let area_threat_range = if matches!(
        attacker.scan_mission,
        ScanMission::PhobosAttack { .. } | ScanMission::PhobosMove { .. }
    ) {
        crate::sim::combat::threat_range::object_threat_range(
            entities,
            interner,
            scanner.stable_id(),
            rules,
        )
    } else {
        0
    };
    // `0x006F9024..0x006F903E`: a healer on mission Guard (`+0xAC == 5`).
    let range = if air_guard {
        ScanRange::CanFireAt
    } else {
        scan_range(attacker_obj, mask, weapon_range, healer, current_mission)
    };
    let flags = threat_mask::flags_for(mask);

    // `TEST AL,0x3 ; JZ 0x006F9B6E @ 0x006F8FE0`: a mask without bit 0 or 1
    // takes the flat walk; every other mask walks the rings.
    let flat = mask & 3 == 0;
    // `MOV [ESP+0x3c],EAX @ 0x006F8EC4`, guarded by `TEST BL,0x1 ; JNZ` at
    // `0x006F8E48` and the two `What_Am_I()` skips at `0x006F8E54` /
    // `0x006F8E60`. The flat walk hands it to `Evaluate_Candidate` (G12), the
    // ring walk to `Scan_Cell_For_Target` (`PUSH ECX @ 0x006F9427`), so an Area
    // Guard ring scan (mask 2) skips cells outside the scanner's zone.
    let scanner_zone = if mask & 1 == 0
        && !matches!(
            attacker.category,
            EntityCategory::Structure | EntityCategory::Aircraft
        ) {
        zone_grid
            .zip(terrain)
            .and_then(|(zones, terrain)| {
                zones.get_zone_id_native(
                    terrain,
                    (attacker.pos_rx, attacker.pos_ry),
                    attacker_obj.movement_zone,
                    // `PUSH 0x1 @ 0x006F8E73` — the scanner's own cell is always
                    // asked with bridge resolution on, whatever layer it stands on.
                    true,
                )
            })
            // Both consumers skip the gate for DWORD -1 (`CMP EBP,-0x1 ; JZ` at
            // `0x006F7E36` and `0x006F898F`): a scanner on a structural cell
            // with no matching high bridge record scans unfiltered.
            .filter(|&zone| zone != u32::MAX)
    } else {
        None
    };

    let harvester_immune = fire_world.is_some_and(|world| world.harvester_immune());
    let no_harvester_auto_attack =
        fire_world.is_some_and(|world| world.session.no_harvester_auto_attack());
    let fixed_weapon =
        fixed_weapon_index_with_slots(rules, attacker_obj, &facts, true, slot0, slot1).map(
            |index| {
                let selected = match index {
                    0 | 1 if !scanner.category().is_structure() => {
                        scanner_weapon_at(index)
                            .and_then(|w| selected_weapon_from_type(rules, index, w))
                    }
                    _ => resolve_weapon_index_against(
                        rules,
                        scanner,
                        attacker_obj,
                        index,
                        entities,
                        interner,
                        None,
                    ),
                };
                (index, selected)
            },
        );
    let slot_weapons = fixed_weapon.is_none().then(|| {
        std::array::from_fn(|slot| {
            let index = slot as i32;
            if !scanner.category().is_structure() {
                let weapon = scanner_weapon_at(index)?;
                let selected = selected_weapon_from_type(rules, index, weapon);
                return Some((Some(weapon), selected));
            }
            let record = weapon_record_against(
                scanner,
                attacker_obj,
                index,
                entities,
                rules,
                interner,
                None,
            )?;
            let weapon = record.weapon(rules);
            let selected = selected_weapon(rules, index, record);
            Some((weapon, selected))
        })
    });
    let scanner_current_weapon = if attacker_obj.turret_count > 0 {
        scanner_weapon_at(facts.current_weapon_number)
    } else {
        slot0
    };
    let scanner_armed = facts.is_occupied_building || scanner_current_weapon.is_some();
    let scanner_supress = rules.combat_damage.fire_supress / 256 > 1
        && scanner_current_weapon.is_some_and(|weapon| weapon.supress);
    let scanner_web_duration = [1i32, 0i32]
        .into_iter()
        .filter_map(|index| {
            if let Some((fixed_idx, Some(sel))) = &fixed_weapon
                && *fixed_idx == index
            {
                return Some(sel.warhead);
            }
            if let Some(slots) = &slot_weapons
                && let Some((_, Some(sel))) = &slots[index as usize]
            {
                return Some(sel.warhead);
            }
            scanner_weapon_at(index).and_then(|weapon| rules.weapon_warhead(weapon))
        })
        .find_map(|warhead| warhead.webby())
        .map(|web| web.duration);
    let scanner_world_coord = if scanner.category().is_structure() {
        position_world_coord(&scanner.position)
    } else {
        scanner_coords
    };
    let scanner_cell_real = terrain.is_some_and(|grid| {
        NativeCellQuery::canonical(grid)
            .find_world(scanner_world_coord.x, scanner_world_coord.y)
            .is_some()
    });
    let asker_allies = los
        .alliances
        .map(|alliances| alliances.asker_allies(interner, attacker.owner));
    let threat_gate = threat_gate.or_else(|| {
        fire_world.map(|world| ThreatGateContext {
            frame: world.binary_frame() as i32,
            alliances: world.alliances,
        })
    });
    let frame = threat_gate.map_or(0, |gate| gate.frame);
    let scanner_as_target_base = scanner_threat_target_facts(
        entities,
        scanner,
        scanner_status,
        attacker_obj,
        terrain,
        frame,
        rules,
        interner,
    );
    let ctx = ScanContext {
        entities,
        scanner,
        scanner_slot,
        scanner_status,
        scanner_mission,
        scanner_coords,
        scanner_world_coord,
        scanner_cell_real,
        asker_allies,
        scanner_as_target_base,
        scanner_armed,
        scanner_supress,
        no_harvester_auto_attack,
        los,
        rules,
        interner,
        attacker,
        attacker_obj,
        fog,
        terrain,
        require_playfield_membership,
        range,
        coefficients: ThreatCoefficients::resolve(
            rules,
            attacker_obj,
            HOUSE_SELECTS_OWN_COEFFICIENTS,
        ),
        zone_grid,
        mask,
        scan_coord,
        standing,
        cells: occupancy,
        healer,
        engineer: attacker.category.is_infantry() && attacker_obj.engineer,
        berserk: entities.berserk_is_active_at(scanner_slot),
        psycho: attacker.category.is_infantry()
            && scanner
                .infantry
                .as_ref()
                .is_some_and(|state| state.is_psycho()),
        controller_house,
        fire_world,
        threat_gate,
        scanner_facts: facts,
        fixed_weapon,
        slot_weapons,
        harvester_immune,
        harvester_unit_ids: if harvester_immune {
            fire_world.map_or_else(Vec::new, |world| {
                world.truce_harvester_types(rules, interner)
            })
        } else {
            Vec::new()
        },
        frame,
        scanner_web_duration,
        area_threat_range,
    };
    let mut state = ScanState::default();

    // Phobos replaces the whole native mask scan for its attack actions. Its
    // action argument is a Target Type (1–37), not a mask, so the native
    // radius, class bits and topology do not apply: `Mission_Attack` walks
    // `TechnoClass::Array` from end to end.
    if matches!(attacker.scan_mission, ScanMission::PhobosAttack { .. }) {
        let target = phobos_greatest_threat(&ctx, &mut state, scanner_zone);
        return result(target, collected, state);
    }
    if matches!(attacker.scan_mission, ScanMission::PhobosMove { .. }) {
        let target = phobos_move_greatest_threat(&ctx, &mut state);
        return result(target, collected, state);
    }

    if flat {
        let target = global_list_scan(&ctx, &mut state, flags, scanner_zone);
        return result(target, collected, state);
    }

    let radius = scan_radius_cells(
        scanner,
        attacker_obj,
        rules,
        range,
        weapon_range,
        entities,
        interner,
    );
    if radius <= 0 {
        // `for (r = 0; r < radius; r++)` never executes.
        return result(None, collected, state);
    }

    //6F9148..6F9179: arg2 is converted with signed /256 then packed to
    // CellStruct, independently of the scanner's own movement-zone query.
    let cx = i32::from((scan_coord[0] / 256) as i16);
    let cy = i32::from((scan_coord[1] / 256) as i16);
    // `AND EBX,0x4 @ 0x006F8F3A` gates the whole airborne pre-pass
    // (`TEST EBX,EBX @ 0x006F91A7`).
    let scan_air = mask & 4 != 0;
    let mut best: Option<u64> = None;
    // `local_50 = -1` — the keep test is strictly greater, so a score of 0 (the
    // lowest an accepted candidate can carry, and itself a rejection) can never
    // displace nothing. A Phobos farther attack keeps the least instead.
    let order = attacker.scan_mission.threat_order();
    let mut best_score: f64 = initial_best_score();
    let mut walk = WalkArgs {
        flags,
        // `PUSH -0x1 @ 0x006F92A3`: the ring callsites pass no zone.
        zone: None,
        // `PUSH 0xb0ea90 @ 0x006F929A`.
        reference: ThreatReference::NullCoord,
    };

    // Airborne prepass: the mask's AA bit gates the entire pass
    // (6F8F3A -> 6F91A7), independently of target weapon selection.
    // Actual AirTracker registration alone does not grant eligibility:
    // 6F9251 requires Object+74, then6F9261 rejects live +78 Ground(2).
    // cell_list_layer_for_entity answers Some exactly when that layer query
    // is Ground, Ground and Bridge lists alike: a Jumpjet still tracked below
    // two levels, taking off or descending (Jumpjet54B8D0), is skipped
    // although its path layer stays Air. Touchdown untracks it (54C9DC).
    // Never rewrite stored Cell lists or AirTracker membership from this gate.
    //
    // One shared retained-bucket query serves this scanner and area damage.
    //6F91C8's Map5657A0 returns a real alias or the live Dummy. The shared
    // query owns CellGetCoords486840 ->413A30 conversion for both consumers.
    let air_center =
        scan_air.then(|| crate::sim::cell_rect::get_cellclass_fallback(terrain, cx, cy));
    // `OR EBX,0x8002 @ 0x006F91C2`: airborne infantry and units pass the
    // class gate whatever the mask.
    let air_walk = WalkArgs {
        flags: flags | 0x8002,
        ..walk
    };
    let air_extent = terrain
        .map(|terrain| (terrain.width(), terrain.height()))
        .or_else(|| fire_world.map(|world| world.map_size()));
    let airborne = air_center
        .as_ref()
        .zip(air_extent)
        .map(|(center, extent)| {
            entities.airborne_in_query_order(center, radius, extent, rules.phobos())
        })
        .into_iter()
        .flatten();
    for candidate_id in airborne {
        if candidate_id == attacker.stable_id {
            continue;
        }
        let Some((candidate_slot, candidate)) = entities.get_in_hot_slot(candidate_id) else {
            continue;
        };
        let candidate_status = entities.status_at(candidate_slot);
        //6F91FB..6F9267: tracker membership does not bypass live layer/gates.
        if (ctx.is_ally(&mut state, candidate) && !ctx.attacks_allies())
            || !ctx.house_gates_admit(&mut state, candidate)
            || !candidate_status.cell_marked()
            || crate::sim::occupancy::cell_list_layer_for_entity(
                candidate,
                candidate_status,
                terrain,
            )
            .is_some()
        {
            continue;
        }
        let Some(score) =
            evaluate_candidate(&ctx, &mut state, air_walk, candidate, Some(candidate_slot))
        else {
            continue;
        };
        //6F92B9..6F9363 append every accepted score before the best keep.
        if let Some(entries) = &mut collected {
            entries.push(DistributedFireCandidate {
                target: Some(super::TargetKind::Entity(candidate_id)),
                // Phobos' threat value is a `double`; the fire queue keeps
                // native's integer score field, as the prior integer path did.
                score: score as i32,
            });
        }
        if keeps_score(order, score, best_score) {
            best_score = score;
            best = Some(candidate_id);
        }
    }

    // `0x006F938B..0x006F9393`, then `XOR EAX,5 ; JZ 0x006F9DA1`: an AA-only
    // mask (a Guard scanner whose weapons are AA-only) walks no rings.
    if mask & 0x10 != 0 {
        walk.flags |= 4;
    }
    if mask == 5 {
        return result(best, collected, state);
    }

    // `[ESP+0x30]`/`[ESP+0x34]` (`0x006F93A1..0x006F93B3`): the best wall
    // cell's score starts at 0, so a wall must score above it.
    let mut wall: Option<((i16, i16), i32)> = None;
    // Map568300 rejects every cell past MapRect. Keep the authored radius
    // for the native early returns below and visit all in-bounds rings in order.
    let rings = radius.min(
        fire_world
            .and_then(|world| world.map_rect())
            .map_or(i32::from(MAX_CELL_SIDE), |rect| {
                square_rings_covering_rect((cx, cy), rect)
            }),
    );
    let size_diamond = fire_world.and_then(|world| world.size_diamond());
    let can_destroy_walls = order == super::ThreatOrder::Greatest
        && ctx
            .standing
            .house
            .filter(|_| !ctx.standing.human && !ctx.standing.bot_player_economy)
            .is_some_and(|house| {
                ctx.rules.general.difficulty_rows[house.difficulty().table_index()].destroy_walls
            })
        && ctx
            .los
            .overlay_grid
            .zip(ctx.los.overlay_registry)
            .is_some_and(|(grid, registry)| grid.has_any_wall(registry))
        && ctx.fire_world.is_some()
        && ctx.terrain.is_some();
    let interior_cells = ctx.terrain.and_then(ResolvedTerrainGrid::interior_cells);
    let dense_filled = if !can_destroy_walls {
        ctx.cells.dense_filled()
    } else {
        None
    };
    // Only occupancy and ownership feed the strips. With high bridges
    // a zone test can follow a broken span off the map and stamp the
    // shared dummy. Keep those tests even for friendly occupants.
    let target_edges = if dense_filled.is_some()
        && ctx.offers_first_non_ally()
        && (scanner_zone.is_none()
            || ctx
                .zone_grid
                .is_none_or(|zones| zones.bridge_records().is_empty()))
    {
        let no_other_allies = ctx.asker_allies.is_none();
        ctx.cells
            .target_edges(ctx.entities, ctx.attacker.owner, no_other_allies, |owner| {
                ctx.is_ally_owner_direct(owner)
            })
    } else {
        None
    };
    // Dense cells have no fallback-cell effects. Certify the whole
    // square once before skipping even its centre. Outside it, each
    // lookup keeps its packed coordinates, including aliases and misses.
    let square = |r: i32| {
        let (side, shift, filled) = dense_filled?;
        if r < 0 || cx < r || cy < r || ((cx + r) as usize | (cy + r) as usize) >= side {
            return None;
        }
        let xs = [(cx - r) as u16, (cx + r) as u16];
        let ys = [(cy - r) as u16, (cy + r) as u16];
        interior_cells?
            .rect_all_allocated(xs[0], ys[0], xs[1], ys[1])
            .then_some((shift, filled, xs, ys))
    };
    if rings > 0
        && let Some(edges) = target_edges
        && let Some((shift, _, xs, ys)) = square(rings - 1)
        && !edges.may_offer(shift, xs, ys)
    {
        return result(best, collected, state);
    }
    // Phobos `DisableOveroptimizationInTargeting` (`Hooks.Targeting.cpp:88`,
    // hook `0x006F9AF4`, length 6) replaces `cdq; and edx,3; add eax,edx` — the
    // divide-by-four's sign handling — with a jump to `0x006F9B1B`. Both band
    // compares are past that target, so the walk visits every ring up to its
    // bound. Phobos notes the optimization rarely pays (most calls find no
    // target at all) but changes play: a unit takes the near threat over a
    // worse-placed distant one.
    let early_return =
        !(ctx.rules.phobos() && ctx.rules.general.disable_overoptimization_in_targeting);
    for ring in 0..rings {
        let mut visit = |coord: (i16, i16), dense: Option<(u8, bool)>| {
            if let Some((width, height)) = size_diamond
                && !crate::map::playfield::size_diamond_contains(width, height, coord)
            {
                return;
            }
            let candidate = if let Some((shift, single_non_ally)) = dense {
                let (x, y) = (coord.0 as u16, coord.1 as u16);
                let slot = (usize::from(x) << shift) | usize::from(y);
                ctx.cells.get_dense_slot(slot).and_then(|occ| {
                    scan_occupied_cell_for_target(
                        &ctx,
                        &mut state,
                        x,
                        y,
                        (x, y),
                        occ,
                        scanner_zone,
                        single_non_ally,
                    )
                })
            } else {
                scan_cell_for_target(&ctx, &mut state, coord, scanner_zone, interior_cells)
            };
            if let Some((hint, id)) = candidate
                && let Some((slot, entity)) = entities.get_with_slot_hint(hint, id)
                && let Some(score) = evaluate_candidate(&ctx, &mut state, walk, entity, Some(slot))
                    .filter(|_| ctx.house_gates_admit(&mut state, entity))
            {
                if let Some(entries) = &mut collected {
                    entries.push(DistributedFireCandidate {
                        target: Some(super::TargetKind::Entity(id)),
                        score: score as i32,
                    });
                }
                if keeps_score(order, score, best_score) {
                    best_score = score;
                    best = Some(id);
                }
            }
            if can_destroy_walls && best.is_none() {
                let score = wall_threat_score(&ctx, &mut state, coord);
                if score > wall.map_or(0, |(_, best)| best) {
                    wall = Some((coord, score));
                }
            }
        };
        if let Some((shift, filled, xs, ys)) = square(ring) {
            if let Some(edges) = target_edges {
                edges.ring(shift, xs, ys, |x, y, single| {
                    visit((x as i16, y as i16), Some((shift, single)))
                });
            } else {
                for (x, y) in square_ring_cells((cx, cy), ring) {
                    let slot = ((x as usize) << shift) | y as usize;
                    if filled[slot >> 6] & (1u64 << (slot & 63)) != 0 {
                        visit((x as i16, y as i16), Some((shift, false)));
                    }
                }
            }
        } else {
            for (x, y) in square_ring_cells((cx, cy), ring) {
                visit((x as i16, y as i16), None);
            }
        }
        if early_return && best.is_some() && is_early_return_ring(ring, radius) {
            return result(best, collected, state);
        }
        // `0x006F9B1B..0x006F9B6B`: otherwise a wall found by this ring wins,
        // as its Cell, even over an object a later cell of the ring found.
        if let Some(((x, y), _)) = wall {
            return ThreatScanOutcome {
                target: Some(super::TargetKind::Cell(x as u16, y as u16)),
                ..result(None, collected, state)
            };
        }
    }
    result(best, collected, state)
}

/// Phobos `ScriptExt::GreatestThreat` over `TechnoClass::Array`
/// (`Ext/Script/Mission.Attack.cpp` 454–667). It deliberately does not reuse
/// the native cell walk: the action's argument selects a target type (1–37),
/// not a native mask, and the scan has no radius, class-bit or ring gate.
fn phobos_greatest_threat(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    scanner_zone: Option<u32>,
) -> Option<u64> {
    let ScanMission::PhobosAttack {
        target,
        list,
        only_target_house_enemy,
        order,
        agent_mode,
    } = ctx.attacker.scan_mission
    else {
        return None;
    };
    let mut best = None;
    let mut best_score = -1.0_f64;
    // Phobos accumulates these across the whole candidate array; the flag is
    // not recomputed per candidate.
    let mut unit_weapons_have_aa = false;
    let mut unit_weapons_have_ag = false;
    for candidate in ctx.entities.values_sorted() {
        let Some(candidate_obj) = ctx.interner.object_type(candidate.type_ref(), ctx.rules) else {
            continue;
        };
        let candidate_hot = ctx
            .entities
            .hot_of(candidate.stable_id())
            .unwrap_or_default();
        let candidate_status = candidate_hot.status();
        let candidate_health = candidate_hot.health();
        let candidate_mission = candidate_hot.mission();
        // `IsUnitAvailable(pTarget, true)`.
        if !candidate_status.is_live_on_map(candidate_health.is_alive())
            || candidate_status.in_limbo()
            || candidate_health.current() <= 0
            || candidate.passenger_role().transporter().is_some()
        {
            continue;
        }
        // Phobos' ally skip, with its mind-control exception.
        let ally = ctx.is_ally(state, candidate);
        if ally && !phobos_mind_controlled_by_enemy(ctx, state, candidate) {
            continue;
        }
        if candidate.owner() == ctx.attacker.owner {
            continue;
        }
        // `EvaluateObjectWithMask`: the `[AITargetTypes]` list wins before the
        // target type; an invalid mask falls through to false.
        if let Some(list_index) = list {
            let Some(names) = ctx.rules.ai_target_types().get(list_index) else {
                continue;
            };
            if !names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&candidate_obj.id))
            {
                continue;
            }
        } else {
            let Some(target) = target else {
                continue;
            };
            if !phobos_target_matches(ctx, candidate, candidate_status, candidate_obj, target) {
                continue;
            }
        }
        if let Some(enemy) = only_target_house_enemy
            && candidate.owner() != enemy
        {
            continue;
        }
        // `TemporalTargetingMe || BeingWarpedOut`.
        if candidate.temporal().chain_head().is_some() || candidate_status.is_warped_out() {
            continue;
        }
        // `InvisibleInGame` buildings, and the immunity skip for buildings in
        // agent mode.
        if candidate_obj.category == ObjectCategory::Building && candidate_obj.invisible_in_game {
            continue;
        }
        let skip_immune = agent_mode && candidate_obj.category == ObjectCategory::Building;
        if !candidate_obj.legal_target
            || !candidate.module_targetable()
            || (!skip_immune && candidate_obj.immune)
        {
            continue;
        }
        let target_kind = Some(super::TargetKind::Entity(candidate.stable_id()));
        let candidate_facts = techno_target_facts(
            candidate,
            ctx.entities.cloak(candidate.stable_id()),
            candidate_status,
            candidate_obj,
            ctx.terrain,
            ctx.is_ally(state, candidate),
            ctx.frame,
            ctx.rules,
            ctx.interner,
        )
        .with_health(candidate_health.current());
        let weapon_index = {
            let world = ctx.fire_world.map(|world| WeaponSelectionWorld {
                houses: world.houses,
                bombs: world.bombs,
                occupancy: Some(world.occupancy),
            });
            what_weapon_should_i_use_with_world(
                ctx.rules,
                ctx.scanner,
                ctx.entities,
                ctx.terrain,
                world.as_ref(),
                ctx.fire_world.map(|world| world.alliances),
                ctx.interner,
                ctx.attacker_obj,
                &ctx.scanner_facts,
                Some(&candidate_facts),
                |index| {
                    get_weapon_against(
                        ctx.scanner,
                        ctx.attacker_obj,
                        index,
                        ctx.entities,
                        ctx.rules,
                        ctx.interner,
                        target_kind,
                    )
                },
            )
        };
        let weapon = get_weapon_against(
            ctx.scanner,
            ctx.attacker_obj,
            weapon_index,
            ctx.entities,
            ctx.rules,
            ctx.interner,
            target_kind,
        );
        if let Some(weapon) = weapon
            && let Some(projectile) = weapon
                .projectile
                .as_deref()
                .and_then(|id| ctx.rules.projectile(id))
        {
            if projectile.aa {
                unit_weapons_have_aa = true;
            }
            if projectile.ag || agent_mode {
                unit_weapons_have_ag = true;
            }
        }
        if !agent_mode {
            if let Some(weapon) = weapon
                && let Some(warhead) = weapon
                    .warhead
                    .as_deref()
                    .and_then(|id| ctx.rules.warhead(id))
            {
                let armor = crate::sim::shield::warhead_armor_for_target(
                    ctx.interner,
                    ctx.rules,
                    candidate,
                    warhead,
                );
                if super::combat_weapon::verses_is_zero(Some(warhead), armor) {
                    continue;
                }
            }
            let in_air = phobos_is_in_air(
                candidate,
                candidate_status,
                ctx.terrain,
                ctx.rules,
                ctx.interner,
            );
            if !(if in_air {
                unit_weapons_have_aa
            } else {
                unit_weapons_have_ag
            }) {
                continue;
            }
            if crate::sim::mission::control::current_control(ctx.rules, &candidate_mission)
                .is_some_and(|entry| entry.no_threat)
            {
                continue;
            }
            if ctx.attacker_obj.vhp_scan == VhpScan::Strong {
                let estimated_health = ctx
                    .entities
                    .estimated_health(candidate.stable_id())
                    .map_or(0, |estimated| estimated.get());
                if estimated_health <= 0 {
                    continue;
                }
            }
        }
        // `CloakState == Cloaked` unless the scanner's house has a sensor on
        // the candidate cell.
        if ctx
            .entities
            .cloak(candidate.stable_id())
            .is_some_and(|cloak| cloak.is_fully_cloaked())
        {
            let coords = object_get_coords(candidate, candidate_status.on_bridge(), ctx.terrain);
            let sensor = ctx.fog.is_some_and(|fog| {
                fog.has_sensor_for_house(
                    ctx.attacker.owner,
                    lepton_to_cell(coords.x) as u16,
                    lepton_to_cell(coords.y) as u16,
                )
            });
            if !sensor {
                continue;
            }
        }
        // Naval and land-targeting gates.
        if candidate_obj.naval {
            // `Mission_Attack.cpp` 569–583: a cloaked submarine is skipped by
            // `Underwater_Never` (0) and `Naval_None` (6) scanners.
            if candidate_obj.underwater
                && ctx
                    .entities
                    .cloak(candidate.stable_id())
                    .is_some_and(|cloak| cloak.is_fully_cloaked())
                && matches!(ctx.attacker_obj.naval_targeting, 0 | 6)
            {
                continue;
            }
            let water = phobos_cell_is_water(ctx, candidate);
            if ctx.attacker_obj.land_targeting == 1 && !water {
                continue;
            }
        }
        if !zone_admits(
            ctx,
            candidate,
            candidate_status.on_bridge(),
            scanner_zone,
            weapon_index,
        ) {
            continue;
        }
        // Phobos `Mission_Attack`'s own scan picks its target without the
        // native `CanAutoTargetObject` path, so the `0x6F88BF` mind-control
        // threat-delay gate is applied here before the score can pick it.
        if let Some(gate) = ctx.threat_gate
            && super::combat_targeting::mind_control_threat_blocked(
                ctx.entities,
                ctx.interner,
                Some(gate.alliances),
                ctx.rules,
                ctx.scanner.owner(),
                ctx.berserk,
                candidate,
                gate.frame,
            )
        {
            continue;
        }
        let score = match order {
            super::ThreatOrder::Nearest | super::ThreatOrder::Farthest => {
                phobos_distance_score(ctx, candidate)
            }
            super::ThreatOrder::Greatest | super::ThreatOrder::Least => {
                phobos_threat_score(ctx, candidate, candidate_health, candidate_obj)
            }
        };
        let keeps = match order {
            super::ThreatOrder::Greatest | super::ThreatOrder::Farthest => {
                score > best_score || best_score < 0.0
            }
            super::ThreatOrder::Nearest | super::ThreatOrder::Least => {
                score < best_score || best_score < 0.0
            }
        };
        if keeps {
            best = Some(candidate.stable_id());
            best_score = score;
        }
    }
    best
}

/// Phobos `Mission_Move`'s `FindBestObject`: walk every object from the team's
/// first unit, keep the closest or farthest object of the requested Target
/// Type or `[AITargetTypes]` entry, and optionally keep allies instead of
/// enemies. This is deliberately not `Mission_Attack`'s scan: it has no
/// target-zone, legal-target, immunity or weapon gate, and its ally test has no
/// mind-control exception.
fn phobos_move_greatest_threat(ctx: &ScanContext<'_>, state: &mut ScanState) -> Option<u64> {
    let ScanMission::PhobosMove {
        target,
        list,
        only_target_house_enemy,
        order,
        pick_allies,
    } = ctx.attacker.scan_mission
    else {
        return None;
    };
    let mut best = None;
    let mut best_score = -1.0f64;
    for candidate in ctx.entities.values_sorted() {
        let Some(candidate_obj) = ctx.interner.object_type(candidate.type_ref(), ctx.rules) else {
            continue;
        };
        let candidate_core = ctx
            .entities
            .core_of(candidate.stable_id())
            .unwrap_or_default();
        let candidate_status = candidate_core.status();
        // `IsUnitAvailable(pTarget, true)`.
        if !candidate_status.is_live_on_map(candidate_core.is_alive())
            || candidate_status.in_limbo()
            || candidate_core.health().current() <= 0
            || candidate.passenger_role().transporter().is_some()
        {
            continue;
        }
        // `pickAllies != pTechnoOwner->IsAlliedWith(pTargetOwner)`, then
        // `pTarget == pTechno`. Friendly moves may therefore include another
        // unit of the same house, but never the scanning first unit itself.
        if pick_allies != ctx.is_ally(state, candidate) {
            continue;
        }
        if candidate.stable_id() == ctx.scanner.stable_id() {
            continue;
        }
        // `EvaluateObjectWithMask`: a selected list entry wins over the target
        // type; an invalid type or missing list selects nothing.
        if let Some(list_index) = list {
            let Some(names) = ctx.rules.ai_target_types().get(list_index) else {
                continue;
            };
            if !names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&candidate_obj.id))
            {
                continue;
            }
        } else {
            let Some(target) = target else {
                continue;
            };
            if !phobos_target_matches(ctx, candidate, candidate_status, candidate_obj, target) {
                continue;
            }
        }
        if let Some(enemy) = only_target_house_enemy
            && candidate.owner() != enemy
        {
            continue;
        }
        // `InvisibleInGame` buildings.
        if candidate_obj.category == ObjectCategory::Building && candidate_obj.invisible_in_game {
            continue;
        }
        // `CloakState == Cloaked` unless the scanning house has a sensor on
        // the candidate cell.
        if ctx
            .entities
            .cloak(candidate.stable_id())
            .is_some_and(|cloak| cloak.is_fully_cloaked())
        {
            let coords = object_get_coords(candidate, candidate_status.on_bridge(), ctx.terrain);
            let sensor = ctx.fog.is_some_and(|fog| {
                fog.has_sensor_for_house(
                    ctx.attacker.owner,
                    lepton_to_cell(coords.x) as u16,
                    lepton_to_cell(coords.y) as u16,
                )
            });
            if !sensor {
                continue;
            }
        }
        // Naval and land-targeting gates, identical to Mission_Attack's
        // pre-mask checks.
        if candidate_obj.naval {
            if candidate_obj.underwater
                && ctx
                    .entities
                    .cloak(candidate.stable_id())
                    .is_some_and(|cloak| cloak.is_fully_cloaked())
                && matches!(ctx.attacker_obj.naval_targeting, 0 | 6)
            {
                continue;
            }
            let water = phobos_cell_is_water(ctx, candidate);
            if ctx.attacker_obj.land_targeting == 1 && !water {
                continue;
            }
        }
        let score = f64::from(phobos_object_distance(ctx.scanner, candidate));
        let keeps = match order {
            super::ThreatOrder::Farthest | super::ThreatOrder::Greatest => {
                score > best_score || best_score < 0.0
            }
            super::ThreatOrder::Nearest | super::ThreatOrder::Least => {
                score < best_score || best_score < 0.0
            }
        };
        if keeps {
            best = Some(candidate.stable_id());
            best_score = score;
        }
    }
    best
}

/// Phobos `ScriptExt::IsMindControlledByEnemy`: the candidate's controller is
/// not allied with the scanning house.
fn phobos_mind_controlled_by_enemy(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    candidate: &GameEntity,
) -> bool {
    candidate
        .seldom
        .mind_control
        .controller()
        .and_then(|controller| ctx.entities.get(controller))
        .is_some_and(|controller| !ctx.is_ally_owner(state, controller.owner()))
}

/// Phobos `TechnoClass::IsInAir` for its AA/AG and target-type gates:
/// Airborne targets are marked and at least two levels above
/// the ground or bridge deck.
fn phobos_is_in_air(
    candidate: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    interner: &StringInterner,
) -> bool {
    crate::sim::movement::air_movement::is_high_flying(
        candidate,
        status,
        terrain,
        Some((rules, interner)),
    )
}

fn phobos_cell_is_water(ctx: &ScanContext<'_>, candidate: &GameEntity) -> bool {
    ctx.terrain
        .and_then(|terrain| terrain.hot_cell_at(candidate.position.rx(), candidate.position.ry()))
        .is_some_and(|cell| {
            cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
        })
}

/// Phobos `ScriptExt::EvaluateObjectWithMask`'s target-type switch (cases
/// 1–37). `neutral` is `Owner->IsNeutral()`.
fn phobos_target_matches(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_status: crate::sim::entity_store::HotStatus,
    object: &ObjectType,
    target: PhobosTargetType,
) -> bool {
    let neutral = ctx
        .fire_world
        .is_some_and(|world| world.house_is_passive(candidate.owner()));
    let building = object.category == ObjectCategory::Building;
    let infantry = object.category == ObjectCategory::Infantry;
    let vehicle = object.category == ObjectCategory::Vehicle;
    let aircraft = object.category == ObjectCategory::Aircraft;
    let is_vehicle_building = building && object.is_1x1_with_undeploy();
    let on_water = phobos_cell_is_water(ctx, candidate);
    let in_air = phobos_is_in_air(
        candidate,
        candidate_status,
        ctx.terrain,
        ctx.rules,
        ctx.interner,
    );
    let non_neutral = !neutral;
    match target {
        PhobosTargetType::Anything => non_neutral,
        PhobosTargetType::Structures => non_neutral && building && !is_vehicle_building,
        PhobosTargetType::OreMiners => {
            non_neutral
                && ((vehicle && object.harvester)
                    || (building && object.resource_gatherer)
                    || (vehicle && object.resource_gatherer))
        }
        PhobosTargetType::Infantry => non_neutral && infantry,
        PhobosTargetType::Vehicles => non_neutral && (vehicle || aircraft || is_vehicle_building),
        PhobosTargetType::Factories => non_neutral && building && object.has_factory(),
        PhobosTargetType::BaseDefenses => non_neutral && building && object.is_base_defense,
        PhobosTargetType::HouseThreats => {
            if let Some(super::TargetKind::Entity(id)) =
                ctx.entities.attack_target_of(candidate.stable_id())
                && ctx
                    .entities
                    .get(id)
                    .is_some_and(|target| target.owner() == ctx.attacker.owner)
            {
                return true;
            }
            if !non_neutral {
                return false;
            }
            let distance = phobos_object_distance(ctx.scanner, candidate);
            let primary = super::combat_weapon::weapon_range(
                candidate,
                object,
                0,
                ctx.entities,
                ctx.rules,
                ctx.interner,
            );
            if primary > 0 && distance <= primary.saturating_mul(4) {
                return true;
            }
            let secondary = super::combat_weapon::weapon_range(
                candidate,
                object,
                1,
                ctx.entities,
                ctx.rules,
                ctx.interner,
            );
            if secondary > 0 && distance <= secondary.saturating_mul(4) {
                return true;
            }
            let guard = ctx
                .attacker_obj
                .guard_range
                .map_or(0, |range| range.to_bits() >> 8);
            guard > 0 && distance <= guard.saturating_mul(2)
        }
        PhobosTargetType::PowerPlants => non_neutral && building && object.power > 0,
        PhobosTargetType::Occupied => building && is_occupied(candidate, object),
        PhobosTargetType::TechBuildings => building && object.capturable && object.needs_engineer,
        PhobosTargetType::Refineries => {
            non_neutral
                && ((building && (object.refinery || object.resource_gatherer))
                    || (vehicle && !object.harvester && object.resource_gatherer))
        }
        PhobosTargetType::MindControllers => {
            non_neutral
                && [0, 1].into_iter().any(|index| {
                    super::combat_weapon::get_weapon(
                        candidate,
                        object,
                        index,
                        ctx.entities,
                        ctx.rules,
                        ctx.interner,
                    )
                    .and_then(|weapon| {
                        weapon
                            .warhead
                            .as_deref()
                            .and_then(|id| ctx.rules.warhead(id))
                    })
                    .is_some_and(|warhead| warhead.mind_control)
                })
        }
        PhobosTargetType::AirUnits => non_neutral && (aircraft || object.jumpjet || in_air),
        PhobosTargetType::Naval => non_neutral && (object.naval || on_water),
        PhobosTargetType::Disruptors => {
            non_neutral
                && (object.inhibitor_range().is_some()
                    || object.cloak_power().radar_jam_radius() > 0
                    || (building && (object.cloak_generator || object.gap_generator)))
        }
        PhobosTargetType::GroundVehicles => {
            non_neutral
                && ((is_vehicle_building && !object.naval) || (vehicle && !in_air && !object.naval))
        }
        PhobosTargetType::Economy => {
            non_neutral
                && ((vehicle && (object.harvester || object.resource_gatherer))
                    || (building
                        && (object.refinery || object.resource_gatherer || object.ore_purifier)))
        }
        PhobosTargetType::InfantryFactories => {
            non_neutral
                && building
                && object.factory_type()
                    == Some(crate::rules::object_type::FactoryType::InfantryType)
        }
        PhobosTargetType::VehicleFactories => {
            non_neutral
                && building
                && !object.naval
                && object.factory_type() == Some(crate::rules::object_type::FactoryType::UnitType)
        }
        PhobosTargetType::AircraftFactories => {
            non_neutral
                && building
                && (object.factory_type()
                    == Some(crate::rules::object_type::FactoryType::AircraftType)
                    || object.helipad)
        }
        PhobosTargetType::Radar => non_neutral && building && (object.radar || object.spy_sat),
        PhobosTargetType::TechLabs => {
            non_neutral && building && ctx.rules.is_build_tech(&object.id)
        }
        PhobosTargetType::NavalFactories => {
            non_neutral
                && building
                && object.naval
                && object.factory_type() == Some(crate::rules::object_type::FactoryType::UnitType)
        }
        PhobosTargetType::SuperWeapons => {
            non_neutral
                && building
                && (object.super_weapon.is_some()
                    || object.super_weapon2.is_some()
                    || !object.additional_super_weapons().is_empty())
        }
        PhobosTargetType::ConstructionYards => {
            non_neutral
                && ((building
                    && object.construction_yard
                    && object.factory_type()
                        == Some(crate::rules::object_type::FactoryType::BuildingType))
                    || (vehicle
                        && ctx
                            .rules
                            .general
                            .base_unit_types
                            .iter()
                            .any(|id| id.eq_ignore_ascii_case(&object.id))))
        }
        PhobosTargetType::Neutrals => neutral,
        PhobosTargetType::Generators => {
            non_neutral && building && (object.cloak_generator || object.gap_generator)
        }
        PhobosTargetType::RadarJammers => {
            non_neutral && object.cloak_power().radar_jam_radius() > 0
        }
        PhobosTargetType::Inhibitors => non_neutral && object.inhibitor_range().is_some(),
        PhobosTargetType::NavalUnits => non_neutral && (!building) && (object.naval || on_water),
        PhobosTargetType::MobileUnits => {
            non_neutral && (!building || is_vehicle_building || object.resource_gatherer)
        }
        PhobosTargetType::Capturable => {
            building
                && (object.capturable
                    || (object.bridge_repair_hut && phobos_linked_bridge_destroyed(ctx, candidate)))
        }
        PhobosTargetType::AreaThreats => {
            if !non_neutral {
                return false;
            }
            // `Mission.Attack.cpp` asks the team leader for
            // `GetGuardRange(1)`, so Area Guard selects `AreaGuardRange=`,
            // the value is doubled, and `MaxGuardRange=` caps it. That range
            // does not depend on the candidate; the scan resolved it once
            // (`ScanContext::area_threat_range`).
            phobos_object_distance(ctx.scanner, candidate) <= ctx.area_threat_range
        }
        PhobosTargetType::VehicleAndNavalFactories => {
            non_neutral
                && building
                && object.factory_type() == Some(crate::rules::object_type::FactoryType::UnitType)
        }
        PhobosTargetType::NonDefensiveStructures => {
            non_neutral && building && !object.is_base_defense && !is_vehicle_building
        }
        PhobosTargetType::BridgeRepairHuts => {
            building && object.bridge_repair_hut && phobos_linked_bridge_destroyed(ctx, candidate)
        }
    }
}

/// `TechnoClass::Cell_Threat_Fallback @ 0x006F8C10`: what a ring cell's wall
/// scores for the scanner, 0 when it offers none. Each step is native:
/// - a human house never shoots walls (`0x006F8C18..0x006F8C25`), and a
///   computer one only with its difficulty row's `DestroyWalls=`
///   (`Rules+0x1581 + House+0x184 * 0x50`, `0x006F8C2B..0x006F8C4C`);
/// - the cell's overlay (`+0x44`) is a `Wall=` type (`0x006F8C52..0x006F8C80`);
/// - IsCloseEnough3D (vt+0x164 `0x006F7970`) to the cell centre at Z 0 with
///   SelectWeapon(cell): CanFireAt on that cell, as [`can_fire_at_target`]
///   asks it (`0x006F8C86..0x006F8CD9`);
/// - the CURRENT weapon (vt+0x3F4, not the selected one) has a warhead with
///   `Wall=`, fired with no projectile or an `AG=` one (`0x006F8CDF..0x006F8D29`);
/// - the wall has an owner (`+0x50`) the scanner's house is not allied with
///   (`0x006F8D2F..0x006F8D52`);
/// - the score is GetWeaponRange(0) less the scanner's GetCoords distance to
///   the cell centre at Z 0, `(dx²+dz²)+dy²` through Sqrt_Approx and ftol
///   (`0x006F8D58..0x006F8DD8`).
///
/// [`can_fire_at_target`]: crate::sim::combat::can_fire_at_target
fn wall_threat_score(ctx: &ScanContext<'_>, state: &mut ScanState, cell: (i16, i16)) -> i32 {
    let Some(house) = ctx
        .standing
        .house
        .filter(|_| !ctx.standing.human && !ctx.standing.bot_player_economy)
    else {
        return 0;
    };
    if !ctx.rules.general.difficulty_rows[house.difficulty().table_index()].destroy_walls {
        return 0;
    }
    let (Some(grid), Some(registry), Some(world), Some(terrain)) = (
        ctx.los.overlay_grid,
        ctx.los.overlay_registry,
        ctx.fire_world,
        ctx.terrain,
    ) else {
        return 0;
    };
    let overlay = grid.cell(cell.0 as u16, cell.1 as u16);
    if !overlay
        .overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.wall)
    {
        return 0;
    }
    let target = super::TargetKind::Cell(cell.0 as u16, cell.1 as u16);
    if !world.can_fire_at_target(
        ctx.rules,
        ctx.interner,
        ctx.scanner.stable_id(),
        &target,
        terrain,
        ctx.alliances(),
        &ctx.los,
    ) {
        return 0;
    }
    let (weapon_index, weapon) = if ctx.rules.phobos() {
        // Phobos `Hooks.TargetEvaluation.cpp:115..140` captures the
        // `EvaluateCell` weapon index at `0x6F8C9D` and makes `GetWeapon`
        // (`0x6F8CE3`) and `GetWeaponRange` (`0x6F8DD2`) use it.
        let facts = super::combat_weapon::cell_target_facts(
            cell.0 as u16,
            cell.1 as u16,
            ctx.terrain,
            overlay.overlay_id,
            Some(overlay.overlay_data),
            Some(ctx.rules),
        );
        let selection_world = ctx.fire_world.map(|world| WeaponSelectionWorld {
            houses: world.houses,
            bombs: world.bombs,
            occupancy: Some(world.occupancy),
        });
        let index = what_weapon_should_i_use_with_world(
            ctx.rules,
            ctx.scanner,
            ctx.entities,
            ctx.terrain,
            selection_world.as_ref(),
            ctx.fire_world.map(|world| world.alliances),
            ctx.interner,
            ctx.attacker_obj,
            &ctx.scanner_facts,
            Some(&facts),
            |index| {
                get_weapon_against(
                    ctx.scanner,
                    ctx.attacker_obj,
                    index,
                    ctx.entities,
                    ctx.rules,
                    ctx.interner,
                    Some(target),
                )
            },
        );
        let weapon = get_weapon_against(
            ctx.scanner,
            ctx.attacker_obj,
            index,
            ctx.entities,
            ctx.rules,
            ctx.interner,
            Some(target),
        );
        (index, weapon)
    } else {
        let Some(weapon) = super::combat_weapon::current_weapon(
            ctx.scanner,
            ctx.attacker_obj,
            ctx.entities,
            ctx.rules,
            ctx.interner,
        ) else {
            return 0;
        };
        (0, Some(weapon))
    };
    let Some(weapon) = weapon else {
        return 0;
    };
    let Some(warhead) = ctx.rules.weapon_warhead(weapon) else {
        return 0;
    };
    let fired_at_ground = weapon.projectile.is_none()
        || ctx
            .rules
            .weapon_projectile(weapon)
            .is_some_and(|projectile| projectile.ag);
    if !fired_at_ground || !warhead.wall {
        return 0;
    }
    if overlay
        .wall_owner
        .is_none_or(|owner| ctx.is_ally_owner(state, owner))
    {
        return 0;
    }
    let from = object_get_coords(ctx.scanner, ctx.scanner_status.on_bridge(), Some(terrain));
    let (x, y) = (i32::from(cell.0) * 256 + 128, i32::from(cell.1) * 256 + 128);
    let distance = crate::util::native_x87::sqrt_approx_length([
        from.x.wrapping_sub(x),
        from.z,
        from.y.wrapping_sub(y),
    ]);
    super::combat_weapon::weapon_range(
        ctx.scanner,
        ctx.attacker_obj,
        weapon_index,
        ctx.entities,
        ctx.rules,
        ctx.interner,
    )
    .wrapping_sub(distance)
}

/// `Greatest_Threat`'s mask: the caller's literal through the scanner's
/// `+0x3C4` override ([`threat_mask`]), then the preamble's class rewrites
/// (`0x006F8EC8..0x006F8F25`). It breaks with what an override returns
/// before any scan.
fn scanner_mask<'r>(
    rules: &'r RuleSet,
    attacker: &AttackerSnapshot,
    attacker_obj: &ObjectType,
    facts: AttackerFacts,
    get_weapon: impl Fn(i32) -> Option<&'r WeaponType>,
    human: bool,
    healer: bool,
    scanner: &GameEntity,
    entities: &EntityStore,
    interner: &StringInterner,
    lost_building: impl FnOnce() -> Option<u64>,
) -> ControlFlow<Option<u64>, (u32, bool)> {
    let literal = attacker.scan_mission.literal_mask();
    let class_bits = || passive_scan_class_bits(rules, attacker_obj, facts, &get_weapon);
    let mask = match attacker.category {
        EntityCategory::Unit => threat_mask::unit_override(literal, class_bits),
        EntityCategory::Infantry => threat_mask::infantry_override(
            literal,
            InfantryScanner {
                human,
                engineer: attacker_obj.engineer,
                lost_building,
                armed: is_armed(scanner, attacker_obj, entities, rules, interner),
                infiltrate: attacker_obj.infiltrate,
                vehicle_thief: attacker_obj.vehicle_thief,
                thief: attacker_obj.thief,
                c4: super::veterancy::holds_c4(
                    super::veterancy::rank_from_u16(attacker.veterancy),
                    attacker_obj,
                ),
                class_bits,
                primary_warhead_spares_medium_and_wood: || {
                    primary_warhead_spares_medium_and_wood(rules, attacker_obj, scanner)
                },
            },
        )?,
        EntityCategory::Structure => threat_mask::building_override(literal, class_bits()),
        EntityCategory::Aircraft => literal,
    };
    // Aircraft inherits Foot's+3C4: original7E2668 contains4D9920.
    let foot_wrapper_entered = matches!(
        attacker.category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    let mask = if foot_wrapper_entered {
        scanner.seldom.foot_retarget_after_stop.coerce_mask(mask)
    } else {
        mask
    };
    ControlFlow::Continue((
        threat_mask::preamble_rewrite(
            mask,
            attacker.category,
            healer,
            attacker_obj.engineer,
            rules.ares(),
        ),
        foot_wrapper_entered,
    ))
}

/// The flat scan: `Greatest_Threat`'s walks over the global object arrays,
/// `0x006F9B6E`-`0x006F9DA1`, for a mask without bit 0 or 1 — Hunt's `0` and
/// every team quarry.
///
/// - `0x006F9B6E` `MOV AL,[ESP+0x14] ; TEST AL,0x4 ; JZ 0x006F9C56`: with the
///   flags word's Aircraft bit (an AA weapon), the aircraft array
///   (`0x00A8E394`, count `0x00A8E3A0`) is walked first, each through the
///   ally, `OnlyTargetHouseEnemy` and `0x4000` gates, with no zone and the
///   `NullCoord` sentinel (`0x006F9C18..0x006F9C2B`).
/// - `0x006F9C56` `TEST byte ptr [ESP+0x70],0x10`: a mask with `0x10` adds
///   the Aircraft bit for the second walk (`0x006F9C5D..0x006F9C63`), which is
///   **unconditional**.
/// - `0x006F9C67` `MOV EAX,[0x00A8EC88]` (the element count),
///   `XOR EBX,EBX ; TEST EAX,EAX ; JLE 0x006F9DA1`, then
///   `MOV EDX,[0x00A8EC7C] ; MOV EDI,[EDX + EBX*0x4]` — a plain indexed walk of
///   the global techno array, closed by `INC EBX ; CMP EBX,EAX ; JL 0x006F9C7A`
///   at `0x006F9D98`. **The loop is bounded by the object count**, exactly like
///   this one; nothing here is bounded by a radius because nothing here uses
///   one.
/// - `0x006F9D70` `PUSH -0x1` sits in the arg3 range slot (counting the seven
///   pushes back from `CALL 0x006F7CA0`), the same slot the ring path fills
///   with its computed radius (`MOV ECX,[ESP+0x2C] @ 0x006F9292`,
///   `PUSH ECX @ 0x006F92A7`). `Evaluate_Candidate @ 0x006F7CA0` rejects on
///   distance only under `0 < range` and falls back to `TechnoType+0x5B8` /
///   `vt+0x3A8` only under `range == 0`, so `-1` trips neither gate.
///
/// Every candidate goes through the same [`evaluate_candidate`] ladder the ring
/// walk uses, because native calls the same `Evaluate_Candidate` — the self,
/// ally, limbo, dead and in-transport rejects all live inside that function.
///
/// **The two walks do not pass that function the same arguments.** The flat
/// walk pushes the scanner's movement-zone id in arg6
/// (`MOV ECX,[ESP+0x3c] @ 0x006F9D5C`, `PUSH ECX @ 0x006F9D69`) where every
/// ring callsite pushes `-1` (`0x006F92A3`, `0x006F9C21`), and a non-`-1` arg6
/// switches on a hard reject inside `Evaluate_Candidate`: the candidate's cell
/// must resolve to the same movement-zone component
/// (`MOV EBP,[ESP+0x54] ; CMP EBP,-0x1 ; JZ 0x006F7EA2` at
/// `0x006F7E32`-`0x006F7E45`, then
/// `GetZoneID(candidate cell, ATTACKER type +0x5B4, candidate +0x8C)` and
/// `CMP EAX,EBP ; JNZ 0x006F894F` at `0x006F7E7E`-`0x006F7E9C`). So a hunting
/// object considers only what its own movement zone can reach from where it
/// stands — it does not walk at something across water or up a cliff — unless
/// Phobos plays and its type's `TargetZoneScanType` lets it ([`zone_admits`]).
/// That gate is carried here by [`WalkArgs::zone`].
///
/// arg6 is not the only argument the two walks disagree on. **arg7 differs
/// too, and it decides the SCALE of the score's distance term.** The flat walk
/// forwards `Greatest_Threat`'s own arg2 — for `Mission_Hunt` a copy of the
/// hunter's Coords (`0x004D536D`-`0x004D538B`) — with
/// `MOV EBP,[ESP+0x74] @ 0x006F9C76` and `PUSH EBP @ 0x006F9D64`, where both
/// ring-shaped walks push the `NullCoord` sentinel (`PUSH 0xb0ea90` at
/// `0x006F929A` and `0x006F9C18`). That argument reaches
/// `Calculate_Threat_Score` at `0x006F86FE`-`0x006F8706`, and a non-sentinel
/// value takes the branch that never shifts its distance to cells
/// (`JMP 0x0070D0A0 @ 0x0070D021` against `SAR EAX,0x8 @ 0x0070D09D`). With
/// stock `TargetDistanceCoefficientDefault=-10` that makes a hunting object
/// overwhelmingly nearest-first where a ring scanner barely weighs distance at
/// all. Carried here by [`WalkArgs::reference`].
///
/// There is no band early return on this path (`0x006F9AE2` sits below the
/// jump target), so each walk sees every object once. A landed aircraft is
/// Ground-layer and can be scored by both walks, at the two scales.
///
/// Native Techno construction appends at6F31BD..6F31D2; its destructor
/// removes by ordered compaction through63F000 (6F463B), never swap-last.
/// Production world constructors allocate monotonically increasing stable
/// identities, so sorted EntityStore iteration preserves that construction
/// order while keeping dead/limbo objects registered until destruction.
/// Logic and Display order are independent owners. Native foot_missions
/// registers six objects with original constructors/Unlimbo and records an
/// equal-score keep of the earlier Techno entry; supplied-ID fixtures must
/// use constructor ordinals if they claim the same registration premise.
///
/// COST — this walks every live entity once per flat scan, which is the shape
/// native has (`[0x00A8EC88]` is the global object count) and is bounded by the
/// object count rather than by the map. The ring path borrows maintained Cell
/// lists, while its airborne pre-pass uses the shared retained-bucket query. A hunting
/// object scans at each run of its Hunt handler (`0x004D5350`) while it
/// holds no target, so at charter scale the cost is one N-pass per targetless
/// hunter per handler run — not per tick, and not per ring. The pass reads
/// the store's id and owner columns, and loads only the records of the
/// objects [`flat_walk_admits`] passes.
fn global_list_scan(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    flags: u32,
    zone: Option<u32>,
) -> Option<u64> {
    let mut best: Option<u64> = None;
    // `local_50 = -1` on the ring path; the same strictly-greater keep, so a
    // score of 0 (itself a rejection) can never displace nothing. Phobos'
    // farther attack modes reverse the keep.
    let order = ctx.attacker.scan_mission.threat_order();
    let mut best_score: f64 = initial_best_score();
    let mut keep = |candidate: &GameEntity, score: f64| {
        if keeps_score(order, score, best_score) {
            best_score = score;
            best = Some(candidate.stable_id());
        }
    };
    let mut walk = WalkArgs {
        flags,
        zone: None,
        reference: ThreatReference::NullCoord,
    };
    if flags & 4 != 0 {
        // `0x006F9B99..0x006F9BD2`: the aircraft walk's ally test spares
        // only the `AttackFriendlies=`, berserk and mind-controlled-transport
        // scanners.
        for candidate in ctx.entities.values_of_category(EntityCategory::Aircraft) {
            if (ctx.is_ally(state, candidate) && !ctx.attacks_allies())
                || !ctx.house_gates_admit(state, candidate)
            {
                continue;
            }
            if let Some(score) = evaluate_candidate(ctx, state, walk, candidate, None) {
                keep(candidate, score);
            }
        }
    }
    if ctx.mask & 0x10 != 0 {
        walk.flags |= 4;
    }
    walk.zone = zone;
    // `MOV EBP,[ESP+0x74] @ 0x006F9C76`, `PUSH EBP @ 0x006F9D64`.
    walk.reference = ThreatReference::Coords(ctx.scan_coord);
    // VERA-only: the gates before Evaluate_Candidate ask only an object's id
    // and owner, so they run on the store's columns and the walk loads the
    // records of only the objects they pass: the same objects, in the same
    // order, as the walk over every record. Every gate runs before the first
    // score, as when the walk collected the whole list first. A list shorter
    // than [`SIDE_BY_SIDE_CANDIDATES`] is gathered inline and scored one by
    // one; only a longer one, which [`flat_scores`] may score side by side,
    // is collected.
    let mut admitted = ctx
        .entities
        .values_of_owners(|id, owner| flat_walk_admits(ctx, state, id, owner));
    let mut short: [Option<&GameEntity>; SIDE_BY_SIDE_CANDIDATES] = [None; SIDE_BY_SIDE_CANDIDATES];
    let mut gathered = 0;
    for (slot, candidate) in short.iter_mut().zip(admitted.by_ref()) {
        *slot = Some(candidate);
        gathered += 1;
    }
    if gathered < SIDE_BY_SIDE_CANDIDATES {
        // The walk's gates are done: the scores take the state back.
        drop(admitted);
        for candidate in short.into_iter().flatten() {
            if let Some(score) = evaluate_candidate(ctx, state, walk, candidate, None) {
                keep(candidate, score);
            }
        }
        return best;
    }
    let candidates: Vec<&GameEntity> = short.into_iter().flatten().chain(admitted).collect();
    for (candidate, score) in candidates
        .iter()
        .zip(flat_scores(ctx, state, walk, &candidates))
    {
        if let Some(score) = score {
            keep(candidate, score);
        }
    }
    best
}

/// The global list at which [`flat_scores`] scores side by side.
const SIDE_BY_SIDE_CANDIDATES: usize = 256;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests set this to score every flat walk one by one, the reference
    /// side-by-side scoring must match; [`FLAT_WALKS_SIDE_BY_SIDE`] counts
    /// the walks scored side by side.
    static SERIAL_FLAT_SCORES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FLAT_WALKS_SIDE_BY_SIDE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The flat walk's score of each object in `candidates`, in order
/// ([`evaluate_candidate`]).
///
/// VERA-only: a mask-0 scan (a Hunt) scores every object on the map that
/// [`flat_walk_admits`] passes, so a long list is scored side by side on the worker pool, results in list
/// order: the walk keeps exactly what the one-by-one walk keeps. A score
/// reads nothing the walk changes except the shared Dummy, which a
/// candidate's cell lookups can stamp and a later candidate's read, and the
/// Scenario stream a computer's disguise detection draws from. Each
/// candidate is therefore scored on a private copy of both. Whether a
/// candidate draws does not depend on the stream, but a side-by-side roll
/// came from wherever its worker's copy had got to, so the candidates that
/// drew are scored again, in list order on the shared stream, and only
/// their second scores count. When any candidate stamped the Dummy (the ones
/// that drew, in their second scoring) the list is scored again one by one
/// on the shared Dummy and the stream as the walk found them, as natively.
fn flat_scores(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidates: &[&GameEntity],
) -> Vec<Option<f64>> {
    #[cfg(any(test, feature = "test-support"))]
    let serial = SERIAL_FLAT_SCORES.get();
    #[cfg(not(any(test, feature = "test-support")))]
    let serial = false;
    if !serial
        && candidates.len() >= SIDE_BY_SIDE_CANDIDATES
        && let Some(terrain) = ctx.terrain
    {
        let dummy = terrain.shared_cell_dummy();
        let scored =
            crate::sim::parallel::map_with(candidates, state.clone(), |state, candidate| {
                let draws = state.scenario_draws;
                let (score, stamped) =
                    dummy.detached_stamps(|| evaluate_candidate(ctx, state, walk, candidate, None));
                let drew = state.scenario_draws != draws;
                (
                    score,
                    stamped,
                    drew,
                    std::mem::take(&mut state.met_idle_disguise),
                )
            });
        if scored.iter().all(|&(_, stamped, drew, _)| drew || !stamped) {
            let stream = state.scenario_rng.clone();
            let draws = state.scenario_draws;
            let met_idle_disguise = state.met_idle_disguise;
            let scores: Option<Vec<_>> = scored
                .into_iter()
                .zip(candidates)
                .map(|((score, _, drew, met), candidate)| {
                    if met {
                        state.met_idle_disguise = true;
                    }
                    if !drew {
                        return Some(score);
                    }
                    let (score, stamped) = dummy
                        .detached_stamps(|| evaluate_candidate(ctx, state, walk, candidate, None));
                    (!stamped).then_some(score)
                })
                .collect();
            if let Some(scores) = scores {
                #[cfg(any(test, feature = "test-support"))]
                FLAT_WALKS_SIDE_BY_SIDE.set(FLAT_WALKS_SIDE_BY_SIDE.get() + 1);
                return scores;
            }
            state.scenario_rng = stream;
            state.scenario_draws = draws;
            state.met_idle_disguise = met_idle_disguise;
        }
    }
    candidates
        .iter()
        .map(|candidate| evaluate_candidate(ctx, state, walk, candidate, None))
        .collect()
}

/// The flat walk's gates before Evaluate_Candidate, which ask only an
/// object's id and owner.
fn flat_walk_admits(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    id: u64,
    owner: InternedId,
) -> bool {
    // `0x006F9C92..0x006F9D0D`: a healer and a computer engineer also look
    // at allies.
    if !ctx.offers_owner(state, owner) {
        return false;
    }
    // `CMP [EDI+0x94],0x2 ; JNZ @ 0x006F9D13`: only objects the display last
    // submitted to its Ground layer. Airborne aircraft are left to the
    // aircraft walk; an airborne jumpjet is in neither walk, as native.
    // VERA-internal: with no world (walk unit tests) there is no display and
    // the gate is off.
    if let Some(world) = ctx.fire_world
        && world.display_layer_of(id)
            != Some(crate::sim::world::display_layers::DisplayLayer::GROUND)
    {
        return false;
    }
    ctx.house_gates_admit_owner(state, owner)
}

/// `TechnoClass::Scan_Cell_For_Target @ 0x006F8960`, narrowed to the armed
/// attacker every reachable caller has: the object it offers to
/// [`evaluate_candidate`].
///
/// The walk (`0x006F8A17..0x006F8B43`) holds the last Techno it visited
/// (`EBP`, `0x006F8A34`): another member, such as a tree, drops it
/// (`0x006F8A23`) and the scanner itself leaves it (`0x006F8A19`). It stops at
/// the first Techno [`ScanContext::cell_walk_stops_at`] names: an ordinary
/// scanner's first non-ally, a healer's first damaged ally. If the list runs
/// out, the walk keeps what it held. It offers what it holds when
/// [`ScanContext::offers`] passes it (`0x006F8B5F..0x006F8BE0`), so an
/// ordinary scanner's cell of allies offers nothing, and a cell of three enemy
/// infantry offers only the list head: if the gate then rejects that one, the
/// other two are never seen.
///
/// A cell outside the scanner's zone offers nothing; see [`greatest_threat`].
fn scan_cell_for_target(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    coord: (i16, i16),
    zone: Option<u32>,
    interior_cells: Option<&crate::map::resolved_terrain::InteriorCells>,
) -> Option<(Option<crate::sim::entity_store::EntitySlot>, u64)> {
    // ScanCell6F8984 calls Map5657A0 even for an empty list. Its retained
    // Cell pointer selects E8 then E4; do not index occupancy by the requested
    // coordinate when fixed-stride lookup resolves an alias instead.
    // On an interior cell of a regular terrain, the coordinate is guaranteed
    // allocated and row-major with zero Dummy stamp, so skip `native_cell_identity`.
    let (rx, ry) = if let Some(interior) = interior_cells
        && coord.0 >= 0
        && coord.1 >= 0
        && interior.contains((coord.0 as u16, coord.1 as u16))
    {
        let (rx, ry) = (coord.0 as u16, coord.1 as u16);
        debug_assert!(matches!(
            ctx.terrain.unwrap().native_cell_identity(coord),
            NativeCellIdentity::Real(_)
        ));
        (rx, ry)
    } else if let Some(terrain) = ctx.terrain {
        let cell = terrain.native_cell_identity(coord);
        let NativeCellIdentity::Real(index) = cell else {
            // Ordinary loaded-map admission has no object on the constructor-
            // empty Dummy lists. A missing-cell object admission/lifetime owner
            // is not represented by OccupancyGrid; never borrow a real list
            // merely because a later lookup stamped that coordinate on Dummy.
            return None;
        };
        if terrain.is_regular()
            && coord.0 >= 0
            && coord.1 >= 0
            && (coord.0 as u16) < terrain.width()
            && (coord.1 as u16) < terrain.height()
        {
            let rx = coord.0 as u16;
            let ry = coord.1 as u16;
            debug_assert_eq!(
                (rx, ry),
                (terrain.cells()[index].rx, terrain.cells()[index].ry)
            );
            (rx, ry)
        } else {
            let (rx, ry) = terrain.native_cell_coord(cell);
            (rx as u16, ry as u16)
        }
    } else {
        (u16::try_from(coord.0).ok()?, u16::try_from(coord.1).ok()?)
    };
    let occupancy = ctx.cells.get(rx, ry)?;
    scan_occupied_cell_for_target(
        ctx,
        state,
        rx,
        ry,
        (coord.0 as u16, coord.1 as u16),
        occupancy,
        zone,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn scan_occupied_cell_for_target(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    rx: u16,
    ry: u16,
    zone_coord: (u16, u16),
    occupancy: &crate::sim::occupancy::CellOccupancy,
    zone: Option<u32>,
    single_non_ally: bool,
) -> Option<(Option<crate::sim::entity_store::EntitySlot>, u64)> {
    let zone_is_pure = ctx
        .zone_grid
        .is_none_or(|zones| zones.bridge_records().is_empty());
    let zone_rejects = || {
        let Some(zone) = zone else {
            return false;
        };
        ctx.zone_grid
            .zip(ctx.terrain)
            .is_some_and(|(zones, terrain)| {
                zones
                    .get_zone_id_native(terrain, zone_coord, ctx.attacker_obj.movement_zone, true)
                    .is_some_and(|cell_zone| cell_zone != zone)
            })
    };
    let layer = if occupancy.is_empty_on(MovementLayer::Bridge) {
        MovementLayer::Ground
    } else {
        MovementLayer::Bridge
    };
    if !ctx.offers_first_non_ally() {
        if zone_rejects() {
            return None;
        }
        return walk_cell_list(ctx, state, rx, ry, layer).map(|id| (None, id));
    }
    if single_non_ally {
        if zone_rejects() {
            return None;
        }
        let offered = occupancy
            .iter_layer(layer)
            .find(|occ| {
                ctx.entities
                    .owner_with_slot_hint(occ.slot, occ.entity_id)
                    .is_some()
            })
            .map(|occ| (occ.slot, occ.entity_id));
        #[cfg(debug_assertions)]
        {
            let checked = occupancy.iter_layer(layer).find_map(|occ| {
                if occ.entity_id == ctx.attacker.stable_id {
                    return None;
                }
                ctx.entities
                    .owner_with_slot_hint(occ.slot, occ.entity_id)
                    .filter(|&owner| !ctx.is_ally_owner_direct(owner))
                    .map(|_| (occ.slot, occ.entity_id))
            });
            debug_assert_eq!(
                offered.map(|(_, id)| id),
                checked.map(|(_, id)| id),
                "single_non_ally target_edges fast path disagreed with live owner walk at ({rx}, {ry})"
            );
        }
        if cfg!(debug_assertions) && crate::sim::live_read_check_enabled() {
            let full = walk_cell_list(ctx, state, rx, ry, layer);
            assert!(
                offered.map(|(_, id)| id) == full,
                "the target-grid walk disagrees with the full walk at ({rx}, {ry})"
            );
        }
        return offered;
    }
    // When high bridges are present, run the zone query before filtering allies
    // so broken-bridge lookups preserve fallback-cell stamp order. Otherwise
    // skip zone queries on all-allied cells.
    if !zone_is_pure && zone_rejects() {
        return None;
    }
    let offered = occupancy.iter_layer(layer).find_map(|occ| {
        if occ.entity_id == ctx.attacker.stable_id {
            return None;
        }
        ctx.entities
            .owner_with_slot_hint(occ.slot, occ.entity_id)
            .filter(|&owner| !ctx.is_ally_owner_direct(owner))
            .map(|_| (occ.slot, occ.entity_id))
    });
    if zone_is_pure && offered.is_some() && zone_rejects() {
        return None;
    }
    if cfg!(debug_assertions) && crate::sim::live_read_check_enabled() {
        let full = walk_cell_list(ctx, state, rx, ry, layer);
        assert!(
            offered.map(|(_, id)| id) == full,
            "the owner-column walk disagrees with the full walk at ({rx}, {ry})"
        );
    }
    offered
}

/// The cell walk itself (`0x006F8A17..0x006F8BE0`) over `layer`'s list at
/// (`rx`, `ry`), reading each member's record: what it holds when it stops or
/// runs out, if [`ScanContext::offers`] passes it.
fn walk_cell_list(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    rx: u16,
    ry: u16,
    layer: MovementLayer,
) -> Option<u64> {
    let terrain = ctx
        .fire_world
        .into_iter()
        .flat_map(|world| world.terrain_members_at((rx, ry)));
    let mut held = None;
    for member in ctx.cells.cell_objects(rx, ry, layer, terrain) {
        let CellObjectMember::Entity(id) = member else {
            // `0x006F8A2A`: not a Techno.
            held = None;
            continue;
        };
        if id == ctx.attacker.stable_id {
            continue;
        }
        let Some((candidate, candidate_core)) = ctx.entities.get_with_core(id) else {
            continue;
        };
        held = Some(candidate);
        if ctx.cell_walk_stops_at(state, candidate, candidate_core.health()) {
            break;
        }
    }
    held.filter(|held| ctx.offers(state, held))
        .map(GameEntity::stable_id)
}

/// Evaluate-candidate distance cutoff: a positive range refuses a candidate
/// farther than `range`; any other range refuses none.
///
/// Uses an exact squared-distance fast accept/reject bracket around the
/// 14-bit approximate square-root table so ~99.8% of candidates settle in
/// integer arithmetic without touching the 64 KB lookup table, falling back to
/// exact `cutoff_distance` inside the narrow boundary shell.
#[inline]
fn candidate_beyond_cutoff(
    scanner: DriveCoord,
    candidate: DriveCoord,
    candidate_high_flying: bool,
    range: i32,
) -> bool {
    if range <= 0 {
        return false;
    }
    let dx = scanner.x.wrapping_sub(candidate.x);
    let dy = scanner.y.wrapping_sub(candidate.y);
    let dz = if candidate_high_flying {
        0
    } else {
        scanner.z.wrapping_sub(candidate.z)
    };
    let ax = dx.unsigned_abs();
    let ay = dy.unsigned_abs();
    let az = dz.unsigned_abs();
    if (ax | ay | az) < (1u32 << 25) {
        let sum = u64::from(ax) * u64::from(ax)
            + u64::from(ay) * u64::from(ay)
            + u64::from(az) * u64::from(az);
        let r = range as u64;
        // Truncated approximate root is always <= exact sqrt(sum), so
        // `sum <= r^2` guarantees `cutoff_distance <= range`.
        if sum <= r * r {
            debug_assert!(!(cutoff_distance(scanner, candidate, candidate_high_flying) > range));
            return false;
        }
        // Relative downward error of the 14-bit root table plus f32 chop and
        // truncation is strictly below 2^-12 + 1 lepton; outside `r_hi^2`,
        // `cutoff_distance > range` is guaranteed.
        let r_hi = r + (r >> 11) + 3;
        if r_hi < (1u64 << 31) && sum >= r_hi * r_hi {
            debug_assert!(cutoff_distance(scanner, candidate, candidate_high_flying) > range);
            return true;
        }
    }
    cutoff_distance(scanner, candidate, candidate_high_flying) > range
}

/// The cutoff distance between the candidate's and scanner's coordinates:
/// planar 2-D when the candidate is high-flying, 3-D otherwise.
#[inline]
fn cutoff_distance(scanner: DriveCoord, candidate: DriveCoord, candidate_high_flying: bool) -> i32 {
    if candidate_high_flying {
        crate::util::native_x87::distance_3d_leptons(
            [scanner.y, scanner.x, 0],
            [candidate.y, candidate.x, 0],
        )
    } else {
        crate::util::native_x87::distance_3d_leptons(
            [scanner.x, scanner.z, scanner.y],
            [candidate.x, candidate.z, candidate.y],
        )
    }
}

/// Fast underground height check (`current_fly_height < -20`) reusing an
/// already-computed world XY and real-cell index when available.
#[inline]
fn candidate_is_underground(
    candidate: &GameEntity,
    on_bridge: bool,
    candidate_xy: [i32; 2],
    candidate_cell_real: Option<usize>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let Some(z) = candidate.position.exact_z_leptons() else {
        return false;
    };
    if !on_bridge && let (Some(terrain), Some(idx)) = (terrain, candidate_cell_real) {
        let height = if let Some(level) = terrain.uniform_flat_level() {
            z.wrapping_sub(crate::util::lepton::flat_ground_height_leptons(level))
        } else {
            let (level, slope_type) =
                terrain.native_cell_ground_fields(NativeCellIdentity::Real(idx));
            match crate::util::lepton::ground_height_leptons(
                level,
                slope_type,
                candidate_xy[0],
                candidate_xy[1],
            ) {
                Ok(ground) => z.wrapping_sub(ground),
                Err(_) => crate::sim::movement::ground_pose::height_at_z(z, 0, false),
            }
        };
        debug_assert_eq!(
            height,
            crate::sim::movement::air_movement::current_fly_height(candidate, false, Some(terrain)),
            "candidate_is_underground fast path disagreed with current_fly_height"
        );
        return height < -20;
    }
    crate::sim::movement::air_movement::current_fly_height(candidate, on_bridge, terrain) < -20
}

/// G12's test of a candidate against the scanner's zone ([`evaluate_candidate`]).
/// A zone lookup that answers `None` admits, as G12 notes.
///
/// Once Phobos plays, its hook `TechnoClass_EvaluateObject_MapZone` (0x6F7E47,
/// `src/Ext/Techno/Hooks.TargetEvaluation.cpp` at Phobos c783774a) replaces the
/// stock test (`0x006F7E47..0x006F7EA1`) with `TechnoExt::AllowedTargetByZone`
/// (`src/Ext/Techno/Body.cpp`, given arg6 as the scanner's zone) and resumes at
/// `0x006F7EA2` to keep the candidate, `0x006F894F` to refuse it. Its
/// `TargetZoneScanType` is the scanner type's, which the hook
/// `TechnoClass_GreatestThreat_MapZoneSetContext` (0x6F9C67) stores as the walk
/// over every object starts: the one walk with a zone (`PUSH ECX @
/// 0x006F9D69`), so an aircraft scanner, which Phobos admits at once, never
/// reaches it. Phobos looks the candidate's zone up at the cell of its Location
/// (vt+0x1B8, `0x0041BEA0`), not of its GetCoords: for a building, its
/// top-left cell instead of its centre.
fn zone_admits(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_on_bridge: bool,
    scanner_zone: Option<u32>,
    weapon_index: i32,
) -> bool {
    // `AllowedTargetByZone` admits at once when the scanner's own zone lookup
    // answers -1; VERA's `None` is that case.
    let Some(scanner_zone) = scanner_zone else {
        return true;
    };
    let zone_at = |(x, y): (i16, i16)| {
        ctx.zone_grid.zip(ctx.terrain).and_then(|(zones, terrain)| {
            zones.get_zone_id_native(
                terrain,
                (x as u16, y as u16),
                ctx.attacker_obj.movement_zone,
                candidate_on_bridge,
            )
        })
    };
    if !ctx.rules.phobos() {
        let coords = object_get_coords(candidate, candidate_on_bridge, ctx.terrain);
        let cell = (
            lepton_to_cell_packed(coords.x),
            lepton_to_cell_packed(coords.y),
        );
        return zone_at(cell).is_none_or(|zone| zone == scanner_zone);
    }
    let scan_type = ctx.attacker_obj.target_zone_scan_type;
    if scan_type == TargetZoneScanType::Any {
        return true;
    }
    let location = coord_cell(position_world_coord(&candidate.position));
    zone_at(location).is_none_or(|zone| zone == scanner_zone)
        || scan_type == TargetZoneScanType::InRange
            && reaches_from_nearby_cell(ctx, candidate, candidate_on_bridge, location, weapon_index)
}

/// `AllowedTargetByZone`'s `inrange` arm for a candidate in another zone
/// ([`zone_admits`]): `MapClass::NearByLocation` (FNPC, `0x0056DC20`) from the
/// cell of the candidate's Location with the scanner type's SpeedType and
/// MovementZone, no zone, 1x1, overlay cells refused, bridge cells unless the
/// SpeedType is Float and no cell to be near. From that cell's
/// GetCoordsWithBridge, the selected weapon's own `Range` must reach the
/// candidate's vt+0x58 coordinate (Object `0x00410540` forwards GetCoords):
/// YRpp's `DistanceFromSquared` ([`ProjectileCoord::distance_from_squared`])
/// against the range squared, in doubles. Phobos selects the weapon again; it
/// is G1's choice.
fn reaches_from_nearby_cell(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_on_bridge: bool,
    (x, y): (i16, i16),
    weapon_index: i32,
) -> bool {
    // VERA-internal: only unit tests of the walk run without a world, and the
    // gate stays off there, as without a zone grid.
    let Some(world) = ctx.fire_world else {
        return true;
    };
    let speed_type = ctx.attacker_obj.speed_type;
    let args = NearbyArgs {
        allow_bridge_cells: speed_type != SpeedType::Float,
        options: NearbySearchOptions {
            reject_any_overlay: true,
        },
        ..NearbyArgs::plain(
            PassabilityArgs {
                speed_type,
                required_zone_id: None,
                movement_zone: ctx.attacker_obj.movement_zone,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        )
    };
    // `CellStruct::Empty`, (0, 0), is no cell, and `MapClass::TryGetCellAt`
    // has none off the map.
    let Some(cell) = world
        .nearby_passable_cell((i32::from(x), i32::from(y)), args)
        .filter(|&cell| cell != (0, 0))
        .map(|(x, y)| get_cellclass_fallback(ctx.terrain, i32::from(x), i32::from(y)))
        .filter(|cell| matches!(cell, CellRef::Real(_)))
    else {
        return false;
    };
    // Phobos reads the slot's WeaponType without a null check; a slot with no
    // weapon (a map type without one) faults while reading `Range`. VERA
    // models that missing WeaponType as a zero range instead: every
    // non-coincident target is refused, and the scan carries on. A negative
    // index is the separate `SelectWeapon` refusal Phobos returns before the
    // dereference.
    if weapon_index < 0 {
        return false;
    }
    let range = get_weapon_against(
        ctx.scanner,
        ctx.attacker_obj,
        weapon_index,
        ctx.entities,
        ctx.rules,
        ctx.interner,
        Some(super::TargetKind::Entity(candidate.stable_id())),
    )
    .map_or(0.0, |weapon| f64::from(weapon.range_leptons));
    let target = object_get_coords(candidate, candidate_on_bridge, ctx.terrain);
    let distance_squared = cell_ref_target_coord(ctx.terrain, &cell)
        .distance_from_squared(ProjectileCoord::new(target.x, target.y, target.z));
    distance_squared <= range * range
}

/// Candidate facts carried across the admission → scoring boundary of
/// [`evaluate_candidate`]. Every admission gate has already passed before this
/// record is constructed; [`score_admitted_candidate`] only scores it (and
/// runs the post-quarry Phobos mind-control / avoidance hooks).
struct AdmittedCandidate<'a> {
    candidate: &'a GameEntity,
    candidate_slot: Option<crate::sim::entity_store::EntitySlot>,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_health: super::Health,
    candidate_mission: crate::sim::mission::MissionCom,
    candidate_obj: &'a ObjectType,
    candidate_xy: [i32; 2],
    candidate_coords_cache: Option<DriveCoord>,
    selected_owned: Option<SelectedWeapon<'a>>,
    selected_from_ctx: Option<&'a SelectedWeapon<'a>>,
    building: bool,
}

impl<'a> AdmittedCandidate<'a> {
    fn selected(&self) -> Option<&SelectedWeapon<'a>> {
        self.selected_from_ctx.or(self.selected_owned.as_ref())
    }
}

/// Resolved G1 weapon choice for a candidate before G2b..G27 admission gates.
struct CandidateWeaponChoice<'a> {
    weapon_index: i32,
    selected_owned: Option<SelectedWeapon<'a>>,
    selected_from_ctx: Option<&'a SelectedWeapon<'a>>,
    cell_land_type: Option<u8>,
}

impl<'a> CandidateWeaponChoice<'a> {
    fn selected(&self) -> Option<&SelectedWeapon<'a>> {
        self.selected_from_ctx.or(self.selected_owned.as_ref())
    }
}

/// `TechnoClass::Evaluate_Candidate @ 0x006F7CA0` — the gate ladder, in native
/// order, followed by the score.
///
/// Returns the candidate's score, or `None` for a rejection. Integer native
/// scores are exact in the `f64` the scan compares; Phobos' threat score keeps
/// its C++ `double` arithmetic.
/// Gate labels below are the ones used in the mapping of this function. The
/// mask ([`ScanContext::mask`]) and the walk's flags word decide the class
/// gate and the quarry gates; see [`threat_mask`].
fn evaluate_candidate(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidate: &GameEntity,
    candidate_slot: Option<crate::sim::entity_store::EntitySlot>,
) -> Option<f64> {
    let admitted = admit_candidate(ctx, state, walk, candidate, candidate_slot)?;
    score_admitted_candidate(ctx, state, walk, admitted)
}

/// Admission half of `Evaluate_Candidate` (G1..G27 + Firestorm webbing).
/// Preserves the exact native gate, side-effect (`GetFireError`, `NativeCellQuery`,
/// `met_idle_disguise`, AI disguise detection roll) and short-circuit order.
fn admit_candidate<'a>(
    ctx: &'a ScanContext<'a>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidate: &'a GameEntity,
    candidate_slot: Option<crate::sim::entity_store::EntitySlot>,
) -> Option<AdmittedCandidate<'a>> {
    let candidate_obj = ctx.interner.object_type(candidate.type_ref(), ctx.rules)?;
    let candidate_slot = candidate_slot.or_else(|| {
        ctx.entities
            .get_in_hot_slot(candidate.stable_id())
            .map(|(slot, _)| slot)
    });
    let (candidate_core, candidate_mission) = candidate_slot
        .map_or_else(Default::default, |slot| {
            (ctx.entities.core_at(slot), ctx.entities.mission_at(slot))
        });
    let candidate_status = candidate_core.status();
    let candidate_health = candidate_core.health();
    // Phobos `ScriptExt::EvaluateObjectWithMask`'s `[AITargetTypes]` arm: a
    // type-list action admits only the named types and ignores the mask and
    // the random wrapper's stored index.
    if let Some(list_index) = ctx.attacker.scan_mission.phobos_target_list() {
        let list = ctx.rules.ai_target_types().get(list_index)?;
        if !list
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&candidate_obj.id))
        {
            return None;
        }
    }

    let weapon = select_candidate_weapon(
        ctx,
        state,
        candidate,
        candidate_status,
        candidate_health,
        candidate_obj,
    );
    let (candidate_xy, candidate_cell_real_present) = admit_weapon_and_state_gates(
        ctx,
        state,
        candidate,
        candidate_core,
        candidate_status,
        candidate_health,
        candidate_mission,
        candidate_obj,
        &weapon,
    )?;
    let candidate_coords_cache = admit_spatial_allegiance_and_range_gates(
        ctx,
        state,
        walk,
        candidate,
        candidate_status,
        candidate_health,
        candidate_obj,
        &weapon,
        candidate_xy,
        candidate_cell_real_present,
    )?;
    let building = candidate.category().is_structure();
    // Phobos `TechnoClass_CanAutoTarget_AttackNoThreatBuildings`
    // (`0x6F85CF`, `Ext/Techno/Hooks.cpp:1848-1858`): the weapon's nullable
    // `AttackNoThreatBuildings=` (else the human/AI `[General]` pair) jumps
    // past G24's whole reject, straight to the accept tail; it also admits a
    // building with no current weapon at all. Off unless Phobos plays.
    let attack_no_threat_buildings = ctx.rules.phobos()
        && weapon.selected().map_or_else(
            || {
                if ctx.standing.human {
                    ctx.rules.phobos_globals.auto_target_no_threat_buildings
                } else {
                    ctx.rules.phobos_globals.auto_target_ai_no_threat_buildings
                }
            },
            |selected| {
                selected
                    .weapon
                    .phobos_attack_no_threat_buildings(ctx.rules, ctx.standing.human)
            },
        );
    if !admit_target_policy_and_layer_gates(
        ctx,
        state,
        walk,
        candidate,
        candidate_slot,
        candidate_status,
        candidate_health,
        candidate_obj,
        candidate_xy,
        candidate_cell_real_present,
        building,
        attack_no_threat_buildings,
    ) {
        return None;
    }

    Some(AdmittedCandidate {
        candidate,
        candidate_slot,
        candidate_status,
        candidate_health,
        candidate_mission,
        candidate_obj,
        candidate_xy,
        candidate_coords_cache,
        selected_owned: weapon.selected_owned,
        selected_from_ctx: weapon.selected_from_ctx,
        building,
    })
}

/// G1 — select the weapon this attacker would use against `candidate`.
/// Resolves the native selection without the legacy partial fire-error filter;
/// G2b in [`admit_weapon_and_state_gates`] owns the full native probe.
fn select_candidate_weapon<'a>(
    ctx: &'a ScanContext<'a>,
    state: &mut ScanState,
    candidate: &GameEntity,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_health: super::Health,
    candidate_obj: &ObjectType,
) -> CandidateWeaponChoice<'a> {
    let (weapon_index, selected_owned, cell_land_type) = if let Some((index, _)) = &ctx.fixed_weapon
    {
        #[cfg(debug_assertions)]
        {
            let check_facts = techno_target_facts(
                candidate,
                ctx.entities.cloak(candidate.stable_id()),
                candidate_status,
                candidate_obj,
                ctx.terrain,
                ctx.is_ally(state, candidate),
                ctx.frame,
                ctx.rules,
                ctx.interner,
            )
            .with_health(candidate_health.current());
            let target = Some(super::TargetKind::Entity(candidate.stable_id()));
            let check_index = {
                let world = ctx.fire_world.map(|world| WeaponSelectionWorld {
                    houses: world.houses,
                    bombs: world.bombs,
                    occupancy: Some(world.occupancy),
                });
                what_weapon_should_i_use_with_world(
                    ctx.rules,
                    ctx.scanner,
                    ctx.entities,
                    ctx.terrain,
                    world.as_ref(),
                    ctx.fire_world.map(|world| world.alliances),
                    ctx.interner,
                    ctx.attacker_obj,
                    &ctx.scanner_facts,
                    Some(&check_facts),
                    |slot| {
                        get_weapon_against(
                            ctx.scanner,
                            ctx.attacker_obj,
                            slot,
                            ctx.entities,
                            ctx.rules,
                            ctx.interner,
                            target,
                        )
                    },
                )
            };
            debug_assert_eq!(
                *index, check_index,
                "fixed_weapon_index_for_target disagreed with what_weapon_should_i_use"
            );
        }
        (*index, None, None)
    } else {
        let scanner_facts = &ctx.scanner_facts;
        let candidate_facts = techno_target_facts(
            candidate,
            ctx.entities.cloak(candidate.stable_id()),
            candidate_status,
            candidate_obj,
            ctx.terrain,
            ctx.is_ally(state, candidate),
            ctx.frame,
            ctx.rules,
            ctx.interner,
        )
        .with_health(candidate_health.current());
        let cell_land = match candidate_facts {
            crate::sim::combat::combat_weapon::TargetFacts::Techno { cell_land_type, .. } => {
                Some(cell_land_type)
            }
            _ => None,
        };
        // G1 `0x006F7CBE..0x006F7CD5`: SelectWeapon's index always answers, and
        // GetWeapon of it may hold no weapon — an unarmed scanner (a map type
        // without a weapon; retail engineers and spies carry kit weapons). The
        // ladder below carries such a scanner on instead of refusing its
        // candidates: `test ebp,ebp ; je 0x6f7d55 @ 0x006F7D19` skips the verses
        // gate, and G13's zero-range arm asks `Is_Armed` separately
        // (`0x006F817A..0x006F8198`). A weapon whose warhead section is missing
        // (`resolve_weapon_index` answers `None`) takes the same null-weapon
        // path. Native tests a null WeaponType apart from its slot elsewhere (the
        // candidate's current weapon, `0x006F85D3..0x006F85DD`), so the pair can
        // diverge only on that data error.
        let target = Some(super::TargetKind::Entity(candidate.stable_id()));
        let selection_world = ctx.fire_world.map(|world| WeaponSelectionWorld {
            houses: world.houses,
            bombs: world.bombs,
            occupancy: Some(world.occupancy),
        });
        let weapon_index = if let Some(slots) = &ctx.slot_weapons {
            what_weapon_should_i_use_with_world(
                ctx.rules,
                ctx.scanner,
                ctx.entities,
                ctx.terrain,
                selection_world.as_ref(),
                ctx.fire_world.map(|world| world.alliances),
                ctx.interner,
                ctx.attacker_obj,
                scanner_facts,
                Some(&candidate_facts),
                |index| {
                    if let Some(entry) = usize::try_from(index).ok().and_then(|i| slots.get(i)) {
                        entry.as_ref().and_then(|(weapon, _)| *weapon)
                    } else {
                        weapon_record_against(
                            ctx.scanner,
                            ctx.attacker_obj,
                            index,
                            ctx.entities,
                            ctx.rules,
                            ctx.interner,
                            target,
                        )
                        .and_then(|record| record.weapon(ctx.rules))
                    }
                },
            )
        } else {
            what_weapon_should_i_use_with_world(
                ctx.rules,
                ctx.scanner,
                ctx.entities,
                ctx.terrain,
                selection_world.as_ref(),
                ctx.fire_world.map(|world| world.alliances),
                ctx.interner,
                ctx.attacker_obj,
                scanner_facts,
                Some(&candidate_facts),
                |index| {
                    weapon_record_against(
                        ctx.scanner,
                        ctx.attacker_obj,
                        index,
                        ctx.entities,
                        ctx.rules,
                        ctx.interner,
                        target,
                    )
                    .and_then(|record| record.weapon(ctx.rules))
                },
            )
        };
        let owned_selected =
            if ctx.slot_weapons.is_some() && usize::try_from(weapon_index).is_ok_and(|i| i < 2) {
                None
            } else {
                weapon_record_against(
                    ctx.scanner,
                    ctx.attacker_obj,
                    weapon_index,
                    ctx.entities,
                    ctx.rules,
                    ctx.interner,
                    target,
                )
                .and_then(|record| selected_weapon(ctx.rules, weapon_index, record))
            };
        (weapon_index, owned_selected, cell_land)
    };
    let selected_from_ctx = match &ctx.fixed_weapon {
        Some((_, fixed)) => fixed.as_ref(),
        None => match (&ctx.slot_weapons, usize::try_from(weapon_index).ok()) {
            (Some(slots), Some(slot)) if slot < 2 => slots[slot]
                .as_ref()
                .and_then(|(_, selected)| selected.as_ref()),
            _ => None,
        },
    };
    CandidateWeaponChoice {
        weapon_index,
        selected_owned,
        selected_from_ctx,
        cell_land_type,
    }
}

/// G2b (`GetFireError`), G3 (`VhpScan::Strong`), G4 (verses floor),
/// `LandTargeting=2`, G6 (health/dying/limbo), G7 (cloak), NPatch
/// invulnerability, G8 (playfield), `no_threat`, underground height, and
/// in-transport gates. Returns `(candidate_xy, candidate_cell_real_present)`
/// for reuse by subsequent spatial and scoring phases.
#[allow(clippy::too_many_arguments)]
fn admit_weapon_and_state_gates(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    candidate: &GameEntity,
    candidate_core: crate::sim::entity_store::HotCore,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_health: super::Health,
    candidate_mission: crate::sim::mission::MissionCom,
    candidate_obj: &ObjectType,
    weapon: &CandidateWeaponChoice<'_>,
) -> Option<([i32; 2], bool)> {
    let selected = weapon.selected();
    // G2b — GetFireError without range, immediately after SelectWeapon
    // (6F7CDB..6F7CF1). Its native cell getters can move the shared dummy even
    // when a later eligibility gate rejects this candidate. It is not a pure
    // predicate that can be deferred until after those gates or G27. A mask
    // with `0x18200` (Capturable, occupants, NeedsEngineer) skips it
    // (`0x006F7CD7`). The probe asks SelectWeapon's index whatever GetWeapon
    // holds (`push ebx @ 0x006F7CE4`): GetFireError's own no-weapon term
    // (`0x006FC31C`) answers CANT, which this reject does not take.
    if ctx.mask & 0x18200 == 0
        && let Some(world) = ctx.fire_world
    {
        let subject = world.fire_subject(
            ctx.rules,
            ctx.fog,
            ctx.scanner,
            ctx.attacker_obj,
            super::TargetKind::Entity(candidate.stable_id()),
            weapon.weapon_index,
        );
        let firer = state
            .probe_firer
            .get_or_insert_with(|| subject.firer_part_with_slot(Some(ctx.scanner_slot)));
        let victim = super::fire_error_world::ResolvedTarget::actor(
            candidate,
            candidate_core,
            candidate_mission,
            Some(candidate_obj),
        );
        if subject.fire_against(firer, victim, selected, false)
            == super::fire_error::FireError::Illegal
        {
            return None;
        }
    }

    // G3 sits between the fire-error probe and the verses gate.
    if ctx.attacker_obj.vhp_scan == VhpScan::Strong {
        let candidate_estimated_health = ctx
            .entities
            .estimated_health(candidate.stable_id())
            .map_or(candidate_health.current(), |est| est.get());
        if rejects_vhp_candidate(ctx.attacker_obj.vhp_scan, candidate_estimated_health) {
            return None;
        }
    }
    // G4 `0x006F7D19..0x006F7D4F`: a scanner with no weapon in the selected
    // slot skips the floor test (`test ebp,ebp ; je 0x6f7d55 @ 0x006F7D1B`).
    if let Some(selected) = selected
        // Ares10054270 replaces only the native numeric floor; a missing
        // selected weapon still skips this gate as in the original caller.
        && !selected
            .warhead
            .interaction(crate::sim::shield::warhead_armor_for_target(
                ctx.interner,
                ctx.rules,
                candidate,
                &selected.warhead,
            ))
            .can_passively_acquire()
    {
        return None;
    }

    // `0x006F7D55..0x006F7D82`: a `LandTargeting=2` scanner (`+0x604`; on
    // retail only the Boomer) refuses a candidate low enough to count as on
    // the floor (vt+0x50, [`is_low_flying`]) whose Cell (vt+0x1BC) is not
    // Water (`+0xEC`); Beach counts as land. An explicit order, retaliation
    // (`ShouldRetaliate @ 0x007087C0`, which asks no candidate gate) or another
    // team member's quarry can still send it at land.
    //
    // [`is_low_flying`]: crate::sim::movement::air_movement::is_low_flying
    if ctx.attacker_obj.land_targeting == 2
        && crate::sim::movement::air_movement::is_low_flying(
            candidate,
            candidate_status,
            ctx.terrain,
            Some((ctx.rules, ctx.interner)),
        )
    {
        let cell_land_type = weapon.cell_land_type.unwrap_or_else(|| {
            ctx.terrain
                .and_then(|grid| grid.hot_cell_at(candidate.position.rx(), candidate.position.ry()))
                .map_or(
                    crate::rules::terrain_rules::LandType::Clear.as_index(),
                    |cell| cell.land_type,
                )
        });
        if cell_land_type != crate::rules::terrain_rules::LandType::Water.as_index() {
            return None;
        }
    }

    // G6 — `InLimbo`/`Health == 0`. Actual retained Cell lists and separate
    // airborne registrations are not filtered or reconstructed from these
    // facts; eligibility belongs to this receiver.
    if candidate_health.current() == 0 || candidate_status.is_dying() || candidate_status.in_limbo()
    {
        return None;
    }

    // G7 — cloak gate: a fully cloaked candidate is illegal unless the
    // attacker's house holds a sensor on the candidate's center cell or owns it.
    if crate::sim::cloak_disguise::cloak_rejects_candidate(
        ctx.entities
            .cloak(candidate.stable_id())
            .is_some_and(|cloak| cloak.is_fully_cloaked()),
        ctx.fog.is_some_and(|fog_state| {
            let coords = object_get_coords(candidate, candidate_status.on_bridge(), ctx.terrain);
            fog_state.has_sensor_for_house(
                ctx.attacker.owner,
                lepton_to_cell(coords.x) as u16,
                lepton_to_cell(coords.y) as u16,
            )
        }),
        candidate.owner() == ctx.attacker.owner,
    ) {
        return None;
    }

    if ctx.rules.npatch_fixes() && ctx.mask & 0x18200 == 0 {
        let frame = ctx.fire_world.map_or(0, |world| world.binary_frame());
        if crate::sim::superweapon::invulnerability::is_invulnerable(
            ctx.entities.invulnerability(candidate.stable_id()).as_ref(),
            frame,
        ) {
            return None;
        }
    }

    // G8 — represented-in-playfield gate.
    if ctx.require_playfield_membership && !candidate_status.in_playfield() {
        return None;
    }

    if crate::sim::mission::control::current_control(ctx.rules, &candidate_mission)
        .is_some_and(|entry| entry.no_threat)
    {
        return None;
    }

    // Compute candidate world XY and real-cell identity once and reuse across
    // the underground height gate, distance cutoff, bridge layer gate, and
    // threat scoring.
    let candidate_xy = position_world_xy(&candidate.position);
    let candidate_cell_real = ctx.terrain.and_then(|terrain| {
        NativeCellQuery::canonical(terrain).find_world(candidate_xy[0], candidate_xy[1])
    });

    if candidate_is_underground(
        candidate,
        candidate_status.on_bridge(),
        candidate_xy,
        candidate_cell_real,
        ctx.terrain,
    ) {
        return None;
    }

    if candidate.has_attachments() && candidate.passenger_role().is_inside_transport() {
        return None;
    }

    Some((candidate_xy, candidate_cell_real.is_some()))
}

fn resolve_candidate_coords(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_xy: [i32; 2],
    cache: &mut Option<DriveCoord>,
) -> DriveCoord {
    *cache.get_or_insert_with(|| {
        let [x, y] = if candidate.category().is_structure() {
            object_center_xy(candidate)
        } else {
            candidate_xy
        };
        let z = candidate.position.exact_z_leptons().unwrap_or_else(|| {
            object_world_z_leptons(candidate, candidate_status.on_bridge(), ctx.terrain)
        });
        DriveCoord { x, y, z }
    })
}

fn candidate_high_flying(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_cell_real_present: bool,
) -> bool {
    if !candidate.category().is_aircraft() {
        if !candidate_status.cell_marked() {
            return false;
        }
        if !candidate_status.on_bridge()
            && let Some(terrain) = ctx.terrain
            && candidate_cell_real_present
        {
            let Some(z) = candidate.position.exact_z_leptons() else {
                return false;
            };
            let threshold = crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32;
            if (0..threshold).contains(&z) && terrain.level_span_min() >= 0 {
                debug_assert!(!crate::sim::movement::air_movement::is_high_flying(
                    candidate,
                    candidate_status,
                    Some(terrain),
                    Some((ctx.rules, ctx.interner)),
                ));
                return false;
            }
            if let Some(level) = terrain.uniform_flat_level() {
                let high = z
                    .wrapping_sub(crate::util::lepton::flat_ground_height_leptons(level))
                    >= threshold;
                debug_assert_eq!(
                    high,
                    crate::sim::movement::air_movement::is_high_flying(
                        candidate,
                        candidate_status,
                        Some(terrain),
                        Some((ctx.rules, ctx.interner)),
                    )
                );
                return high;
            }
        }
    }
    crate::sim::movement::air_movement::is_high_flying(
        candidate,
        candidate_status,
        ctx.terrain,
        Some((ctx.rules, ctx.interner)),
    )
}

/// G12 (movement zone), G10/G11 (ally arm and self), HarvesterImmune /
/// NoHarvesterAutoAttack, and G13 (range cutoff / `InRange`). Returns
/// `Some(candidate_coords_cache)` when admitted.
#[allow(clippy::too_many_arguments)]
fn admit_spatial_allegiance_and_range_gates(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidate: &GameEntity,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_health: super::Health,
    candidate_obj: &ObjectType,
    weapon: &CandidateWeaponChoice<'_>,
    candidate_xy: [i32; 2],
    candidate_cell_real_present: bool,
) -> Option<Option<DriveCoord>> {
    let selected = weapon.selected();
    // G12 — the movement-zone gate, `0x006F7E32`-`0x006F7E9C`, in its native
    // slot (between the in-transport reject and the ally arm).
    //
    // `MOV EBP,[ESP+0x54]` reads arg6; `CMP EBP,-0x1 ; JZ 0x006F7EA2` skips the
    // whole block when the caller passed `-1`, which every ring-walk callsite
    // does. Otherwise the candidate's coords are converted to a cell
    // (`CALL [vt+0x48] @ 0x006F7E2D`, `SAR EAX,0x8` twice) and
    // `MapClass::GetZoneID(that cell, ATTACKER type +0x5B4, candidate +0x8C)`
    // at `0x006F7E7E`-`0x006F7E95` must equal arg6, or `JNZ 0x006F894F` rejects.
    // Note both zone lookups use the ATTACKER's `MovementZone=`; only the
    // bridge-resolution flag differs — a literal `1` for the scanner's own cell
    // (`PUSH 0x1 @ 0x006F8E73`), the candidate's own on-bridge byte here
    // (`MOV CL,[ESI+0x8c] @ 0x006F7E5B`, `PUSH ECX @ 0x006F7E77`).
    //
    // The player-visible effect is that a hunting unit will not commit to a
    // victim across water, up a cliff, or in a disconnected pocket: it picks
    // something it can actually walk to, or nothing.
    //
    // VERA-internal, gamemd has no equivalent: a `None` from either lookup
    // leaves the gate off rather than rejecting. `ZoneGrid`'s exact GetZoneID
    // surface refuses a non-square or topology-less grid instead of performing
    // native's unchecked read, and `zone_grid` is `None` in headless fixtures
    // with no map. Trigger: unit tests and any map whose resolved terrain is
    // not square. Player effect in production: none — `rebuild_zone_grid_full`
    // always builds from resolved terrain. Frequency: nil in a real match.
    //
    // Once Phobos plays, its test replaces the stock one ([`zone_admits`]).
    if let Some(scanner_zone) = walk.zone
        && !zone_admits(
            ctx,
            candidate,
            candidate_status.on_bridge(),
            Some(scanner_zone),
            weapon.weapon_index,
        )
    {
        return None;
    }

    // G10/G11 — the ally arm ([`ScanContext::ally_arm_refuses`]), then the
    // self test (`0x006F8001`). A healer (retail: an IFV carrying an engineer,
    // `[FV] Weapon2=RepairBullet`) takes a damaged ally.
    //
    // The shared owner above keeps AttackFriendlies and Psycho distinct:
    // Psycho bypasses this candidate ally arm, but the cell walk's later
    // offer still refuses an ally unless a separate native condition admits it.
    if ctx.ally_arm_refuses(
        state,
        candidate,
        candidate_status,
        candidate_health,
        candidate_obj,
        selected.map(|selected| selected.warhead),
    ) || candidate.stable_id() == ctx.attacker.stable_id
    {
        return None;
    }

    // The HarvesterImmune gate (`0x006F8009..0x006F8047`), in its native
    // slot between the self test (`0x006F8001`) and the distance cutoff
    // (`0x006F8049`). While Scenario+0 bit `0x800` is set, a candidate whose
    // TechnoType is in Rules' `HarvesterUnit=` list (`+0xB3C`, filled at
    // `0x0066F973`) is refused — native compares the type pointers, which
    // the interner-id comparison mirrors, so only the listed Vehicle types
    // ever match. Campaign sets the bit from the map's `[SpecialFlags]
    // HarvesterImmune=` (`0x006B8EBF..0x006B8ED7`); a nonzero game mode
    // replaces it with the session's Harvester Truce (`0x005E7495..0x005E74D4`
    // staging, `0x00687C16..0x00687C29` copy), which skirmish always leaves
    // off (`0x006AD89D` clears the byte).
    if ctx.harvester_immune && ctx.harvester_unit_ids.contains(&candidate.type_ref()) {
        return None;
    }
    // VERA: No Harvester Auto-Attack (`docs/en/no-harvester-auto-attack.md`)
    // refuses its harvesters in the truce's slot, without the truce bit or
    // its area-damage skip (`0x00489710`), so they are left out of every scan
    // but still hurt.
    if ctx.no_harvester_auto_attack
        && ctx.fire_world.is_some_and(|world| {
            world
                .session
                .no_harvester_auto_attack_spares(candidate.category(), candidate_obj)
        })
    {
        return None;
    }

    let mut candidate_coords_cache: Option<DriveCoord> = None;
    let in_range = match ctx.range {
        ScanRange::Hard(range) => !candidate_beyond_cutoff(
            ctx.scanner_coords,
            resolve_candidate_coords(
                ctx,
                candidate,
                candidate_status,
                candidate_xy,
                &mut candidate_coords_cache,
            ),
            candidate_high_flying(
                ctx,
                candidate,
                candidate_status,
                candidate_cell_real_present,
            ),
            range,
        ),
        ScanRange::NoCutoff => true,
        ScanRange::CanFireAt => match (selected, ctx.scanner_armed) {
            (Some(selected), true) => match ctx.terrain {
                Some(terrain) => {
                    let cells = NativeCellQuery::canonical(terrain);
                    let target = super::in_range::RangeTarget::Techno(candidate, candidate_status);
                    let mut memo = super::in_range::RangeMemo::default();
                    let src = super::in_range::fire_source_for_target(
                        ctx.scanner,
                        ctx.scanner_status,
                        target,
                        selected.weapon,
                        &cells,
                        (ctx.rules, ctx.interner),
                        &mut memo,
                    )?;
                    super::in_range::compute_range_target(
                        ctx.scanner,
                        ctx.scanner_status,
                        src,
                        target,
                        selected.weapon,
                        ctx.rules,
                        ctx.interner,
                        &cells,
                        &ctx.los,
                        Some(ctx.entities),
                        &mut memo,
                    )
                }
                None => super::in_range::mapless_in_range(
                    ctx.scanner,
                    super::in_range::MaplessTarget::Techno(candidate),
                    selected.weapon,
                    ctx.rules,
                    ctx.interner,
                    Some(ctx.entities),
                ),
            },
            _ => {
                cutoff_distance(
                    ctx.scanner_coords,
                    resolve_candidate_coords(
                        ctx,
                        candidate,
                        candidate_status,
                        candidate_xy,
                        &mut candidate_coords_cache,
                    ),
                    candidate_high_flying(
                        ctx,
                        candidate,
                        candidate_status,
                        candidate_cell_real_present,
                    ),
                ) <= ctx
                    .attacker_obj
                    .guard_range
                    .map_or(0, |range| range.to_bits() >> 8)
            }
        },
    };
    in_range.then_some(candidate_coords_cache)
}

/// Campaign discovery, `InvisibleInGame`, class mask, `LegalTarget`, Ares
/// `CivilianEnemy`/`AutoRepel`, `MultiplayPassive`, G19 (`Insignificant`),
/// G20 (`VehicleThief` train), G21 (disguise + AI detection roll), mask
/// `0x100`/`0x200`, G24 (human building gate), Engineer gate, mask `0x40`,
/// G27 (bridge-layer mismatch), and Firestorm webbing gates.
#[allow(clippy::too_many_arguments)]
fn admit_target_policy_and_layer_gates(
    ctx: &ScanContext<'_>,
    state: &mut ScanState,
    walk: WalkArgs,
    candidate: &GameEntity,
    candidate_slot: Option<crate::sim::entity_store::EntitySlot>,
    candidate_status: crate::sim::entity_store::HotStatus,
    candidate_health: super::Health,
    candidate_obj: &ObjectType,
    candidate_xy: [i32; 2],
    candidate_cell_real_present: bool,
    building: bool,
    attack_no_threat_buildings: bool,
) -> bool {
    // `0x006F81BE..0x006F81F4`: in the campaign (`[0x00A8B238] == 0`), a
    // scanner whose owner is a human player (`IsHumanPlayer @ 0x0050B6F0`,
    // which there equals `standing.human`) passes over a candidate the current
    // house neither owns (`+0x41A`) nor has discovered (`+0x41B`), unless it
    // is an aircraft (WhatAmI 2): the player's units do not acquire enemies
    // in ground the player has not explored.
    if ctx.standing.human
        && ctx.standing.requires_player_discovery
        && !candidate.seldom.discovery.owned_by_current_house()
        && !candidate.seldom.discovery.discovered_by_current_house()
        && !candidate.category().is_aircraft()
    {
        return false;
    }

    // `0x006F81FA..0x006F8214`: an `InvisibleInGame=` building (`+0x1701`).
    if building && candidate_obj.invisible_in_game {
        return false;
    }

    // The class gate, `0x006F821A..0x006F824A`.
    if !threat_mask::admits_class(walk.flags, candidate.category(), || {
        vehicle_like(ctx, candidate, candidate_status, candidate_obj)
    }) {
        return false;
    }

    // TechnoClass::Evaluate_Candidate 0x006F8260..0x006F826E:
    // ObjectType+0x231 (LegalTarget) excludes a candidate before scoring.
    if !candidate_obj.legal_target {
        return false;
    }

    // Ares TechnoClass_CanAutoTargetObject_CivilianEnemy (Ares.dll 10049D00,
    // hook 0x6F826E): a `CivilianEnemy=` candidate, or one whose Techno
    // target the scanner's house is allied with while `[CombatDamage]
    // AutoRepel` (`PlayerAutoRepel` for a human scanner) is set, is an enemy:
    // the passive-house and Insignificant gates are skipped (`0x006F8483`).
    let considered_enemy = ctx.rules.ares()
        && (candidate_obj.techno_combat().combat().civilian_enemy()
            || (candidate_slot
                .map_or_else(
                    || ctx.entities.attack_target_of(candidate.stable_id()),
                    |slot| ctx.entities.attack_target_at(slot).target(),
                )
                .is_some_and(|target| match target {
                    super::TargetKind::Entity(id) => ctx
                        .entities
                        .get(id)
                        .is_some_and(|target| ctx.is_ally(state, target)),
                    _ => false,
                })
                && ctx
                    .rules
                    .ares_techno_combat()
                    .auto_repel(ctx.standing.human)));

    // `0x006F826E..0x006F835E`: outside the campaign, a `MultiplayPassive`
    // house's objects are off limits but for the building exception.
    let passive_owner = !considered_enemy
        && ctx.standing.respects_passive_houses
        && ctx.owner_is_passive(candidate);
    if passive_owner && !ctx.passive_building_exception(candidate, candidate_status, candidate_obj)
    {
        return false;
    }

    // G19 — `Insignificant=` (`+0x232`), `0x006F8364..0x006F847D`, on an
    // object neither mind-controlled (`+0x2C0`) nor permanently controlled
    // by the Psychic Dominator (`+0x2C4`): a building passes unless its owner is
    // `MultiplayPassive`, and the rest take the passive-house exception,
    // which only a building meets. Stock authors `Insignificant=yes` on 26
    // civilian vehicles (cars, buses, taxis), 22 civilian infantry types
    // (civilians, the cow) and every wall.
    // In RA2 a civilian keeps Insignificant under mind control, including
    // a captured school bus. YR makes controlled civilians eligible targets.
    if !considered_enemy
        && candidate_obj.insignificant
        && (ctx.rules.ra2() || !candidate.seldom.mind_control.is_mind_controlled())
        && (!building || ctx.owner_is_passive(candidate))
        && !ctx.passive_building_exception(candidate, candidate_status, candidate_obj)
    {
        return false;
    }

    // G20 — `0x006F8487..0x006F84AB` refuses an `IsTrain=` candidate (Type
    // `+0xC94`) to an Infantry scanner (vt+0x2C == 0xF) whose type is a
    // `VehicleThief=` (`InfantryType+0xEC6`): a thief never hunts a train.
    // Dormant in retail data, which sets neither key; a map can set both.
    // `vehicle_thief` is only read for `[InfantryTypes]`, so it carries the
    // Infantry check.
    if candidate_obj.is_train && ctx.attacker_obj.vehicle_thief {
        return false;
    }

    // G21 — disguise gate: skip both disguise check and blink lookup when the
    // attacker detects disguises or the candidate carries no disguise state.
    if !ctx.attacker_obj.detect_disguise
        && let Some(disguise) = candidate.disguise_state()
    {
        let frame = ctx.fire_world.map_or(0, |world| world.binary_frame());
        let blink = disguise.blink_remaining(frame);
        // Only local scans can use a brief observation. A global Hunt
        // still follows its ordinary disguise rule.
        let local = !matches!(ctx.range, ScanRange::NoCutoff);
        let candidate_disguised_to_attacker =
            candidate.is_disguised_to(ctx.attacker.owner, ctx.fog, ctx.alliances(), ctx.interner)
                && !(local && crate::sim::cloak_disguise::vera_recognizes_motion_or_fire(
                    ctx.standing.house,
                    ctx.standing.human,
                    candidate,
                    candidate_obj,
                    frame,
                ));
        match crate::sim::cloak_disguise::disguise_rejects_candidate(
            candidate_disguised_to_attacker,
            false,
            blink,
            ctx.standing.player_disguise_rules,
        ) {
            crate::sim::cloak_disguise::DisguiseGateOutcome::Accept => {}
            crate::sim::cloak_disguise::DisguiseGateOutcome::Reject => {
                if candidate_disguised_to_attacker
                    && blink == 0
                    && (!ctx.standing.player_disguise_rules
                        || (local && crate::sim::cloak_disguise::vera_reads_stationary_disguises(
                            ctx.standing.house,
                            ctx.standing.human,
                            candidate,
                            candidate_obj,
                        )))
                {
                    state.met_idle_disguise = true;
                }
                return false;
            }
            crate::sim::cloak_disguise::DisguiseGateOutcome::AiDetectionRoll => {
                if !ctx.computer_detects_disguise(state) {
                    return false;
                }
            }
        }
    }

    // `0x006F8551..0x006F8589`: mask `0x100` refuses every candidate, and
    // mask `0x200` (a computer engineer's) takes only `Capturable=`
    // buildings (`+0x1572`).
    if ctx.mask & 0x100 != 0 {
        return false;
    }
    if ctx.mask & 0x200 != 0 && !(building && candidate_obj.capturable) {
        return false;
    }

    // G24 — the human-attacker building gate at `0x006F85AB..0x006F8601`, the
    // one and only consumer of `ThreatPosed=` inside acquisition.
    //
    // For a human-controlled attacker that is not an AI team member, an enemy
    // BUILDING is a legal passive target only if it is 1x1-with-undeploy, or it
    // is armed AND its live `ThreatPosed` is non-zero. Both halves are needed:
    // the native reject at `0x006F85DB`/`0x006F85E0`/`0x006F85EE` fires on
    // **(no current weapon) OR (`ThreatPosed` == 0)**.
    //
    //   006f85d3  CALL [candidate vtable+0x3f4]   ; GetCurrentWeapon 0x0070E1A0
    //   006f85d9  TEST EAX,EAX      JZ 006f85f0   ; no weapon      -> reject
    //   006f85dd  CMP  [EAX],0x0    JZ 006f85f0   ; null WeaponType-> reject
    //   006f85e6  CALL [candidate vtable+0x2c0]   ; Get_ThreatPosed 0x00708B40
    //   006f85ee  TEST EAX,EAX      JNZ 006f8604  ; non-zero       -> pass
    //
    // Dropping the weapon half would make seven stock buildings that author a
    // non-zero `ThreatPosed=` with no weapon key of any kind auto-targets that
    // gamemd refuses: `GACSPH` Chronosphere, `GAWEAT` Weather Control, `NAIRON`
    // Iron Curtain, `YAGNTC` Genetic Mutator, `YAPPET`, `GADUMY` (all 1) and
    // `AMMOCRAT` (10). Dropping the `ThreatPosed` half would put every wall,
    // power plant, refinery and war factory back on the auto-target list, along
    // with the SAM Site, Flak Cannon and Grand Cannon, which are armed but
    // author `ThreatPosed=0` or omit the key. Pillbox, Sentry Gun, Tesla Coil,
    // Prism Tower, Gattling Cannon and Psychic Tower are armed and author 30-40,
    // so they stay auto-acquired.
    //
    // The weapon test is `combat_weapon::is_armed`, which models
    // `GetCurrentWeapon @ 0x0070E1A0` — the turret slot when `TurretCount > 0`,
    // else slot 0, plus `BuildingClass::GetWeapon @ 0x004526F0`'s occupied-
    // building arm. Reading `Primary=` directly would disarm `[YAGGUN]`
    // (`WeaponCount=6`, no `Primary=`) and every garrisoned civilian building.
    // `0x0070E1A0` is not overridden: `get_xrefs_to` shows it in all six Techno
    // vtable `+0x3F4` slots.
    //
    // The gate is skipped for a Foot in a team (`TechnoClass+0x14 & 4` and a
    // non-null `FootClass+0x5D4`, `0x006F858F..0x006F85A9`) and for a
    // computer house's object (`0x006F85AB..0x006F85B8`): the computer's
    // units shoot power plants, refineries and walls.
    //
    // An Engineer (Infantry vt+330,5224D0) instead falls through to its own
    // building gate below, including from the human reject (6F85F0..85F6).
    if ctx.standing.team.is_none()
        && ctx.standing.human
        && !attack_no_threat_buildings
        && !vehicle_like(ctx, candidate, candidate_status, candidate_obj)
        && building
        && !ctx.engineer
        && (!is_armed(
            candidate,
            candidate_obj,
            ctx.entities,
            ctx.rules,
            ctx.interner,
        ) || super::threat_posed::live_threat_posed(
            candidate,
            Some(candidate_obj),
            ctx.entities,
            ctx.rules,
            ctx.interner,
        ) == 0)
    {
        return false;
    }

    // Engineer arm,6F860C..8667: only buildings. For allies, HealthRatio
    // must be <= ConditionRed (TEST AH,41 also admits unordered), and
    // BuildingType::CostOf must be nonzero for the SCANNER's house. The
    // cell walk instead tests positive cost for the candidate's house;
    // exhausting its list can still offer a building that did not stop it.
    // Enemy buildings bypass both repair gates and retain the earlier
    // Capturable mask gate. Production uses the world's live House factors;
    // a snapshot-only scan has no House and takes CostOf's raw-cost arm.
    if ctx.engineer {
        if !building {
            return false;
        }
        if ctx.is_ally(state, candidate)
            && (candidate_health
                .compare_ratio(candidate_obj.strength, ctx.rules.general.condition_red)
                == MaskedX87Ordering::Greater
                || ctx.fire_world.map_or_else(
                    || ctx.rules.cost_of(candidate_obj, None),
                    |world| world.cost_of(ctx.scanner.owner(), candidate_obj, ctx.rules),
                ) == 0)
        {
            return false;
        }
    }

    // `0x006F866D..0x006F867C`: mask `0x40` takes only types with
    // `Storage=` (`+0x800`).
    if ctx.mask & 0x40 != 0 && candidate_obj.storage == 0 {
        return false;
    }

    // G27 — bridge-layer mismatch gate. When both objects stand on the same
    // layer and both cells are real (never stamp the fallback cell), skip the
    // lookup pair completely.
    if let Some(terrain) = ctx.terrain
        && !(ctx.scanner_status.on_bridge() == candidate_status.on_bridge()
            && ctx.scanner_cell_real
            && candidate_cell_real_present)
        && bridge_layer_rejects_candidate(
            terrain,
            ctx.scanner_world_coord,
            ctx.scanner_status.on_bridge(),
            DriveCoord {
                x: candidate_xy[0],
                y: candidate_xy[1],
                z: 0,
            },
            candidate_status.on_bridge(),
        )
    {
        return false;
    }

    // Firestorm 2.0 `TechnoClass::Evaluate_Object` 0x0062CF40
    // (`0x0062D516..0x0062D5B6`): a scanner with a webbing weapon passes over
    // an infantryman still freshly webbed. gamemd has no such gate; it sits
    // here, before the score, in VERA's port of the scan.
    if let Some(duration) = ctx.scanner_web_duration
        && candidate.web_outlasts_quarter(ctx.frame, duration)
    {
        return false;
    }

    true
}

/// Scoring half of `Evaluate_Candidate` (G28/P9): Phobos distance/threat
/// overrides, native `threat_score`, truncation, `VhpScan::Normal`,
/// `AllToHunt` / quarry terms, Phobos `0x6F88BF` mind-control delay gate
/// (strictly before avoidance RNG), `threat_avoidance`, and `finish_score`.
fn score_admitted_candidate<'a>(
    ctx: &ScanContext<'a>,
    state: &mut ScanState,
    walk: WalkArgs,
    mut admitted: AdmittedCandidate<'a>,
) -> Option<f64> {
    let candidate = admitted.candidate;
    let candidate_obj = admitted.candidate_obj;
    let candidate_health = admitted.candidate_health;
    let candidate_status = admitted.candidate_status;

    // G28/P9 — truncate first, then Normal VHPScan, then the house and
    // quarry terms, then final acceptance. The score's A term is G1's
    // selection: the same scanner, candidate and ally answer; with no
    // weapon selected (`None`) the score skips the term and falls back to
    // `GuardRange=` for term E (`0x0070CF81`).
    //
    // Phobos' calcThreatMode 2/3 wants the leader-distance order only, after
    // the same candidate gates; it does not read a threat score.
    if matches!(
        ctx.attacker.scan_mission.threat_order(),
        super::ThreatOrder::Nearest | super::ThreatOrder::Farthest
    ) {
        return Some(phobos_distance_score(ctx, candidate));
    }
    // Phobos' calcThreatMode 0/1 uses its own value, not gamemd's
    // Calculate_Threat_Score.
    if matches!(
        ctx.attacker.scan_mission,
        super::threat_range::ScanMission::PhobosAttack { .. }
    ) {
        return Some(phobos_threat_score(
            ctx,
            candidate,
            candidate_health,
            candidate_obj,
        ));
    }
    let candidate_coords = resolve_candidate_coords(
        ctx,
        candidate,
        candidate_status,
        admitted.candidate_xy,
        &mut admitted.candidate_coords_cache,
    );
    let pair = ThreatPair {
        frame: ctx.frame,
        scorer: ctx.scanner,
        scorer_status: ctx.scanner_status,
        scorer_type: ctx.attacker_obj,
        scorer_coords: ctx.scanner_coords,
        candidate,
        candidate_health,
        candidate_mission: admitted.candidate_mission,
        candidate_slot: admitted.candidate_slot,
        candidate_type: candidate_obj,
        candidate_coords,
        candidate_allies_scorer: ctx.allies_scanner(state, candidate.owner()),
    };
    let fire_world = ctx.fire_world;
    let world = fire_world.map(|world| WeaponSelectionWorld {
        houses: world.houses,
        bombs: world.bombs,
        occupancy: Some(world.occupancy),
    });
    let score = threat_score(
        &pair,
        admitted.selected(),
        Some(ctx.scanner_as_target_base),
        ctx.entities,
        ctx.rules,
        ctx.interner,
        ctx.terrain,
        ctx.alliances(),
        world.as_ref(),
        ctx.coefficients,
        walk.reference,
        ctx.standing.enemy(),
    );
    #[cfg(debug_assertions)]
    debug_assert!(
        !crate::sim::live_read_check_enabled()
            || score
                == calculate_threat_score(
                    ctx.entities,
                    ctx.attacker.stable_id,
                    candidate.stable_id(),
                    ctx.rules,
                    ctx.interner,
                    ctx.terrain,
                    ctx.alliances(),
                    world.as_ref(),
                    ctx.coefficients,
                    walk.reference,
                    ctx.standing.enemy(),
                    ctx.frame,
                ),
        "candidate {}: the scan's threat score diverged from a fresh one",
        candidate.stable_id()
    );
    let score = score?;
    let score = truncate_score(score);
    let score = if ctx.attacker_obj.vhp_scan == VhpScan::Normal {
        let candidate_estimated_health = ctx
            .entities
            .estimated_health(candidate.stable_id())
            .map_or(candidate_health.current(), |est| est.get());
        adjust_vhp_score(
            ctx.attacker_obj.vhp_scan,
            candidate_estimated_health,
            candidate_obj.strength,
            score,
        )
    } else {
        score
    };
    let all_to_hunt = ctx.standing.house.is_some_and(|house| {
        crate::sim::house_strategy::all_to_hunt_score_override(house, candidate.owner()).is_some()
    });
    let score = if ctx.mask & 0x1B800 == 0 {
        if all_to_hunt { 1 } else { score }
    } else {
        quarry_terms(
            ctx.mask,
            score,
            all_to_hunt,
            QuarryFacts {
                building: admitted.building,
                power_bonus: candidate_obj.power.max(0),
                max_occupants: candidate_obj.max_number_occupants as i32,
                needs_engineer: candidate_obj.needs_engineer,
                factory: candidate_obj.has_factory(),
                can_be_occupied: candidate_obj.can_be_occupied,
                occupants: if candidate.has_attachments() {
                    candidate.passenger_role().occupants().count()
                } else {
                    0
                },
                armed: ctx.mask & 0x2000 != 0
                    && is_armed(
                        candidate,
                        candidate_obj,
                        ctx.entities,
                        ctx.rules,
                        ctx.interner,
                    ),
            },
        )?
    };
    // Phobos hook `0x6F88BF` (`TechnoClass_CanAutoTargetObject_AttackMindControlledDelay`):
    // after the quarry terms and before ThreatAvoidance's RNG roll, so a
    // refused candidate does not consume avoidance randomness.
    if let Some(gate) = ctx.threat_gate
        && super::combat_targeting::mind_control_threat_blocked(
            ctx.entities,
            ctx.interner,
            Some(gate.alliances),
            ctx.rules,
            ctx.scanner.owner(),
            ctx.berserk,
            candidate,
            gate.frame,
        )
    {
        return None;
    }
    let score = if ctx.scanner_supress {
        threat_avoidance(ctx, state, candidate, candidate_status.on_bridge(), score)
    } else {
        score
    };
    finish_score(score).map(f64::from)
}

mod suppression;
use suppression::threat_avoidance;

/// What `Evaluate_Candidate`'s quarry terms read of a candidate.
#[derive(Debug, Clone, Copy, Default)]
struct QuarryFacts {
    building: bool,
    /// BuildingType `+0xEE0`: `Power=` when positive (`0x00461060..0x0046109A`).
    power_bonus: i32,
    /// `MaxNumberOccupants=` (`+0x1580`).
    max_occupants: i32,
    /// `NeedsEngineer=` (`+0x1552`).
    needs_engineer: bool,
    /// `Factory=` names a type (`+0xEB8`).
    factory: bool,
    /// `CanBeOccupied=` (`+0x157B`).
    can_be_occupied: bool,
    /// The occupant count (`vt+0x408`, `0x004581F0`).
    occupants: i32,
    /// GetCurrentWeapon (`vt+0x3F4`) has a WeaponType.
    armed: bool,
}

/// `Evaluate_Candidate @ 0x006F875F..0x006F88B9`, after the VHP transform:
/// under the owner's All-To-Hunt bias a candidate its current enemy does
/// not own scores 1; then the quarry's building terms. `None` rejects; a
/// score of 0 is rejected by [`finish_score`].
fn quarry_terms(mask: u32, score: i32, all_to_hunt: bool, facts: QuarryFacts) -> Option<i32> {
    let mut score = score;
    if all_to_hunt {
        score = 1;
    }
    // Quarry 9, power plants.
    if mask & 0x800 != 0 && facts.building {
        score = if facts.power_bonus > 0 {
            score.wrapping_add(facts.power_bonus.wrapping_mul(1000))
        } else {
            0
        };
    }
    // Quarry 10, occupiable buildings.
    if mask & 0x8000 != 0 {
        if !facts.building || facts.max_occupants <= 0 {
            return None;
        }
        score = score.wrapping_add(facts.max_occupants.wrapping_mul(1000));
    }
    // Quarry 11, tech buildings.
    if mask & 0x10000 != 0 {
        if !facts.building || !facts.needs_engineer {
            return None;
        }
        score = score.wrapping_add(1000);
    }
    // Quarry 6, factories.
    if mask & 0x1000 != 0 && facts.building && !facts.factory {
        score = 0;
    }
    // Quarry 7, base defences: an occupiable building with occupants, or
    // an armed one.
    if mask & 0x2000 != 0 {
        let admitted = if facts.building && facts.can_be_occupied {
            facts.occupants != 0
        } else {
            facts.armed && facts.building
        };
        if !admitted {
            return None;
        }
    }
    Some(score)
}

/// The candidate's `vt+0x80` ([`super::vehicle_like`]), its vt+0x50 asked
/// through the scan's map.
fn vehicle_like(
    ctx: &ScanContext<'_>,
    candidate: &GameEntity,
    candidate_status: crate::sim::entity_store::HotStatus,
    obj: &ObjectType,
) -> bool {
    super::vehicle_like(
        candidate.category(),
        obj.non_vehicle,
        obj.is_1x1_with_undeploy(),
        || {
            crate::sim::movement::air_movement::is_low_flying(
                candidate,
                candidate_status,
                ctx.terrain,
                Some((ctx.rules, ctx.interner)),
            )
        },
    )
}

/// EvaluateCandidate6F8682..6F86FE: both complete Map565730 lookups precede
/// either raw0x100 test, even for equal layers or a nonstructural first cell.
/// Retain their identities, because two misses alias the same mutable dummy.
/// Native execution and boundary coverage: tools/spatial_oracle/bridge_target_layer.
fn bridge_layer_rejects_candidate(
    terrain: &ResolvedTerrainGrid,
    attacker: DriveCoord,
    attacker_on_bridge: bool,
    candidate: DriveCoord,
    candidate_on_bridge: bool,
) -> bool {
    let cells = NativeCellQuery::canonical(terrain);
    let attacker_cell = cells.lookup_world(attacker.x, attacker.y);
    let candidate_cell = cells.lookup_world(candidate.x, candidate.y);
    if attacker_on_bridge == candidate_on_bridge {
        return false;
    }
    if !terrain.has_bridge_height_flags()
        && matches!(attacker_cell, NativeCellIdentity::Real(_))
        && matches!(candidate_cell, NativeCellIdentity::Real(_))
    {
        return false;
    }
    cells.flags(attacker_cell) & 0x100 != 0 && cells.flags(candidate_cell) & 0x100 != 0
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_health_tests.rs"]
mod health_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_engineer_tests.rs"]
mod engineer_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_bridge_tests.rs"]
mod bridge_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_mask_oracle_tests.rs"]
mod mask_oracle_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_scenario_gate_tests.rs"]
mod scenario_gate_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_land_targeting_tests.rs"]
mod land_targeting_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_disguise_tests.rs"]
mod disguise_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_unarmed_tests.rs"]
mod unarmed_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_wall_tests.rs"]
mod wall_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_healer_guard_tests.rs"]
mod healer_guard_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_coefficient_tests.rs"]
mod coefficient_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_avoidance_tests.rs"]
mod avoidance_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_attack_no_threat_tests.rs"]
mod no_threat_buildings_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "greatest_threat_zone_tests.rs"]
mod zone_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
mod cutoff_bracket_tests {
    use super::{DriveCoord, candidate_beyond_cutoff, cutoff_distance};
    use crate::util::native_x87::sqrt_approx_length;

    fn reference_beyond(
        scanner: DriveCoord,
        candidate: DriveCoord,
        high_flying: bool,
        range: i32,
    ) -> bool {
        if range <= 0 {
            return false;
        }
        let dist = if high_flying {
            sqrt_approx_length([
                scanner.y.wrapping_sub(candidate.y),
                scanner.x.wrapping_sub(candidate.x),
            ])
        } else {
            sqrt_approx_length([
                scanner.x.wrapping_sub(candidate.x),
                scanner.z.wrapping_sub(candidate.z),
                scanner.y.wrapping_sub(candidate.y),
            ])
        };
        assert_eq!(dist, cutoff_distance(scanner, candidate, high_flying));
        dist > range
    }

    #[test]
    fn cutoff_bracket_matches_exact_distance_across_boundary_shells() {
        let origin = DriveCoord {
            x: 12_345,
            y: 67_890,
            z: 416,
        };

        // Non-positive ranges never reject.
        for range in [i32::MIN, -1024, -1, 0] {
            let far = DriveCoord {
                x: origin.x + 50_000,
                y: origin.y - 30_000,
                z: origin.z + 2_000,
            };
            assert!(!candidate_beyond_cutoff(origin, far, false, range));
            assert!(!candidate_beyond_cutoff(origin, far, true, range));
        }

        // Sweep axis-aligned, 2D diagonal, and 3D diagonal deltas across the
        // exact boundary shell around each range.
        let ranges = [
            1, 2, 3, 7, 15, 16, 127, 128, 255, 256, 512, 768, 1024, 1536, 2048, 2560, 4096, 8192,
            16_384, 32_768, 65_536, 262_144,
        ];
        for &range in &ranges {
            let shell_hi = range + (range >> 11) + 6;
            let shell_lo = (range - 4).max(0);
            for d in shell_lo..=shell_hi {
                for (dx, dy, dz) in [
                    (d, 0, 0),
                    (-d, 0, 0),
                    (0, d, 0),
                    (0, 0, d),
                    (d, 0, 9_999),
                    (d / 2, d, -d / 3),
                ] {
                    let cand = DriveCoord {
                        x: origin.x.wrapping_add(dx),
                        y: origin.y.wrapping_add(dy),
                        z: origin.z.wrapping_add(dz),
                    };
                    for high in [false, true] {
                        let expected = reference_beyond(origin, cand, high, range);
                        let actual = candidate_beyond_cutoff(origin, cand, high, range);
                        assert_eq!(
                            actual, expected,
                            "mismatch for range={range}, delta=({dx},{dy},{dz}), high={high}"
                        );
                    }
                }
            }

            // 2D and 3D diagonal boundary sweeps where dx == dy (and dz).
            let diag2 = ((f64::from(range) / std::f64::consts::SQRT_2) as i32).max(1);
            let diag3 = ((f64::from(range) / 3.0_f64.sqrt()) as i32).max(1);
            let span = (range >> 11) + 6;
            for step in -4..=span {
                let d2 = (diag2 + step).max(0);
                let cand2 = DriveCoord {
                    x: origin.x.wrapping_add(d2),
                    y: origin.y.wrapping_sub(d2),
                    z: origin.z.wrapping_add(5_000),
                };
                for high in [false, true] {
                    assert_eq!(
                        candidate_beyond_cutoff(origin, cand2, high, range),
                        reference_beyond(origin, cand2, high, range)
                    );
                }

                let d3 = (diag3 + step).max(0);
                let cand3 = DriveCoord {
                    x: origin.x.wrapping_sub(d3),
                    y: origin.y.wrapping_add(d3),
                    z: origin.z.wrapping_add(d3),
                };
                for high in [false, true] {
                    assert_eq!(
                        candidate_beyond_cutoff(origin, cand3, high, range),
                        reference_beyond(origin, cand3, high, range)
                    );
                }
            }
        }

        // Large deltas exceeding the fast 2^25 integer path and maximum i32 range.
        for range in [100_000, 1_000_000, (1 << 26), i32::MAX] {
            for (dx, dy, dz) in [
                (1 << 25, 0, 0),
                (1 << 26, 1 << 25, 1 << 24),
                (1 << 29, -(1 << 28), 1 << 27),
            ] {
                let cand = DriveCoord {
                    x: origin.x.wrapping_add(dx),
                    y: origin.y.wrapping_add(dy),
                    z: origin.z.wrapping_add(dz),
                };
                for high in [false, true] {
                    assert_eq!(
                        candidate_beyond_cutoff(origin, cand, high, range),
                        reference_beyond(origin, cand, high, range)
                    );
                }
            }
        }
    }
}
