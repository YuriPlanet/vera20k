//! Scan radius for passive target acquisition.
//!
//! Retail computes the acquisition radius *inside* the threat scan, from a
//! small mask the calling mission supplies — no caller passes a range. This
//! module is that computation plus the mask selection, kept as a mechanism
//! rather than folded into the candidate loop because callers select
//! different filters.
//!
//! ## The radius filters
//!
//! - **Guard** (and the other plain passive-acquire missions) asks for the
//!   object's own `GuardRange=`. When the type has none, the computed radius is
//!   zero, and a zero radius means *no distance cutoff of its own*: acceptance
//!   falls through to the attacker's own can-fire-at-this-target query, i.e.
//!   the range of the weapon picked against that specific candidate. That is
//!   [`ScanRange::CanFireAt`].
//! - **Area Guard** asks for `AreaGuardRange=` when Phobos plays and it is set,
//!   otherwise `GuardRange=` **or** the guard weapon range, **doubled**, capped
//!   at the type's `MaxGuardRange=` (16 cells by default) when Phobos plays,
//!   and at the native 0x1000 leptons otherwise. The original's weapon fallback
//!   is the wider of slots 0 and 1; Phobos' `GetGuardRange` takes the current
//!   turret's slot for a non-gattling `TurretCount>0` type instead
//!   ([`guard_weapon_range`] picks by the switch).
//!   A non-zero radius is a hard distance cutoff between the two objects'
//!   GetCoords (`greatest_threat`'s `candidate_beyond_cutoff`) — the
//!   can-fire-at query is not consulted at all. This is why a unit parked on
//!   Area Guard reaches out roughly twice as far as the same unit sitting on
//!   plain Guard. The radius
//!   is zero only when neither slot reaches past zero: an open-topped
//!   transport carrying a Spy (`MakeupKit` is `Range=-2`) caps both at -2
//!   cells, and that zero takes the Guard zero case.
//!
//! The doubling applies to `GuardRange=` too, not just to the weapon-range
//! fallback.
//!
//! ## The third mask: Hunt asks for no filter and no ring walk
//!
//! `FootClass::Mission_Hunt @ 0x004D5373` pushes the literal `0`, and mask 0
//! does not select a third radius formula — it skips the radius block, the
//! airborne pre-pass and the ring walk outright and enumerates the global
//! object array instead, passing a literal `-1` where the ring path passes its
//! computed radius. That is a scan *topology*, so it lives in
//! the runtime's `greatest_threat`; [`ScanRange::NoCutoff`] is only the
//! per-candidate half of it. See [`ScanMission::Hunt`].
//!
//! ## Why plain Guard really is `CanFireAt` — the mask literals
//!
//! This has now been challenged twice, so the chain is written down here.
//!
//! The threat scan takes a bitmask, and the radius formula is selected from it:
//! **bit0 set → the narrow formula; bit0 clear and bit1 set → the doubled one**
//! (with a Patrol-only third variant). Nobody chooses that mask at the scan —
//! the *caller* supplies it as a literal. The relevant ring callers include:
//!
//! - The common Techno AI body, which is the ONLY route to the scan for
//!   missions {Move, Harvest, Guard} — those three ids and no others — pushes
//!   the literal **1** together with the object's own coordinates.
//! - `FootClass::Mission_AreaGuard`, which pushes the literal **2** together
//!   with the guard post's coordinates.
//! - `AircraftClass::Mission_Patrol417300`, which pushes **2** together with
//!   a copy of its live Location (`0x00417461..0x00417481`).
//!
//! So Guard's mask cannot carry bit1: it is a hardcoded `1` in the caller.
//! Guard therefore takes the narrow formula, which for a type with no
//! `GuardRange=` computes zero — and radius zero is what defers acceptance to
//! the attacker's own can-fire-at query. The doubling belongs to Area Guard
//! (and Patrol) alone.
//!
//! The counter-argument — "the FootClass override that rewrites the mask only
//! makes sense if Guard's mask carried bit1" — does not hold: that override
//! reads `mask & ~bit1 | bit0`, i.e. it can only ever *downgrade* a bit1 caller
//! to the narrow formula, never add bit1 to a bit0 one. Its purpose is the
//! freshly-moved latch below, whose only bit1 callers are Area Guard and
//! Patrol. The same override clears the latch when a scan comes back empty.
//!
//! ## A healer on Guard
//!
//! When the scanner's `GetWeaponDamageValue(-1)` (`0x006F3970`) is negative
//! *and* its mission is exactly Guard, retail replaces either radius with a
//! hard 0x200 leptons (`0x006F9024..0x006F903E`), so the cutoff, not the
//! healing weapon's InRange, decides, and the two-cell walk bound covers only
//! rings 0 and 1. Retail's only healer is an IFV carrying an Engineer
//! (`RepairBullet`, `Damage=-50`, `Range=1.8`): on Guard it repairs only what
//! stands in or next to its own cell.
//!
//! ## Foot mask coercion and Patrol
//!
//! Foot's stopped-cannot-fire latch688 is private GameEntity state. Drive,
//! Ship and Team write it through that owner; the concrete scanner coerces
//! `(mask & !2) | 1` and the world scan adapter clears it only after an empty
//! Foot result. The actual scan mask selects the range below. Hover's native
//! Process/arrival continuation5164D0 still needs its separate owner.
//!
//! A mask2 scanner currently on **Patrol** uses the same doubled-and-capped
//! value as Area Guard with a 7-cell floor (`0x006F8FF8..0x006F900A`).
//! The current mission selects that variant after the Foot mask coercion.
//!
//! Retail's radius-zero ring walk uses the current weapon's range for
//! a non-Gattling turreted type, GuardRange for an underwater, organic,
//! self-healing type, or the wider range of slots 0/1 otherwise. It adds one
//! cell and AirRangeBonus. That number is a **search** bound, not an acceptance
//! radius: the candidate still has to pass its selected weapon's InRange.
//! The runtime's `greatest_threat` owns the walk and applies that bound; this file
//! owns the acceptance radius the walk carries into each candidate.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/ (RuleSet, ObjectType) and sim/ only.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::rules::object_type::ObjectType;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;

/// Retail doubles the Area Guard radius before clamping it.
const AREA_GUARD_RANGE_MULTIPLIER: i32 = 2;

/// A healer's radius on Guard, in leptons (`MOV EDI,0x200 @ 0x006F9039`).
const HEALER_GUARD_RADIUS: i32 = 0x200;

/// The threat mask a callsite pushes into the scan — retail's `Greatest_Threat`
/// argument 2, a literal at every callsite, named here after the mission that
/// pushes it. It selects the radius formula and, for [`ScanMission::Hunt`], the
/// scan topology. It is NOT a property of the object being scanned for, nor
/// read off the scanner's mission field: two callers can hand the same object
/// different masks, and `FUN_0051F330` does exactly that when it re-acquires in
/// place for a deployed infantryman that is sitting on Area Guard.
///
/// **The literal is not always what `TechnoClass::Greatest_Threat` receives.**
/// A `FootClass` dispatch goes through a `+0x3C4` override first, and two of
/// them rewrite it on the way:
/// - `UnitClass @ 0x00743190` and the Infantry override (`CALL @ 0x0051E39F`)
///   OR the attacker's own projectile class bits in (`FUN_00772A90`, AA → `4`,
///   AG → `0xB8`) when `mask & 0x1B978 == 0`, which mask 0 satisfies. The
///   topology survives — neither value carries `TEST AL,0x3` — but the derived
///   flags word changes.
/// - `FootClass::Greatest_Threat @ 0x004D9931` coerces the mask to
///   `(mask & ~2) | 1` while `FootClass+0x688` is set, turning mask 0 into mask
///   1 and so the flat walk into the ring walk, and clears that byte at
///   `0x004D9955` when the scan returns nothing.
///
/// [`super::threat_mask`] models the class overrides; Greatest_Threat applies
/// the Foot+688 coercion before selecting this radius.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMission {
    /// Guard, Move, Harvest — the plain passive-acquire missions. All of them
    /// take the same mask, so they share one variant.
    Guard,
    /// A player jet scans for airborne targets within the loaded AA
    /// missile's range, even while following a move order.
    AirGuard,
    /// Mask2, shared by Area Guard and Aircraft Patrol. The scanner's current
    /// mission independently selects Patrol's seven-cell radius floor.
    AreaGuard,
    /// Hunt — mask **0**, which is not a third radius formula but the absence
    /// of one.
    ///
    /// `FootClass::Mission_Hunt @ 0x004D5373` pushes the literal `0` as the
    /// threat mask (`disassemble_function 0x004D5350`), and
    /// `TechnoClass::Greatest_Threat @ 0x006F8FE0` opens its radius block with
    /// `TEST AL,0x3 ; JZ 0x006F9B6E` — with neither bit set it jumps **past**
    /// both the `Threat_Range` selection (`vt+0x31C` at `0x006F900A` /
    /// `0x006F9018`, result stored into the range slot `[ESP+0x2C]` at
    /// `0x006F9020`) and the cell walk that consumes it.
    ///
    /// Where mask 0 actually lands: at `0x006F9B6E` the **first** global walk
    /// (the `0x00A8E394` list) is gated on `TEST AL,0x4` against the derived
    /// flags word `[ESP+0x14]` — zeroed at entry (`XOR EDI,EDI @ 0x006F8DFD`,
    /// stored at `0x006F8F2C`) and thereafter built from the mask alone
    /// (`0x006F8F29`-`0x006F8F72`). For mask 0 it is 0, the bit is clear, and
    /// that walk is **skipped** (`JZ 0x006F9C56`). Execution falls through
    /// `0x006F9C56` (`TEST byte ptr [ESP+0x70],0x10 ; JZ 0x006F9C67`) into the
    /// **unconditional** second walk over the `0x00A8EC7C` list at `0x006F9C67`.
    ///
    /// What removes the cutoff is that walk's range argument, not the absence
    /// of a distance test: it passes the literal `PUSH -0x1` (`0x006F9D70`) in
    /// the argument slot where the radius path passes its computed range
    /// (`MOV ECX,[ESP+0x2C] @ 0x006F9292`, `PUSH ECX @ 0x006F92A7`).
    /// `TechnoClass::Evaluate_Candidate @ 0x006F7CA0` rejects on distance only
    /// when that argument is `> 0`, and falls back to the
    /// `TechnoType+0x5B8` / `vt+0x3A8` (Sight / can-fire-at) test only when it
    /// is `== 0`; `-1` trips neither. So a hunting object has no *distance*
    /// cutoff at all — that is the mechanism that sends a berserked unit across
    /// the map.
    ///
    /// It is not unfiltered, though. The same walk that removes the distance
    /// cutoff switches a **movement-zone** gate on: it passes the scanner's own
    /// zone id (`MapClass::GetZoneID @ 0x006F8EBF`, stored at `0x006F8EC4`) in
    /// `Evaluate_Candidate`'s arg6 (`PUSH ECX @ 0x006F9D69`) where every ring
    /// callsite passes `-1`, and a non-`-1` arg6 rejects any candidate whose
    /// cell is in a different component under the attacker's own
    /// `MovementZone=` (`0x006F7E7E`-`0x006F7E9C`). A hunter reaches the far
    /// side of the map but not the far side of a river, unless Phobos plays
    /// and its type's `TargetZoneScanType` lets it
    /// (`combat::greatest_threat::zone_admits`).
    ///
    /// **Mask 0 is a scan TOPOLOGY, not a radius.** The jump at `0x006F8FE2`
    /// lands past the airborne pre-pass *and* past the expanding-ring cell walk
    /// (`0x006F9169` and `0x006F9AE2` both sit below `0x006F9B6E`), so a
    /// hunting object never walks a single cell ring — it walks the global
    /// object array. The runtime's `greatest_threat` owns that branch; this variant
    /// only names which mask the caller pushed.
    Hunt,
    /// A quarry's mask (`Quarry_To_Threat @ 0x00645BB0`) pushed directly:
    /// - team script actions 0, Attack quarry (`TeamClass @ 0x006ED090`), and
    ///   57, the Chronosphere's (`0x006F0130`), with the TeamType's
    ///   `OnlyTargetHouseEnemy=` (`+0xF7`) as `Greatest_Threat`'s arg3
    ///   (`0x006ED14C..0x006ED15E`, `0x006F0244..0x006F0253`);
    /// - `AircraftClass::Mission_Hunt`'s multiplayer pass, the harvester mask
    ///   `0x40` (any type with `Storage=`) with arg3 0
    ///   (`0x00414AFD..0x00414B24`).
    ///
    /// No quarry mask carries bit 0 or 1, so it takes Hunt's flat walk,
    /// measured from the scanner's own Coords.
    Quarry {
        mask: u32,
        only_target_house_enemy: bool,
    },
    /// Phobos' own attack script actions (`Mission_Attack` in
    /// `Ext/Script/Mission.Attack.cpp`): a team leader's `GreatestThreat`
    /// walk over every object, with the target-zone test, the target type
    /// from the action argument and, for `…Type…` actions, the selected
    /// `[AITargetTypes]` list. `order` keeps the closest or farthest
    /// candidate. Phobos' random-list wrapper stores a drawn entry on the team
    /// but `EvaluateObjectWithMask` ignores it, so every entry in the list
    /// stays eligible.
    PhobosAttack {
        /// The action argument of a plain Phobos attack action: Target Type
        /// 1–37, not a native `Greatest_Threat` mask. `None` for an invalid
        /// argument and for the list actions, whose list is tested first.
        target: Option<PhobosTargetType>,
        /// The `[AITargetTypes]` index for the `…Type…` actions.
        list: Option<usize>,
        /// The leader house's current enemy when the TeamType's
        /// `OnlyTargetHouseEnemy=` is set, or `None` when that filter is off
        /// or the house has no enemy.
        only_target_house_enemy: Option<InternedId>,
        order: ThreatOrder,
        /// Any live team infantry is a spy/agent or an engineer: skip the
        /// warhead-versus-armor and building immunity gates.
        agent_mode: bool,
    },
    /// Phobos' move script actions (`Mission_Move` in
    /// `Ext/Script/Mission.Move.cpp`): a scan from the team's first unit over
    /// every object, choosing the closest or farthest object of a target type
    /// or of one `[AITargetTypes]` entry. Unlike `PhobosAttack` this scan has
    /// no target-zone, legal-target, immunity or weapon gate, and it can scan
    /// allies (`pick_allies`) for the friendly move actions.
    PhobosMove {
        /// The action argument of a plain move action: Target Type 1–37.
        /// `None` for an invalid argument and for list actions.
        target: Option<PhobosTargetType>,
        /// The `[AITargetTypes]` index for the list actions.
        list: Option<usize>,
        /// The first unit's house enemy when `OnlyTargetHouseEnemy=` or the
        /// house-wide 14004 force is on.
        only_target_house_enemy: Option<InternedId>,
        order: ThreatOrder,
        /// `Mission_Move`'s `pickAllies`: true keeps allies and drops
        /// enemies; false keeps enemies and drops allies.
        pick_allies: bool,
    },
}

/// The target types Phobos' `EvaluateObjectWithMask` accepts from an attack
/// action argument (`Mission.Attack.cpp` case 1–37). The action argument is
/// *not* the native `Greatest_Threat` mask; keeping the two apart is what
/// makes the plain actions scan the objects the script names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhobosTargetType {
    Anything,
    Structures,
    OreMiners,
    Infantry,
    Vehicles,
    Factories,
    BaseDefenses,
    HouseThreats,
    PowerPlants,
    Occupied,
    TechBuildings,
    Refineries,
    MindControllers,
    AirUnits,
    Naval,
    Disruptors,
    GroundVehicles,
    Economy,
    InfantryFactories,
    VehicleFactories,
    AircraftFactories,
    Radar,
    TechLabs,
    NavalFactories,
    SuperWeapons,
    ConstructionYards,
    Neutrals,
    Generators,
    RadarJammers,
    Inhibitors,
    NavalUnits,
    MobileUnits,
    Capturable,
    AreaThreats,
    VehicleAndNavalFactories,
    NonDefensiveStructures,
    BridgeRepairHuts,
}

impl PhobosTargetType {
    /// `Mission_Attack`'s `node.Argument` as a target type. Values outside
    /// 1–37 select nothing; Phobos' `EvaluateObjectWithMask` falls through to
    /// `false` for them.
    pub const fn from_argument(argument: i32) -> Option<Self> {
        Some(match argument {
            1 => Self::Anything,
            2 => Self::Structures,
            3 => Self::OreMiners,
            4 => Self::Infantry,
            5 => Self::Vehicles,
            6 => Self::Factories,
            7 => Self::BaseDefenses,
            8 => Self::HouseThreats,
            9 => Self::PowerPlants,
            10 => Self::Occupied,
            11 => Self::TechBuildings,
            12 => Self::Refineries,
            13 => Self::MindControllers,
            14 => Self::AirUnits,
            15 => Self::Naval,
            16 => Self::Disruptors,
            17 => Self::GroundVehicles,
            18 => Self::Economy,
            19 => Self::InfantryFactories,
            20 => Self::VehicleFactories,
            21 => Self::AircraftFactories,
            22 => Self::Radar,
            23 => Self::TechLabs,
            24 => Self::NavalFactories,
            25 => Self::SuperWeapons,
            26 => Self::ConstructionYards,
            27 => Self::Neutrals,
            28 => Self::Generators,
            29 => Self::RadarJammers,
            30 => Self::Inhibitors,
            31 => Self::NavalUnits,
            32 => Self::MobileUnits,
            33 => Self::Capturable,
            34 => Self::AreaThreats,
            35 => Self::VehicleAndNavalFactories,
            36 => Self::NonDefensiveStructures,
            37 => Self::BridgeRepairHuts,
            _ => return None,
        })
    }
}

/// How a Phobos attack action keeps the best candidate. The native scan keeps
/// the strictly greatest score; `Least` is its farther-threat order and
/// `Nearest`/`Farthest` are the leader-distance orders (`calcThreatMode` 2/3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThreatOrder {
    #[default]
    Greatest,
    Least,
    Nearest,
    Farthest,
}

impl ScanMission {
    /// The literal the caller pushes as `Greatest_Threat`'s arg1: Guard `1`
    /// (the passive block), Area Guard `2`, Hunt `0` (`0x004D5373`), a
    /// quarry its own mask.
    pub const fn literal_mask(self) -> u32 {
        match self {
            Self::Guard => 1,
            Self::AirGuard => 1 | 4,
            Self::AreaGuard => 2,
            Self::Hunt => 0,
            Self::Quarry { mask, .. } => mask,
            // Phobos' argument is a target type, never a native mask. Its
            // scan branch walks the entity store directly; zero keeps any
            // accidental native path on the flat walk.
            Self::PhobosAttack { .. } | Self::PhobosMove { .. } => 0,
        }
    }

    /// `Greatest_Threat`'s arg3, which only team actions 0 and 57 set.
    pub const fn only_target_house_enemy(self) -> bool {
        matches!(
            self,
            Self::Quarry {
                only_target_house_enemy: true,
                ..
            }
        )
    }

    /// The Phobos attack's keep order, or the native greatest score for every
    /// other caller.
    pub const fn threat_order(self) -> ThreatOrder {
        match self {
            Self::PhobosAttack { order, .. } | Self::PhobosMove { order, .. } => order,
            _ => ThreatOrder::Greatest,
        }
    }

    /// The `[AITargetTypes]` list of a Phobos attack or move action.
    pub const fn phobos_target_list(self) -> Option<usize> {
        match self {
            Self::PhobosAttack { list, .. } | Self::PhobosMove { list, .. } => list,
            _ => None,
        }
    }
}

/// The distance filter the candidate acceptance test applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanRange {
    /// Radius zero: no cutoff of the scan's own. Acceptance defers to whether
    /// the attacker can actually fire at that candidate, which is a per-
    /// candidate question because weapon choice depends on the target.
    CanFireAt,
    /// A non-zero `Threat_Range`, in leptons: `Evaluate_Candidate` refuses a
    /// candidate farther than a positive one and skips the can-fire-at query
    /// for any.
    Hard(i32),
    /// Native's literal `-1` range argument (`PUSH -0x1 @ 0x006F9D70`), which
    /// `Evaluate_Candidate` treats as neither `> 0` (no distance reject) nor
    /// `== 0` (no Sight / can-fire-at fallback). Weapon legality still decides;
    /// distance does not. Only mask 0 produces it, and it selects the flat
    /// global-list topology in the runtime's `greatest_threat` as well as the
    /// per-candidate predicate.
    NoCutoff,
}

/// The mask the *passive* acquisition callsites push.
///
/// In retail no callsite derives the mask from the object it is scanning for —
/// it is a literal at the caller (what the `+0x3C4` overrides then do to that
/// literal is documented on [`ScanMission`]), and the
/// three literals are `1` (the common Techno AI body, the only route to the
/// scan for missions Move/Guard/Harvest, and `FUN_0051F330`'s in-place
/// re-acquire), `2` (`FootClass::Mission_AreaGuard`) and `0`
/// (`FootClass::Mission_Hunt @ 0x004D5373`). This function is therefore not a
/// general "what mask is this object on" reader: it is the *passive* block's
/// own choice between its literal `1` and the Area Guard handler's literal `2`,
/// and it is called BY those callsites. Hunt and the deploy shim pass their own
/// literals and never come through here — reading [`ScanMission::Hunt`] off an
/// entity's mission field would make the mask a property of the mission, which
/// it is not.
///
/// Player-issued and map-created Area Guard share the committed mission and
/// its ArchiveTarget post. A queued order changes this choice only when the
/// mission owner promotes it.
pub fn scan_mission_for(mission: crate::sim::mission::MissionCom) -> ScanMission {
    if mission.current().known() == Some(MissionType::AreaGuard) {
        ScanMission::AreaGuard
    } else {
        ScanMission::Guard
    }
}

/// The object's own `Threat_Range` in mode 1, in whole leptons: the range
/// the Foot missions measure against. Mode 1 doubles the effective guard
/// range — `AreaGuardRange=` while on Area Guard, otherwise `GuardRange=` — or
/// the guard weapon range [`guard_weapon_range`] picks for this game; that
/// range is read only when the effective guard value is zero, matching the
/// native caller and Phobos' `GetGuardRange`.
///
/// Callers: Mission_Rescue's admission gate (`0x004DE0ED`, whose strict
/// comparison is distance < range * 1.5), the Foot Area Guard's leash
/// (`0x004D6E4B`) and, resolved once per scan, Phobos'
/// `AreaThreats` target type (`Mission.Attack.cpp` asks the leader for
/// `GetGuardRange(1)`).
pub fn object_threat_range(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    let Some((actor, hot)) = entities.get_with_hot(id) else {
        return 0;
    };
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return 0;
    };
    let current_mission = hot.mission().current().known();
    let weapon_range =
        if guard_range_leptons(object, current_mission == Some(MissionType::AreaGuard)) == 0 {
            guard_weapon_range(actor, object, entities, rules, interner)
        } else {
            0
        };
    threat_range_leptons(object, 1, weapon_range, current_mission)
}

/// Acquisition radius for one scanning object. `weapon_range` is the live
/// guard weapon range [`guard_weapon_range`] picks for this game, read only
/// when the effective guard value is zero. The native scalar owns only mode
/// selection, doubling and clamps; it does not duplicate GetWeapon, veterancy
/// or the cargo minimum reader.
/// `healer` is the scanner's `GetWeaponDamageValue(-1) < 0`. On mission
/// Guard (`+0xAC == 5`) it replaces the mask's radius with
/// [`HEALER_GUARD_RADIUS`] (`0x006F9024..0x006F903E`).
pub fn scan_range(
    obj: &ObjectType,
    mask: u32,
    weapon_range: i32,
    healer: bool,
    current_mission: Option<MissionType>,
) -> ScanRange {
    if healer && current_mission == Some(MissionType::Guard) && mask & 3 != 0 {
        return ScanRange::Hard(HEALER_GUARD_RADIUS);
    }
    match mask & 3 {
        1 | 3 => range_from_leptons(threat_range_leptons(obj, 0, weapon_range, current_mission)),
        // Mask 0 never reaches the radius block at all: `TEST AL,0x3 ; JZ
        // 0x006F9B6E` at `0x006F8FE0` jumps past `Threat_Range` *and* past the
        // ring walk, so no radius is computed for Hunt and `GuardRange=` is not
        // consulted — a `GuardRange=9` V3 on Hunt is no more limited than a
        // Grizzly is. `greatest_threat` branches on the mask before it asks for
        // a radius, so this arm is not on the live path; it carries native's
        // literal `PUSH -0x1` (`0x006F9D70`) so that a caller which does ask
        // gets the same answer the flat walk hardcodes.
        0 => ScanRange::NoCutoff,
        2 => range_from_leptons(threat_range_leptons(
            obj,
            if current_mission == Some(MissionType::Patrol) {
                2
            } else {
                1
            },
            weapon_range,
            current_mission,
        )),
        _ => unreachable!("two mask bits"),
    }
}

fn range_from_leptons(leptons: i32) -> ScanRange {
    if leptons == 0 {
        ScanRange::CanFireAt
    } else {
        ScanRange::Hard(leptons)
    }
}

/// The base guard range `TechnoClass::GetGuardRange @ 0x00707E60` starts from,
/// in leptons: `GuardRange=` unless the object is on Area Guard and Phobos'
/// `AreaGuardRange=` has a value. Phobos replaces the native function at
/// `0x00707E63` and resumes at `0x00707F4B`; its `GetGuardRange` reads
/// `pThis->CurrentMission == Mission::Area_Guard` before it tests the control
/// argument. A set `AreaGuardRange` therefore applies to every control value
/// that computes a range, including control 0, even though only the non-zero
/// controls double and cap it. An explicit zero is a value, not an absence, and
/// falls through to the weapon range in [`guard_weapon_range`].
///
/// Both `AreaGuardRange` and `MaxGuardRange` are Phobos keys: the switch owner
/// clears them when Phobos does not play (`rules/ruleset/loading.rs`), so the
/// field holds a value only in a game where Phobos plays.
pub fn guard_range_leptons(obj: &ObjectType, on_area_guard: bool) -> i32 {
    if on_area_guard {
        if let Some(range) = obj.area_guard_range {
            return range;
        }
    }
    obj.guard_range.map_or(0, |range| range.to_bits() >> 8)
}

/// The wider of weapon slots 0 and 1, in leptons: the fallback the native
/// `TechnoClass::GetGuardRange @ 0x00707E60` body takes when the type's guard
/// value is zero. Its block at `0x00707ED0..0x00707F08` pushes the literals
/// `1` and `0` into `vt+0x168` (`GetWeaponRange @ 0x007012C0`) and keeps the
/// larger. It never calls `HasMultipleTurrets @ 0x717880`, so a turreted type
/// answers the wider slot here too.
pub fn stock_guard_weapon_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
) -> i32 {
    let slot = |index: i32| {
        super::combat_weapon::weapon_range(entity, obj, index, entities, rules, interner)
    };
    slot(0).max(slot(1))
}

/// `GetWeaponRange(CurrentWeaponNumber)` for a non-gattling type with
/// `TurretCount > 0`, else the wider of slots 0 and 1 — the turret's own
/// weapon, not the widest one it carries. Two native readers take this shape:
/// the zero-radius walk bound at `0x006F9068..0x006F908E` (it calls
/// `HasMultipleTurrets @ 0x717880` and passes `[Techno+0x138]`) and Phobos'
/// `GetGuardRange` replacement (`src/Ext/Techno/Hooks.cpp`). The chosen slot's
/// open-topped cargo minimum and attach-effect range come from
/// [`super::combat_weapon::weapon_range`], the sole `GetWeaponRange` owner.
///
/// `HasMultipleTurrets()` is the native predicate that also gates
/// `TechnoTypeClass::ReadINI`'s `Weapon2..N` reads at `0x00715B10` (the hook
/// Phobos installs its `MultiWeapon` path on); VERA ports that gate as
/// `turret_count > 0`, so a `TurretCount=1` type counts as "multiple turrets"
/// for every one of these readers.
///
/// Phobos' `MultiWeapon` arm evaluates `0..MultiWeapon.SelectCount` slots
/// (`GetMultiWeaponRange`, reached through `0x6F90DE` in the walk bound) and
/// returns the widest range.
pub fn turret_guard_weapon_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
) -> i32 {
    let slot = |index: i32| {
        super::combat_weapon::weapon_range(entity, obj, index, entities, rules, interner)
    };
    if obj.uses_multi_weapon(rules.phobos()) {
        let count = obj.multi_weapon_select_count();
        (0..count as i32).map(slot).max().unwrap_or(0)
    } else if !obj.is_gattling && obj.turret_count > 0 {
        // Native passes `CurrentWeaponNumber` through unfiltered; a type whose
        // turret selection never ran keeps the constructor's 0. A slot with no
        // weapon reads as 0 here.
        slot(entity.current_weapon_number())
    } else if !obj.is_gattling && rules.phobos() && obj.multi_weapon {
        // Phobos `GetGuardRange` hook (`0x707E63`): `!IsGattling` guards its
        // `GetMultiWeaponRange` arm.
        multi_weapon_range(entity, obj, entities, rules, interner)
    } else {
        slot(0).max(slot(1))
    }
}

/// Phobos `GetMultiWeaponRange` (`Hooks.cpp:1931..1950`): the widest range of
/// the selectable slots `0..min(WeaponCount, MultiWeapon.SelectCount)`, or
/// `-1` when `MultiWeapon` is off. The `0x6F90DE` walk-bound hook calls it
/// whenever `MultiWeapon` is on, without an `IsGattling` guard; its caller
/// owns the Phobos switch and `-1` fallback.
pub fn multi_weapon_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
) -> i32 {
    if !obj.multi_weapon {
        return -1;
    }
    let slot = |index: i32| {
        super::combat_weapon::weapon_range(entity, obj, index, entities, rules, interner)
    };
    let count = obj.weapon_count.min(obj.multi_weapon_select_count).max(0);
    (0..count).fold(0, |range, index| range.max(slot(index)))
}

/// `TechnoClass::GetGuardRange`'s weapon fallback for this game: Phobos'
/// replacement takes the current turret's slot
/// ([`turret_guard_weapon_range`]), the original body takes the wider of slots
/// 0 and 1 ([`stock_guard_weapon_range`]). The same `rules.phobos()` that owns
/// every other Phobos TechnoType value picks between them, so a game without
/// Phobos keeps the native radius.
pub fn guard_weapon_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
) -> i32 {
    if rules.phobos() {
        turret_guard_weapon_range(entity, obj, entities, rules, interner)
    } else {
        stock_guard_weapon_range(entity, obj, entities, rules, interner)
    }
}

/// Sole `TechnoClass::GetGuardRange @ 0x00707E60` port, in whole leptons.
/// The scanner, Rescue4DE0ED, AreaGuard4D6E4B and Phobos' AreaThreats type use
/// this same owner.
/// Mode0 returns a nonzero guard range unchanged unless vt+330 identifies an
/// Engineer. Mode1 doubles it or the guard weapon range, then applies the
/// type's `MaxGuardRange` (`0x00707E63` Phobos hook, default 4096 leptons).
/// Mode2 applies the Patrol floor1792 before that cap. The native multiply
/// wraps before the clamp. Mode-1 returns-1. Native execution:
/// threat_range_cargo and anytown_damage/foot_missions (ordinary MTNK/E1 mode1
/// and leash rows).
///
/// `weapon_range` is the caller's [`guard_weapon_range`], the fallback this
/// game's `GetGuardRange` takes. `current_mission` is the scanner's current
/// mission, read the same way Phobos' `GetGuardRange` reads
/// `pThis->CurrentMission`; only Area Guard selects `AreaGuardRange=`.
pub fn threat_range_leptons(
    obj: &ObjectType,
    mode: i32,
    weapon_range: i32,
    current_mission: Option<MissionType>,
) -> i32 {
    if mode == -1 {
        return -1;
    }
    let guard = guard_range_leptons(obj, current_mission == Some(MissionType::AreaGuard));
    if mode == 0 {
        return if guard == 0
            || (obj.category == crate::rules::object_type::ObjectCategory::Infantry && obj.engineer)
        {
            0
        } else {
            guard
        };
    }
    let base = if guard != 0 { guard } else { weapon_range };
    let doubled = base.wrapping_mul(AREA_GUARD_RANGE_MULTIPLIER);
    let max = obj.max_guard_range;
    if mode == 2 {
        // Phobos applies the Patrol floor first and the cap only to a range
        // already at or above it; a MaxGuardRange below 1792 therefore does not
        // raise the floor. Native's condition is not a clamp.
        if doubled >= 0x700 {
            if doubled > max { max } else { doubled }
        } else {
            0x700
        }
    } else {
        // Control 1 and every other non-Patrol control clamp a negative
        // doubled value to zero first, then cap at MaxGuardRange.
        if doubled < 0 {
            0
        } else if doubled > max {
            max
        } else {
            doubled
        }
    }
}

#[cfg(all(test, tests_sim_combat_core))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    /// Three armed types: one with no `GuardRange=`, one with `GuardRange=9`
    /// (the retail V3 Launcher value), one with a single weapon slot. Weapon
    /// ranges are deliberately asymmetric so `max(primary, secondary)` is
    /// observable and slot order cannot be mistaken for the answer.
    fn test_rules() -> RuleSet {
        let ini_str: &str = "\
[VehicleTypes]\n0=NOGUARD\n1=WITHGUARD\n2=ONLYPRIMARY\n\
3=AREAGUARD\n4=ZEROAREA\n5=MAXCUSTOM\n6=EIGHTAREA\n7=PATROLMAX\n\
8=TURRETED\n9=GATTLETURRET\n10=NEGATIVEAREA\n\n\
[NOGUARD]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\n\
[WITHGUARD]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=9\n\n\
[ONLYPRIMARY]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\n\n\
[AREAGUARD]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=4\nAreaGuardRange=3\n\n\
[ZEROAREA]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=9\nAreaGuardRange=0\n\n\
[MAXCUSTOM]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
AreaGuardRange=9\nMaxGuardRange=10\n\n\
[EIGHTAREA]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
AreaGuardRange=8\n\n\
[PATROLMAX]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=9\nMaxGuardRange=6\n\n\
[NEGATIVEAREA]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=4\nAreaGuardRange=-2\n\n\
[TURRETED]\nStrength=100\nArmor=heavy\nSpeed=6\nTurretCount=1\nWeaponCount=2\n\
Weapon1=ShortGun\nWeapon2=LongGun\n\n\
[GATTLETURRET]\nStrength=100\nArmor=heavy\nSpeed=6\nTurretCount=1\nIsGattling=yes\n\
WeaponCount=2\nWeapon1=ShortGun\nWeapon2=LongGun\n\n\
[ShortGun]\nDamage=50\nROF=20\nRange=4\nWarhead=AP\n\n\
[LongGun]\nDamage=50\nROF=20\nRange=6\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        RuleSet::from_ini(&IniFile::from_str(ini_str))
            .expect("threat-range test rules should parse")
    }

    /// The same turreted type and a type carrying both Phobos guard-range keys,
    /// with `[General] Phobos=no`: the keys are parsed but must not bind.
    fn phobos_off_rules() -> RuleSet {
        let ini_str: &str = "\
[General]\nPhobos=no\n\n\
[VehicleTypes]\n0=TURRETED\n1=OFFAREA\n\n\
[TURRETED]\nStrength=100\nArmor=heavy\nSpeed=6\nTurretCount=1\nWeaponCount=2\n\
Weapon1=ShortGun\nWeapon2=LongGun\n\n\
[OFFAREA]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=4\nAreaGuardRange=3\nMaxGuardRange=6\n\n\
[ShortGun]\nDamage=50\nROF=20\nRange=4\nWarhead=AP\n\n\
[LongGun]\nDamage=50\nROF=20\nRange=6\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        RuleSet::from_ini(&IniFile::from_str(ini_str)).expect("Phobos-off test rules should parse")
    }

    fn obj<'a>(rules: &'a RuleSet, id: &str) -> &'a ObjectType {
        rules.object(id).expect("test type present")
    }

    fn type_weapon_ranges(rules: &RuleSet, obj: &ObjectType, veterancy: u16) -> [i32; 2] {
        let mut actor =
            crate::sim::game_entity_state::GameEntity::test_default(1, &obj.id, "Test", 0, 0);
        actor.veterancy.set_rank_for_test(veterancy);
        let entities = crate::sim::entity_store::EntityStore::new();
        let interner = crate::sim::intern::test_interner();
        std::array::from_fn(|index| {
            super::super::combat_weapon::weapon_range(
                &actor,
                obj,
                index as i32,
                &entities,
                rules,
                &interner,
            )
        })
    }

    /// A type with no multiple turrets takes the wider of slots 0 and 1.
    fn type_guard_weapon_range(rules: &RuleSet, obj: &ObjectType, veterancy: u16) -> i32 {
        type_weapon_ranges(rules, obj, veterancy)
            .into_iter()
            .max()
            .unwrap_or(0)
    }

    fn multi_weapon_rules() -> RuleSet {
        let ini_str: &str = "\
[General]\nPhobos=yes\n\n\
[VehicleTypes]\n0=MULTIWEAPON\n\n\
[MULTIWEAPON]\nStrength=100\nArmor=heavy\nSpeed=6\n\
MultiWeapon=yes\nMultiWeapon.SelectCount=3\nWeaponCount=4\n\
Weapon1=ShortGun\nWeapon2=LongGun\nWeapon3=FarGun\nWeapon4=TinyGun\n\n\
[ShortGun]\nDamage=50\nROF=20\nRange=4\nWarhead=AP\n\n\
[LongGun]\nDamage=50\nROF=20\nRange=6\nWarhead=AP\n\n\
[FarGun]\nDamage=50\nROF=20\nRange=10\nWarhead=AP\n\n\
[TinyGun]\nDamage=50\nROF=20\nRange=2\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        RuleSet::from_ini(&IniFile::from_str(ini_str)).expect("MultiWeapon test rules parse")
    }

    /// Phobos `GetMultiWeaponRange` (`Hooks.MultiWeapon.cpp`, used by
    /// `GetGuardRange` and the `0x6F90DE` walk bound): the widest of the
    /// `SelectCount` slots, ignoring both slots past the selection count and
    /// the stock slot-0/1 fallback.
    #[test]
    fn multi_weapon_guard_range_uses_select_count() {
        let rules = multi_weapon_rules();
        assert!(rules.phobos());
        let object = obj(&rules, "MULTIWEAPON");
        assert_eq!(object.weapon_count, 4);
        let entity =
            crate::sim::game_entity_state::GameEntity::test_default(1, "MULTIWEAPON", "Test", 0, 0);
        let entities = crate::sim::entity_store::EntityStore::new();
        let interner = crate::sim::intern::test_interner();
        assert_eq!(
            turret_guard_weapon_range(&entity, object, &entities, &rules, &interner),
            10 * 256,
            "Slots 0..3 (Short, Long, Far) are selectable; slot 4 Tiny is not"
        );
        assert_eq!(
            stock_guard_weapon_range(&entity, object, &entities, &rules, &interner),
            6 * 256
        );
        assert_eq!(
            guard_weapon_range(&entity, object, &entities, &rules, &interner),
            10 * 256
        );
    }

    #[test]
    fn guard_without_guard_range_defers_to_can_fire_at() {
        // Retail radius 0 — the acceptance test falls through to the
        // attacker's own can-fire-at query rather than applying a cutoff.
        let rules = test_rules();
        assert_eq!(
            scan_range(
                obj(&rules, "NOGUARD"),
                ScanMission::Guard.literal_mask(),
                type_guard_weapon_range(&rules, obj(&rules, "NOGUARD"), 0),
                false,
                Some(MissionType::Guard),
            ),
            ScanRange::CanFireAt
        );
    }

    /// The mask literals are the whole argument, so pin the consequence: for
    /// one and the same type, Guard and Area Guard must NOT resolve to the same
    /// filter. Guard's caller pushes mask 1 (narrow formula → radius 0 for a
    /// type with no `GuardRange=` → defer to can-fire-at); Area Guard's pushes
    /// mask 2 (doubled formula → a hard cutoff). A regression that made plain
    /// Guard take the doubled radius would collapse these two into one value.
    #[test]
    fn guard_and_area_guard_do_not_share_a_filter() {
        let rules = test_rules();
        for type_id in ["NOGUARD", "WITHGUARD", "ONLYPRIMARY"] {
            let guard = scan_range(
                obj(&rules, type_id),
                ScanMission::Guard.literal_mask(),
                type_guard_weapon_range(&rules, obj(&rules, type_id), 0),
                false,
                Some(MissionType::Guard),
            );
            let area = scan_range(
                obj(&rules, type_id),
                ScanMission::AreaGuard.literal_mask(),
                type_guard_weapon_range(&rules, obj(&rules, type_id), 0),
                false,
                Some(MissionType::AreaGuard),
            );
            assert_ne!(
                guard, area,
                "{type_id}: Guard (mask 1) and Area Guard (mask 2) select different formulas"
            );
            assert!(
                matches!(area, ScanRange::Hard(_)),
                "{type_id}: Area Guard is always a hard cutoff"
            );
        }
        // And the doubling is Area Guard's alone: a type WITH GuardRange keeps
        // it undoubled on Guard.
        assert_eq!(
            scan_range(
                obj(&rules, "WITHGUARD"),
                ScanMission::Guard.literal_mask(),
                type_guard_weapon_range(&rules, obj(&rules, "WITHGUARD"), 0),
                false,
                Some(MissionType::Guard),
            ),
            ScanRange::Hard(9 * 256)
        );
    }

    #[test]
    fn area_guard_prefers_guard_range_over_the_weapon_and_clamps_the_double() {
        // GuardRange=9 wins over max weapon range 6 (proved by the result
        // exceeding the 2 * 6 = 12 the weapon path would give), is itself
        // doubled to 18, and is then clamped to the 16-cell ceiling.
        let rules = test_rules();
        let clamped = scan_range(
            obj(&rules, "WITHGUARD"),
            ScanMission::AreaGuard.literal_mask(),
            type_guard_weapon_range(&rules, obj(&rules, "WITHGUARD"), 0),
            false,
            Some(MissionType::AreaGuard),
        );
        let ScanRange::Hard(leptons) = clamped else {
            panic!("Area Guard always produces a hard cutoff");
        };
        assert!(leptons > 12 * 256, "GuardRange must win: {leptons}");
        assert_eq!(clamped, ScanRange::Hard(16 * 256));
    }

    /// `AreaGuardRange=` replaces `GuardRange=` only while the scanner's
    /// current mission is Area Guard. The override is applied before the native
    /// control mode, so even a mask-1 (control 0) Area Guard scan carries the
    /// override undoubled; plain Guard and Patrol keep the explicit
    /// `GuardRange=`.
    #[test]
    fn area_guard_range_overrides_only_on_area_guard() {
        let rules = test_rules();
        assert!(
            rules.phobos(),
            "AreaGuardRange is a Phobos TechnoType key and must open the switch"
        );
        let object = obj(&rules, "AREAGUARD");
        let range = type_guard_weapon_range(&rules, object, 0);

        assert_eq!(
            scan_range(object, 2, range, false, Some(MissionType::AreaGuard)),
            ScanRange::Hard(6 * 256),
            "AreaGuardRange=3 is doubled on Area Guard's mask2"
        );
        assert_eq!(
            scan_range(object, 1, range, false, Some(MissionType::AreaGuard)),
            ScanRange::Hard(3 * 256),
            "control 0 returns the override undoubled"
        );
        assert_eq!(
            scan_range(object, 1, range, false, Some(MissionType::Guard)),
            ScanRange::Hard(4 * 256),
            "plain Guard keeps GuardRange=4"
        );
        assert_eq!(
            scan_range(object, 2, range, false, Some(MissionType::Patrol)),
            ScanRange::Hard(8 * 256),
            "Patrol does not take AreaGuardRange=3"
        );
    }

    /// `AreaGuardRange=0` is an explicit value, not an absent key. It therefore
    /// takes the usual "highest weapon range" fallback instead of retaining
    /// `GuardRange=9`; the cap applies after the weapon range is doubled.
    #[test]
    fn area_guard_range_zero_falls_back_to_the_highest_weapon() {
        let rules = test_rules();
        let object = obj(&rules, "ZEROAREA");
        let ranges = type_weapon_ranges(&rules, object, 0);
        assert_eq!(ranges, [4 * 256, 6 * 256]);
        let range = ranges[0].max(ranges[1]);
        assert_eq!(guard_range_leptons(object, true), 0);

        assert_eq!(
            scan_range(object, 2, range, false, Some(MissionType::AreaGuard)),
            ScanRange::Hard(12 * 256),
            "AreaGuardRange=0 uses the wider weapon range 6, doubled to 12"
        );
        assert_eq!(
            scan_range(object, 1, range, false, Some(MissionType::Guard)),
            ScanRange::Hard(9 * 256),
            "plain Guard still uses the explicit GuardRange=9"
        );

        // The production scan adapter decides whether it must read the live
        // weapon ranges from the same effective guard value. With
        // AreaGuardRange=0 and GuardRange=9 it must still read them; a check
        // against GuardRange alone would pass [0, 0] and lose the fallback.
        let actor =
            crate::sim::game_entity_state::GameEntity::test_default(1, "ZEROAREA", "Test", 0, 0);
        let mut entities = crate::sim::entity_store::EntityStore::new();
        entities.insert(actor);
        entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(MissionType::AreaGuard),
                0,
            );
        let interner = crate::sim::intern::test_interner();
        assert_eq!(
            object_threat_range(&entities, &interner, 1, &rules),
            12 * 256,
            "object_threat_range reads weapons for an explicit zero AreaGuardRange"
        );
    }

    /// `AreaGuardRange=` is a `Nullable<Leptons>`, so it reads signed: control 0
    /// returns a negative override unchanged, and the ring walk then runs no
    /// rings (native keeps any nonzero radius on that path, `0x006F9056 jne`).
    /// The doubled controls clamp it to zero, and Patrol's floor replaces it
    /// (asked directly: an Area Guard scanner never asks control 2, native only
    /// selects it for mission `0x19` at `0x006F8FFB`).
    #[test]
    fn negative_area_guard_range_reads_signed() {
        let rules = test_rules();
        let object = obj(&rules, "NEGATIVEAREA");
        assert_eq!(guard_range_leptons(object, true), -2 * 256);
        assert_eq!(
            threat_range_leptons(object, 2, 0, Some(MissionType::AreaGuard)),
            0x700,
            "the patrol floor replaces a negative range"
        );
        let range = type_guard_weapon_range(&rules, object, 0);
        assert_eq!(
            scan_range(object, 1, range, false, Some(MissionType::AreaGuard)),
            ScanRange::Hard(-2 * 256),
            "control 0 returns the signed override unchanged"
        );
        assert_eq!(
            scan_range(object, 2, range, false, Some(MissionType::AreaGuard)),
            ScanRange::CanFireAt,
            "a negative doubled range clamps to zero and takes the walk bound"
        );
    }

    /// `MaxGuardRange=` caps the range after the native doubling. Its default
    /// is 16 cells, so an 8-cell AreaGuardRange already reaches the cap; a
    /// smaller per-type cap applies to the doubled value, and Patrol's floor
    /// is applied before the same cap.
    #[test]
    fn max_guard_range_caps_after_doubling() {
        let rules = test_rules();

        let eight = obj(&rules, "EIGHTAREA");
        assert_eq!(
            scan_range(
                eight,
                ScanMission::AreaGuard.literal_mask(),
                type_guard_weapon_range(&rules, eight, 0),
                false,
                Some(MissionType::AreaGuard),
            ),
            ScanRange::Hard(16 * 256),
            "8 cells doubled is the default 16-cell MaxGuardRange"
        );

        let custom = obj(&rules, "MAXCUSTOM");
        assert_eq!(
            scan_range(
                custom,
                ScanMission::AreaGuard.literal_mask(),
                type_guard_weapon_range(&rules, custom, 0),
                false,
                Some(MissionType::AreaGuard),
            ),
            ScanRange::Hard(10 * 256),
            "AreaGuardRange=9 doubles to 18, then MaxGuardRange=10 caps it"
        );

        let patrol = obj(&rules, "PATROLMAX");
        assert_eq!(
            scan_range(
                patrol,
                ScanMission::AreaGuard.literal_mask(),
                type_guard_weapon_range(&rules, patrol, 0),
                false,
                Some(MissionType::Patrol),
            ),
            ScanRange::Hard(6 * 256),
            "Patrol's 7-cell floor is applied before MaxGuardRange=6, so the cap wins"
        );

        // Phobos' `AreaThreats` candidate check reads the same owner
        // (`object_threat_range`), so the cap has to arrive there too.
        let scanner =
            crate::sim::game_entity_state::GameEntity::test_default(1, "MAXCUSTOM", "Test", 0, 0);
        let mut entities = crate::sim::entity_store::EntityStore::new();
        entities.insert(scanner);
        entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(MissionType::AreaGuard),
                0,
            );
        let interner = crate::sim::intern::test_interner();
        assert_eq!(
            object_threat_range(&entities, &interner, 1, &rules),
            10 * 256,
            "the AreaThreats candidate range is the same capped GetGuardRange(1)"
        );
    }

    /// Native `GetGuardRange`'s own fallback, `0x00707ED0..0x00707F08`, takes
    /// the wider of slots 0 and 1 for every type: it pushes the literals `1`
    /// and `0` and never calls `HasMultipleTurrets @ 0x717880`. Phobos'
    /// replacement takes the current turret's slot instead, and so does the
    /// native walk bound (`0x006F9068..0x006F908E`). The switch picks between
    /// the two shapes for `GetGuardRange`, so a stock game keeps 12 cells.
    #[test]
    fn turreted_types_take_the_current_slot_only_under_phobos() {
        let rules = test_rules();
        let interner = crate::sim::intern::test_interner();
        let entities = crate::sim::entity_store::EntityStore::new();
        let mut actor =
            crate::sim::game_entity_state::GameEntity::test_default(1, "TURRETED", "Test", 0, 0);
        let object = obj(&rules, "TURRETED");
        assert!(rules.phobos());
        assert_eq!(object.turret_count, 1, "multiple turrets");
        assert!(!object.is_gattling);

        actor.set_gunner_selection_for_test(0, -1);
        assert_eq!(
            turret_guard_weapon_range(&actor, object, &entities, &rules, &interner),
            4 * 256,
            "the current-slot shape reads slot 0"
        );
        assert_eq!(
            stock_guard_weapon_range(&actor, object, &entities, &rules, &interner),
            6 * 256,
            "native GetGuardRange takes the wider slot whatever the turret"
        );
        assert_eq!(
            guard_weapon_range(&actor, object, &entities, &rules, &interner),
            4 * 256,
            "a Phobos game takes the current turret"
        );
        actor.set_gunner_selection_for_test(1, -1);
        assert_eq!(
            stock_guard_weapon_range(&actor, object, &entities, &rules, &interner),
            6 * 256
        );
        assert_eq!(
            turret_guard_weapon_range(&actor, object, &entities, &rules, &interner),
            6 * 256,
            "slot 1 is the long gun"
        );

        // Through the range scalar: mode1 doubles the shape the game selected.
        // The stock shape answers 12 cells for both slots.
        let scan = |range: i32| {
            scan_range(
                object,
                ScanMission::AreaGuard.literal_mask(),
                range,
                false,
                None,
            )
        };
        let stock = stock_guard_weapon_range(&actor, object, &entities, &rules, &interner);
        assert_eq!(scan(stock), ScanRange::Hard(12 * 256));
        actor.set_gunner_selection_for_test(0, -1);
        let stock = stock_guard_weapon_range(&actor, object, &entities, &rules, &interner);
        assert_eq!(scan(stock), ScanRange::Hard(12 * 256));
        let turret = turret_guard_weapon_range(&actor, object, &entities, &rules, &interner);
        assert_eq!(scan(turret), ScanRange::Hard(8 * 256));

        // A game where Phobos does not play keeps the native shape even with a
        // turret selection: the switch, not the type, decides.
        let stock_rules = phobos_off_rules();
        assert!(!stock_rules.phobos());
        let stock_object = obj(&stock_rules, "TURRETED");
        assert_eq!(
            guard_weapon_range(&actor, stock_object, &entities, &stock_rules, &interner),
            6 * 256,
            "without Phobos GetGuardRange keeps the wider of slots 0 and 1"
        );

        // IsGattling keeps the native wider-of-two selection.
        let gattling = obj(&rules, "GATTLETURRET");
        assert!(gattling.is_gattling);
        let gunner = crate::sim::game_entity_state::GameEntity::test_default(
            2,
            "GATTLETURRET",
            "Test",
            0,
            0,
        );
        assert_eq!(
            turret_guard_weapon_range(&gunner, gattling, &entities, &rules, &interner),
            6 * 256
        );
    }

    /// `[General] Phobos=no` keeps both keys from binding. Their readers parse
    /// them so the switch can see them, but a game that does not play Phobos
    /// clears them (`rules/ruleset/loading.rs`): `GetGuardRange` keeps
    /// `GuardRange=` and the native 0x1000 cap.
    #[test]
    fn phobos_guard_range_keys_need_the_switch() {
        let rules = phobos_off_rules();
        assert!(!rules.phobos());
        let object = obj(&rules, "OFFAREA");
        assert_eq!(object.area_guard_range, None, "the override is cleared");
        assert_eq!(
            object.max_guard_range, 4096,
            "the cap returns to the 16-cell constructor default"
        );
        assert_eq!(
            guard_range_leptons(object, true),
            4 * 256,
            "Area Guard keeps GuardRange=4, not AreaGuardRange=3"
        );
        // GuardRange=4 doubled is 8 cells. AreaGuardRange=3 would give 6 and
        // MaxGuardRange=6 would cap GuardRange at 6, so 8 proves both keys are
        // inert.
        assert_eq!(
            scan_range(
                object,
                ScanMission::AreaGuard.literal_mask(),
                0,
                false,
                Some(MissionType::AreaGuard),
            ),
            ScanRange::Hard(8 * 256)
        );
    }

    /// `tools/spatial_oracle/threat_range_cargo.json`: original
    /// `GetWeaponRange 0x007012C0` and `Threat_Range 0x00707E60` on a Unit
    /// transport, closed and open-topped, with infantry and unit riders.
    /// All four recorded scalar modes go through the shared range owner;
    /// the scanner adapter separately covers Hunt, Guard and Area Guard.
    #[test]
    fn original_threat_range_and_cargo_rows() {
        use crate::sim::combat::combat_weapon::weapon_range;
        use crate::sim::entity_store::EntityStore;
        use crate::sim::game_entity_state::GameEntity;
        use crate::sim::passenger_state::{PassengerCargo, PassengerRole};

        let payload: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/threat_range_cargo.json",
        ))
        .unwrap();
        assert_eq!(payload["modes"], serde_json::json!([-1, 0, 1, 2]));
        let rows = payload["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 26);
        let lookup = |group: &serde_json::Value, defaults: &serde_json::Value, key: &str| {
            group.get(key).unwrap_or(&defaults[key]).clone()
        };
        // Ranges are whole multiples of 128 leptons, exact as `Range=` cells.
        let cells = |leptons: i64| format!("{}", leptons as f64 / 256.0);
        let veterancy = |value: serde_json::Value| (value.as_f64().unwrap() * 100.0) as u16;
        let weapon_keys = |turreted: bool| {
            if turreted {
                ["Weapon1", "Weapon2", "EliteWeapon1", "EliteWeapon2"]
            } else {
                ["Primary", "Secondary", "ElitePrimary", "EliteSecondary"]
            }
        };
        for row in rows {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let defaults = &payload["defaults"];
            let mut infantry = String::new();
            let mut vehicles = String::from("0=TRN\n");
            let mut sections = String::new();
            let mut weapons = |owner: &str, spec: &serde_json::Value, turreted: bool| -> String {
                let mut keys = String::new();
                for (slot, key) in ["slot0", "slot1", "elite_slot0", "elite_slot1"]
                    .into_iter()
                    .zip(weapon_keys(turreted))
                {
                    if let Some(range) = spec[slot].as_i64() {
                        keys += &format!("{key}={owner}{slot}\n");
                        sections += &format!(
                            "[{owner}{slot}]\nDamage=10\nWarhead=WH\nRange={}\n",
                            cells(range)
                        );
                    }
                }
                keys
            };
            let transport_weapons = {
                let mut spec = defaults["weapons"].clone();
                for (key, value) in input
                    .get("weapons")
                    .and_then(|group| group.as_object())
                    .into_iter()
                    .flatten()
                {
                    spec[key] = value.clone();
                }
                weapons("TRN", &spec, false)
            };
            let open_topped = lookup(input, defaults, "open_topped").as_i64().unwrap() != 0;
            let guard_range = lookup(input, defaults, "guard_range").as_i64().unwrap();
            let mut types = format!(
                "[TRN]\nStrength=100\nOpenTopped={}\nGuardRange={}\n{transport_weapons}",
                if open_topped { "yes" } else { "no" },
                cells(guard_range),
            );
            let riders: Vec<serde_json::Value> = input
                .get("passengers")
                .and_then(|list| list.as_array())
                .cloned()
                .unwrap_or_default();
            let rider_defaults = &payload["passenger_defaults"];
            for (index, rider) in riders.iter().enumerate() {
                let rider_type = format!("P{index}");
                let turret_count = lookup(rider, rider_defaults, "turret_count")
                    .as_i64()
                    .unwrap();
                let mut spec = rider_defaults.clone();
                for (key, value) in rider.as_object().unwrap() {
                    spec[key] = value.clone();
                }
                let keys = weapons(&rider_type, &spec, turret_count > 0);
                if lookup(rider, rider_defaults, "class") == "unit" {
                    vehicles += &format!("{}={rider_type}\n", index + 1);
                } else {
                    infantry += &format!("{index}={rider_type}\n");
                }
                types += &format!(
                    "[{rider_type}]\nStrength=100\nTurretCount={turret_count}\nWeaponCount=2\n{keys}"
                );
            }
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[InfantryTypes]\n{infantry}[VehicleTypes]\n{vehicles}[AircraftTypes]\n\
                 [BuildingTypes]\n{types}{sections}[WH]\nVerses=100%,100%,100%,100%,100%,\
                 100%,100%,100%,100%,100%,100%\n"
            )))
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));

            let mut entities = EntityStore::new();
            let mut cargo = PassengerCargo::new(5, 100.0);
            for (index, rider) in riders.iter().enumerate().rev() {
                let id = 10 + index as u64;
                let mut passenger =
                    GameEntity::test_default(id, &format!("P{index}"), "Test", 0, 0);
                passenger.veterancy.set_rank_for_test(veterancy(lookup(
                    rider,
                    rider_defaults,
                    "veterancy",
                )));
                let current = lookup(rider, rider_defaults, "current_weapon")
                    .as_u64()
                    .unwrap();
                passenger.set_gunner_selection_for_test(current as i32, -1);
                passenger
                    .set_passenger_role_for_test(PassengerRole::inside_for_test(1, open_topped));
                entities.insert(passenger);
                cargo.board_forced_chain(&[(id, 1.0)]);
            }
            let mut transport = GameEntity::test_default(1, "TRN", "Test", 0, 0);
            transport
                .veterancy
                .set_rank_for_test(veterancy(lookup(input, defaults, "veterancy")));
            transport.set_passenger_role_for_test(PassengerRole::transport(cargo));
            let interner = crate::sim::intern::test_interner();
            let obj = rules.object("TRN").unwrap();

            let ranges: [i32; 2] = std::array::from_fn(|index| {
                weapon_range(&transport, obj, index as i32, &entities, &rules, &interner)
            });
            assert_eq!(serde_json::json!(ranges), row["weapon_range"], "{name}");
            // No Phobos override here: the native wider-of-two selection,
            // asked of the production owner rather than re-derived here.
            let range = stock_guard_weapon_range(&transport, obj, &entities, &rules, &interner);
            let expected = |leptons: i64| match leptons {
                -1 => ScanRange::NoCutoff,
                0 => ScanRange::CanFireAt,
                leptons => ScanRange::Hard(leptons as i32),
            };
            let native = row["threat_range"].as_array().unwrap();
            for (index, mode) in [-1, 0, 1, 2].into_iter().enumerate() {
                assert_eq!(
                    threat_range_leptons(obj, mode, range, None),
                    native[index].as_i64().unwrap() as i32,
                    "{name}: scalar mode {mode}"
                );
            }
            for (mode, mission) in [
                (0, ScanMission::Hunt),
                (1, ScanMission::Guard),
                (2, ScanMission::AreaGuard),
            ] {
                assert_eq!(
                    scan_range(obj, mission.literal_mask(), range, false, None),
                    expected(native[mode].as_i64().unwrap()),
                    "{name}: {mission:?}"
                );
            }
            assert_eq!(
                scan_range(obj, 2, range, false, Some(MissionType::Patrol)),
                expected(native[3].as_i64().unwrap()),
                "{name}: Patrol selects native mode2",
            );
            assert_eq!(
                scan_range(obj, 1, range, false, Some(MissionType::Patrol)),
                expected(native[1].as_i64().unwrap()),
                "{name}: Foot688-coerced Patrol still selects mode0",
            );
        }
    }
}
