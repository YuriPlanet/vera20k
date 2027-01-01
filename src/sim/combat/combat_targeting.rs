//! Target acquisition and retaliation for the combat system.
//!
//! Handles two responsibilities:
//! 1. **Target acquisition** — finding the best hostile target for an idle or
//!    attack-moving unit within its guard/weapon range.
//! 2. **Retaliation** — [`should_retaliate`], `TechnoClass::ShouldRetaliate`'s
//!    gate list, which ReceiveDamage asks before turning a damaged object on
//!    its attacker.
//!
//! ## Target priority
//! `TechnoClass::Greatest_Threat @ 0x006F8DF0` scores every candidate the walk
//! reaches and keeps the maximum, ties going to whatever the walk saw first.
//! The walk, the score and the candidate gates live in
//! [`super::greatest_threat`]; this module owns the snapshot the scan runs on
//! and the retaliation gate.
//!
//! ## Scan radius
//! How far the scan reaches is a property of the attacker and of the threat
//! mask its CALLER pushed, not of the candidate — see [`super::threat_range`].
//! A unit on Area Guard acquires roughly twice as far out as the same unit on
//! plain Guard, and a unit on Hunt is not walking cell rings at all.
//!
//! ## Auto-deploy on target acquisition
//! Targeting NEVER initiates a deploy transition. A walking GGI that acquires
//! an air target uses its Secondary weapon in place — it does not auto-deploy.
//! This matches the original's behavior: deploy is a player-driven command,
//! never triggered by AI target acquisition. Verified by grepping every writer
//! of class deployment state — only the deployment owners
//! advance set it.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/ (RuleSet) and sim/components.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use super::TargetKind;
use super::combat_weapon::{
    attacker_facts_with_gattling_stage, is_ally_by_object, techno_target_facts,
};
use super::phobos_multiweapon::{WeaponSelectionWorld, what_weapon_should_i_use_with_world};
use super::threat_range::{self, ScanMission};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::bomb::BombList;
use crate::sim::capture_manager::capture_manager_is_full;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{
    MaskedX87Chop53 as X87Chop53, MaskedX87Ordering as X87Ordering, MaskedX87Value,
};

/// Apply the same choice to automatic acquisition and retaliation, including
/// recorded VERA seats. Direct sabotage orders bypass the normal gun scan.
pub(crate) fn skip_hard_auto_target(
    house: Option<&crate::sim::house_state::HouseState>,
    human: bool,
    actor: &GameEntity,
    obj: &ObjectType,
    target: &ObjectType,
    rules: &RuleSet,
) -> bool {
    !human
        && (obj.category == crate::rules::object_type::ObjectCategory::Infantry || obj.gunner)
        && target.category != crate::rules::object_type::ObjectCategory::Infantry
        && house.is_some_and(|h| {
            h.commander_controls_units(rules)
                && h.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen)
        })
        && super::combat_weapon::personnel_fire_only(
            obj,
            actor.veterancy.rank(),
            actor.current_weapon_number(),
            rules,
        )
}

pub use super::combat_weapon::GarrisonSnapshot;

/// Snapshot of an attacker's state for target scanning.
/// Extracted to avoid borrow conflicts during entity iteration.
#[derive(Clone, Copy)]
pub struct AttackerSnapshot {
    pub stable_id: u64,
    pub owner: InternedId,
    pub category: EntityCategory,
    /// What the attacker is firing at — entity ID or cell coord.
    /// Cell targets skip friendly-fire checks (the player explicitly chose
    /// this cell).
    pub target: TargetKind,
    pub pos_rx: u16,
    pub pos_ry: u16,
    pub pos_z: u8,
    pub pos_exact_z_leptons: Option<i32>,
    pub sub_x: SimFixed,
    pub sub_y: SimFixed,
    pub type_id: InternedId,
    pub veterancy: u16,
    pub barrel_facing: Option<crate::sim::movement::FacingClass>,
    /// Body FacingClass (`+0x388`), including infantry fire-start snaps and
    /// vehicle turns. Facing gates and emission read its full 16-bit value.
    pub hull_facing: crate::sim::movement::FacingClass,
    /// Garrison state — present only for garrisoned buildings (IsOccupied).
    pub garrison: Option<GarrisonSnapshot>,
    /// The threat mask this scan's CALLER pushed — `Greatest_Threat`'s second
    /// argument, always a literal in retail. It selects the radius formula
    /// (Area Guard reaches roughly twice as far as plain Guard) and, for mask
    /// 0, the scan topology itself.
    pub scan_mission: ScanMission,
    /// Call-local arguments of a building's synchronous FireAt. Its caller
    /// already admitted GetFireError; no deferred queue retains the shot.
    pub building_shot: Option<super::BuildingShot>,
}

// A service or boarding order owns the hull and its firing passengers.
// A move can still clear an exit, and explicit repair orders still work.
fn vehicle_on_hold(houses: &Houses, unit: &GameEntity) -> bool {
    let id = if unit.category().is_unit() || unit.category().is_aircraft() {
        unit.stable_id()
    } else if let Some(id) = unit.passenger_role().open_transport_id() {
        id
    } else {
        return false;
    };
    houses.get(&unit.owner()).is_some_and(|house| house.holds_vehicle(id))
}

/// `attacker_id`'s `Greatest_Threat` through its `+0x3C4` override, the one
/// port every scan asks: `TechnoClass::Retaliate_And_Scan @ 0x00709820`
/// (vt+0x39C for every class, Aircraft included) and the direct `+0x3C4`
/// calls (team script actions, Mission_Rescue, the aircraft's own
/// Mission_Hunt and others). Neither `Greatest_Threat` nor the Foot override
/// (`0x004D9920`) tests ammo or `Is_Armed`. A caller that wants an armed
/// scanner asks `CanAcquireTarget @ 0x007091D0` first (the passive gate, Foot
/// Mission_AreaGuard at `0x004D6ED9`), whose `Is_Armed` has no ammo term;
/// Foot Mission_Hunt (`0x004D5392`) and Arrival_Target_Handler scan without
/// it, and Aircraft Mission_Hunt (`0x00414A80`) checks its own ammo. Reports
/// the target and whether the concrete dispatch reached Foot.
///
/// `terrain` is threaded through for the 3D InRange check; when `None`
/// (headless tests, no map loaded), the range check falls back to the
/// existing 2D behavior.
///
/// `mask` is `Greatest_Threat`'s second argument. Every caller pushes a literal
/// — `0` from `FootClass::Mission_Hunt @ 0x004D5373`, `1` from the common Techno
/// AI body and from `FUN_0051F330`'s in-place re-acquire (`vt+0x3C4(1, ...)`),
/// `2` from `FootClass::Mission_AreaGuard` — and mask 0 selects a different scan
/// topology entirely, not a wider radius. So it is a parameter here rather than
/// something read off the entity. [`super::threat_range::scan_mission_for`]
/// remains, for the passive callsites whose literal genuinely depends on which
/// mission dispatched them.
///
/// What the literal is NOT is what `TechnoClass::Greatest_Threat` finally sees:
/// the scanner's `+0x3C4` override rewrites it first, which
/// [`super::greatest_threat::greatest_threat`] applies ([`super::threat_mask`]);
/// including Foot+688's coercion to `(mask & ~2) | 1` (`0x004D9931`).
/// The world dispatch commits Foot's empty-result latch write before any
/// subsequent class target assignment.
///
/// `zone_grid` is `MapClass`'s per-movement-zone connectivity, which mask 0 uses
/// to refuse candidates its own movement zone cannot reach.
pub(crate) fn greatest_threat_for_entity(
    entities: &EntityStore,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    fog: Option<&FogState>,
    terrain: Option<&ResolvedTerrainGrid>,
    require_playfield_membership: bool,
    mask: ScanMission,
    zone_grid: Option<&crate::sim::pathfinding::zone::ZoneGrid>,
    los: super::line_of_fire::LineOfFireInputs<'_>,
    fire_world: Option<super::greatest_threat::ScanWorld<'_>>,
    scan_coord: Option<[i32; 3]>,
    threat_gate: Option<super::greatest_threat::ThreatGateContext<'_>>,
) -> super::greatest_threat::ThreatScanOutcome {
    let Some((slot, entity)) = entities.get_in_hot_slot(attacker_id) else {
        return super::greatest_threat::ThreatScanOutcome::default();
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return super::greatest_threat::ThreatScanOutcome::default();
    };
    if fire_world.is_some_and(|w| vehicle_on_hold(w.houses, entity)) {
        return super::greatest_threat::ThreatScanOutcome::on_hold();
    }
    // Dummy target: no current target when acquiring fresh.
    let snapshot = AttackerSnapshot {
        scan_mission: mask,
        ..build_attacker_snapshot(
            entity,
            entities.body_facing_at(slot),
            entities.mission_at(slot),
            TargetKind::Entity(0),
            None,
        )
    };
    super::greatest_threat::greatest_threat(
        entities,
        occupancy,
        rules,
        interner,
        &snapshot,
        obj,
        fog,
        terrain,
        require_playfield_membership,
        zone_grid,
        los,
        fire_world,
        scan_coord,
        threat_gate,
    )
}

/// SelectWeapon (vt+0x2E4) of `victim` against `source`, as ShouldRetaliate
/// (`0x007088DB`) and ReceiveDamage's reach gate (`0x00702A5D`) each call it.
/// An occupied building answers slot 0 (ladder arm B), and its GetWeapon
/// answers the occupant's weapon for every slot (`0x004526F0`). The index is
/// the ladder's; GetFireError judges it.
pub(crate) fn retaliation_weapon_index(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    victim: &GameEntity,
    victim_type: &ObjectType,
    source: &GameEntity,
    source_type: &ObjectType,
) -> i32 {
    let allied = is_ally_by_object(Some(alliances), interner, victim.owner(), source.owner());
    let source_as_target = techno_target_facts(
        source,
        entities.cloak(source.stable_id()),
        entities.status(source.stable_id()).unwrap_or_default(),
        source_type,
        terrain,
        allied,
        binary_frame as i32,
        rules,
        interner,
    )
    .with_health(
        entities
            .get_with_core(source.stable_id())
            .map_or(0, |(_, core)| core.health().current()),
    );
    let world = WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: None,
    };
    what_weapon_should_i_use_with_world(
        rules,
        victim,
        entities,
        terrain,
        Some(&world),
        Some(alliances),
        interner,
        victim_type,
        &attacker_facts_with_gattling_stage(
            victim,
            entities.mission(victim.stable_id()).unwrap_or_default(),
            victim_type,
            entities.gattling(victim.stable_id()).stage(),
        ),
        Some(&source_as_target),
        |index| {
            super::combat_weapon::get_weapon(victim, victim_type, index, entities, rules, interner)
        },
    )
}

/// Phobos `CanAttackMindControlled` (`Ext/Techno/Hooks.Misc.cpp:647`,
/// hooks `0x6F88BF` and `0x7089E8`): whether `retaliator` may automatically
/// target or retaliate against `controlled` during the mind-control threat
/// delay. An uncontrolled target (including a permanent-control victim, which
/// writes no controller), a berserk retaliator, a missing controller or
/// manager/node, or a retaliator not allied to the capture's original owner
/// are all allowed. Only an allied retaliator waits until the victim's
/// `BeControlledThreatFrame <= CurrentFrame`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mind_control_threat_blocked(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: Option<&HouseAlliances>,
    rules: &RuleSet,
    retaliator_owner: InternedId,
    retaliator_berserk: bool,
    controlled: &GameEntity,
    current_frame: i32,
) -> bool {
    if !rules.phobos() || retaliator_berserk {
        return false;
    }
    let Some(controller_id) = controlled.seldom.mind_control.controller() else {
        return false;
    };
    let Some(original_owner) = entities
        .get(controller_id)
        .and_then(|controller| controller.capture_manager())
        .and_then(|manager| manager.original_owner(controlled.stable_id()))
    else {
        return false;
    };
    if !is_ally_by_object(alliances, interner, retaliator_owner, original_owner) {
        return false;
    }
    controlled.seldom.mind_control.controlled_threat_frame() > current_frame
}

/// `TechnoClass::ShouldRetaliate @ 0x007087C0`, whose only caller is
/// `TechnoClass::ReceiveDamage @ 0x00702A43`: whether the damaged `victim`
/// turns on `source`. Every gate is a pure read (no RNG), taken in native
/// order.
pub(crate) fn should_retaliate(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entity_store: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    string_interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    victim_id: u64,
    source_id: u64,
) -> bool {
    use crate::rules::object_type::Ability;
    let entities = entity_store;
    let interner = string_interner;
    let (Some((victim_slot, victim)), Some(source)) =
        (entities.get_in_hot_slot(victim_id), entities.get(source_id))
    else {
        return false;
    };
    let victim_core = entities.core_at(victim_slot);
    let victim_target = victim_core.attack_target().target();
    let victim_status = victim_core.status();
    let victim_mission = entities.mission_at(victim_slot);
    // The receiver asks only in its surviving arms; a victim the represented
    // lifecycle already retired cannot be one.
    if !victim_status.reachable_in_cell_list(victim_core.is_alive()) {
        return false;
    }
    let (Some(victim_type), Some(source_type)) = (
        interner.object_type(victim.type_ref(), rules),
        interner.object_type(source.type_ref(), rules),
    ) else {
        return false;
    };
    let house = houses.get(&victim.owner());
    let human = house.is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
    // VERA: a Wasm module's `DisableTargeting` (`ext_state::modifiers`).
    if victim.module_targeting_disabled() || vehicle_on_hold(houses, victim) {
        return false;
    }
    // `0x007087DD` CanRetaliate; `0x007087EB` a slave (SlaveOwner `+0x2DC`);
    // `0x007087F9` a slaver (SlaveManager `+0x2D8`). A slave freed by its
    // master's death (`0x006B0B73`) retaliates again.
    // Ares7087EB ->1004B2D0 refuses a driverless victim before the slave gates.
    if rules.ares() && victim.driver_killed() {
        return false;
    }
    if skip_hard_auto_target(
        house, human, victim, victim_type, source_type, rules,
    ) || !victim_type.can_retaliate
        || victim.seldom.slave.owner().is_some()
        || slave_managers.get(victim_id).is_some()
    {
        return false;
    }
    // `0x00708807..0x0070881F`: draining (`+0x1CC`) for a house that is not
    // human (`House+0x1EC`).
    if victim.drain.target().is_some() && !house.is_some_and(|house| house.is_human()) {
        return false;
    }
    // `0x0070882F` a full CaptureManager (being controlled is no gate);
    // `0x0070883C` a SpawnManager; `0x0070884A` a human's object that already
    // has a Target; `0x00708867` the mission's `Retaliate=`.
    if capture_manager_is_full(entities, interner, victim.stable_id(), rules)
        || spawn_managers.get(victim_id).is_some()
        || ((human || rules.npatch_fixes()) && victim_target.is_some())
        || crate::sim::mission::control::current_control(rules, &victim_mission)
            .is_some_and(|entry| !entry.retaliate)
    {
        return false;
    }
    // `0x00708880`: the owner's one-way alliance with the source's house;
    // `0x00708899`: the source is disguised to the owner (vt+0xC8).
    let allied = is_ally_by_object(Some(alliances), interner, victim.owner(), source.owner());
    if allied
        || (source.is_disguised_to(victim.owner(), Some(fog), Some(alliances), interner)
            && !crate::sim::cloak_disguise::vera_recognizes_motion_or_fire(
                house,
                human,
                source,
                source_type,
                session.binary_frame(),
            ))
    {
        return false;
    }
    // Every weapon read below goes through GetWeapon (vt+0x3F8), which for an
    // occupied building answers its firing occupant's weapon for every slot
    // (`BuildingClass::GetWeapon @ 0x004526F0`).
    let mut subject = super::fire_error_world::FireSubject {
        occupancy,
        entities: entity_store,
        spawn_managers,
        bombs,
        voxel_anims,
        interner: string_interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer: victim,
        obj: victim_type,
        target: Some(TargetKind::Entity(source_id)),
        weapon_index: 0,
    };
    // The firer's half of the facts, read once for both questions below:
    // only the weapon changes between them, which it does not read.
    let firer_part = subject.firer_part();
    // `0x007088A7` GetWeaponDamageValue(-1) > 0 (a healer never retaliates);
    // `0x007088BC` Is_Armed (`BuildingClass::Is_Armed @ 0x00458DB0` answers
    // true for an occupied building).
    if subject.weapon_damage_value_with(&firer_part) <= 0
        || !super::combat_weapon::is_armed(victim, victim_type, entity_store, rules, interner)
    {
        return false;
    }
    // `0x007088CA..0x007088FF`: SelectWeapon(source), then GetFireError
    // without the range test (vt+0x3BC); Illegal or Cant refuses.
    subject.weapon_index = retaliation_weapon_index(
        entity_store,
        string_interner,
        alliances,
        houses,
        bombs,
        terrain,
        session.binary_frame(),
        rules,
        victim,
        victim_type,
        source,
        source_type,
    );
    if matches!(
        subject.fire_error_with(&firer_part, false),
        super::fire_error::FireError::Illegal | super::fire_error::FireError::Cant
    ) {
        return false;
    }
    if human {
        // `0x00708905..0x007089A5`: a human's C4 infantryman, or a rank that
        // holds C4, leaves a building source alone.
        if source.category().is_structure()
            && ((victim.category().is_infantry() && victim_type.c4)
                || super::veterancy::has_weapon_ability(
                    victim.veterancy.rank_kind(),
                    victim_type,
                    Ability::C4,
                ))
        {
            return false;
        }
        // `0x007089AF..0x007089E2`: a human's unit that deploys into an
        // `Artillary=` building (none in retail).
        if victim.category().is_unit()
            && victim_type
                .deploys_into
                .as_deref()
                .and_then(|building| rules.object(building))
                .is_some_and(|building| building.artillary)
        {
            return false;
        }
    }
    // Phobos hook `0x7089E8` (`TechnoClass_AllowedToRetaliate_AttackMindControlledDelay`):
    // applied to every victim after the human C4/artillery checks and before
    // the human mission gate.
    if mind_control_threat_blocked(
        entities,
        interner,
        Some(alliances),
        rules,
        victim.owner(),
        entities.berserk_is_active(victim_id),
        source,
        session.binary_frame() as i32,
    ) {
        return false;
    }
    if human {
        // 0x007089E8..0x00708A26 admits Guard, Area Guard and Patrol.
        // Attack-move travels on Move. Outside campaigns its scans skip passive houses.
        // Let the hit itself identify a neutral attacker during that order.
        if !rules.general.player_return_fire && !victim.category().is_structure() {
            use crate::sim::mission::MissionType;
            match victim_mission.current().known() {
                Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Patrol) => {}
                Some(MissionType::Move)
                    if victim.seldom.mega_mission.is_attack_move()
                        && houses
                            .get(&source.owner())
                            .is_some_and(|h| h.multiplay_passive()) => {}
                _ => return false,
            }
        }
    }
    // `0x00708A2C..0x00708A54`: a member of a `Suicide=` team.
    if !victim.category().is_structure()
        && teams
            .member_team_type(victim_id)
            .is_some_and(|team_type| team_type.suicide)
    {
        return false;
    }
    // `0x00708A5A..0x00708AA8`: a computer house keeps a current object
    // target (the `+0x14` Object flag, `0x00708A73`) whose raw float10 threat
    // score is strictly greater; under
    // [`RuleSet::retaliation_keeps_equal_threat_target`], one as great too.
    if !human && let Some(TargetKind::Entity(current_id)) = victim_target {
        let victim_enemy = house.and_then(|house| house.enemy_house());
        // Native ShouldRetaliate pushes `&NullCoord` (`0x00708A89`/`0x00708A9A`) and
        // uses the scorer house's coefficient set (`HOUSE_SELECTS_OWN_COEFFICIENTS`).
        // Both scores read the same victim and coefficients; resolve them once
        // instead of loading the scorer and its type per candidate.
        let coefficients = super::greatest_threat::ThreatCoefficients::resolve(
            rules,
            victim_type,
            super::greatest_threat::HOUSE_SELECTS_OWN_COEFFICIENTS,
        );
        let scorer = super::greatest_threat::ThreatScorer::new(
            victim,
            victim_status,
            victim_mission,
            victim_type,
            terrain,
        );
        let frame = session.binary_frame() as i32;
        let world = WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(occupancy),
        };
        let score = |candidate_id| {
            super::greatest_threat::calculate_threat_score_prepared(
                entities,
                &scorer,
                candidate_id,
                rules,
                interner,
                terrain,
                Some(alliances),
                Some(&world),
                coefficients,
                super::greatest_threat::ThreatReference::NullCoord,
                victim_enemy,
                frame,
            )
        };
        let score_pair = if current_id == source_id {
            // Both calls read the same (victim, candidate, frame) state
            // and no write happens between them; compute once.
            score(source_id).map(|score| (score, score))
        } else {
            match (score(current_id), score(source_id)) {
                (Some(current_score), Some(source_score)) => Some((current_score, source_score)),
                _ => None,
            }
        };
        if let Some((current_score, source_score)) = score_pair
            && retaliation_score_refuses(
                current_score,
                source_score,
                rules.retaliation_keeps_equal_threat_target(),
            )
        {
            return false;
        }
    }
    // `0x00708AAA..0x00708AC3`: a Foot never turns on the parasite eating it.
    if entities.parasite(victim_id).eater() == Some(source_id) {
        return false;
    }
    // `0x00708AC5..0x00708B09`: the selected weapon's Verses against the
    // source's armour must exceed the single 0.01 (`0x007F4E34`), so a 1%
    // warhead does retaliate and 0% (or NaN) does not. A missing weapon or
    // warhead skips the test and retaliates (`0x00708AD4`, `0x00708ADE`).
    subject
        .weapon_at(subject.weapon_index)
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_none_or(|warhead| {
            // Ares 3.0 hook100543E0 replaces only this original threshold
            // with the independently retained Retaliate flag.
            warhead
                .interaction(crate::sim::shield::warhead_armor_for_target(
                    interner, rules, source, warhead,
                ))
                .can_retaliate()
        })
}

/// VERA ergonomic return-fire gate for Slave Miners (`SMIN` / `YAREFN`) whose
/// native `ShouldRetaliate` is refused at `0x007087F9` (`SlaveManager` owner).
///
/// Ordinary enemy-player attackers are already acquired automatically via
/// `OpportunityFire` / `Guard` scans (`Greatest_Threat`). Attackers skipped by
/// passive scans — `MultiplayPassive` (`Neutral`) freed slaves or harvesters /
/// freed slaves spared by VERA's No Harvester Auto-Attack option — would
/// otherwise beat a Slave Miner without response. When this answers `true`, the
/// caller sets `TarCom` only (no `Override_Mission`, no `NavCom` clear) so a
/// driving `SMIN` fires on the move and a deployed `YAREFN` keeps harvesting,
/// strictly against attackers already within weapon range.
pub(crate) fn slave_miner_should_return_fire(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entity_store: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    string_interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    victim_id: u64,
    source_id: u64,
) -> bool {
    let Some(manager) = slave_managers.get(victim_id) else {
        return false;
    };
    if manager.state() == crate::sim::slave_manager::ManagerState::PackingUp {
        return false;
    }
    let entities = entity_store;
    let interner = string_interner;
    let Some((victim, core, mission)) = entities.get_with_core_and_mission(victim_id) else {
        return false;
    };
    let Some((source, source_core)) = entities.get_with_core(source_id) else {
        return false;
    };
    if !core.status().reachable_in_cell_list(core.is_alive())
        || mission.is_constructing_or_selling()
        || matches!(
            mission.queued().known(),
            Some(
                crate::sim::mission::MissionType::Selling
                    | crate::sim::mission::MissionType::Construction
            )
        )
        || !source_core
            .status()
            .reachable_in_cell_list(source_core.is_alive())
    {
        return false;
    }
    let mission_admitted = match victim.category() {
        // A mobile miner must be on a mission that runs the passive scan
        // to release the target once it leaves range.
        EntityCategory::Unit => matches!(
            mission.current().known(),
            Some(crate::sim::mission::MissionType::Move | crate::sim::mission::MissionType::Guard)
        ),
        EntityCategory::Structure => matches!(
            mission.current().known(),
            Some(
                crate::sim::mission::MissionType::Guard
                    | crate::sim::mission::MissionType::Sticky
                    | crate::sim::mission::MissionType::AreaGuard
            )
        ),
        _ => false,
    };
    if !mission_admitted {
        return false;
    }
    if rules.ares() && victim.driver_killed() {
        return false;
    }
    let (Some(victim_type), Some(source_type)) = (
        interner.object_type(victim.type_ref(), rules),
        interner.object_type(source.type_ref(), rules),
    ) else {
        return false;
    };
    if !victim_type.can_retaliate
        || core.attack_target().target().is_some()
        || entities.parasite(victim_id).eater() == Some(source_id)
    {
        return false;
    }
    if is_ally_by_object(Some(alliances), interner, victim.owner(), source.owner())
        || source.is_disguised_to(victim.owner(), Some(fog), Some(alliances), interner)
    {
        return false;
    }
    let passive_owner = !session.rule_policy().uses_campaign_discovery()
        && houses
            .get(&source.owner())
            .is_some_and(|house| house.multiplay_passive());
    let spared_by_option = session.no_harvester_auto_attack_spares(source.category(), source_type);
    if !passive_owner && !spared_by_option {
        return false;
    }
    let mut subject = super::fire_error_world::FireSubject {
        occupancy,
        entities: entity_store,
        spawn_managers,
        bombs,
        voxel_anims,
        interner: string_interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer: victim,
        obj: victim_type,
        target: Some(TargetKind::Entity(source_id)),
        weapon_index: 0,
    };
    let firer_part = subject.firer_part();
    if subject.weapon_damage_value_with(&firer_part) <= 0
        || !super::combat_weapon::is_armed(victim, victim_type, entity_store, rules, interner)
    {
        return false;
    }
    subject.weapon_index = retaliation_weapon_index(
        entity_store,
        string_interner,
        alliances,
        houses,
        bombs,
        terrain,
        session.binary_frame(),
        rules,
        victim,
        victim_type,
        source,
        source_type,
    );
    if matches!(
        subject.fire_error_with(&firer_part, false),
        super::fire_error::FireError::Illegal | super::fire_error::FireError::Cant
    ) {
        return false;
    }
    let verses_ok = subject
        .weapon_at(subject.weapon_index)
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_none_or(|warhead| {
            warhead
                .interaction(crate::sim::shield::warhead_armor_for_target(
                    interner, rules, source, warhead,
                ))
                .can_retaliate()
        });
    verses_ok && subject.in_range()
}

/// Convenience wrapper over [`should_retaliate`] taking `&ObjectSubstrate` and
/// `&WorldMap` directly from `world_receiver`.
pub(crate) fn should_retaliate_from_substrate(
    substrate: &crate::sim::world::ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    power_states: &PowerStates,
    rules: &RuleSet,
    victim_id: u64,
    source_id: u64,
) -> bool {
    should_retaliate(
        &substrate.occupancy,
        &substrate.entities,
        &substrate.slave_managers,
        &substrate.spawn_managers,
        bombs,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        power_states,
        rules,
        victim_id,
        source_id,
    )
}

/// Follow-up action for a surviving victim's retaliation tail in
/// `world_receiver`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetaliationAction {
    None,
    OverrideMission,
    SlaveMinerTargetQueued,
}

/// Resolve whether a damaged entity should issue a native `Override_Mission`
/// retaliation (`retaliates && retaliation_reaches`) or, for a Slave Miner
/// (`SMIN` / `YAREFN`) whose native retaliation was refused without a Wasm
/// veto, queue a target-only return-fire assignment.
pub(crate) fn resolve_retaliation_action(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    power_states: &PowerStates,
    rules: &RuleSet,
    target_id: u64,
    attacker_id: u64,
    retaliates: bool,
    wasm_vetoed: bool,
) -> RetaliationAction {
    if retaliates {
        if super::world_fire::retaliation_reaches(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.spawn_managers,
            bombs,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            power_states,
            rules,
            target_id,
            attacker_id,
        ) {
            return RetaliationAction::OverrideMission;
        }
        return RetaliationAction::None;
    }
    if !wasm_vetoed
        && attacker_id != super::RAD_NO_ATTACKER
        && maybe_queue_slave_miner_return_fire(
            substrate,
            bombs,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            houses,
            map,
            power_states,
            rules,
            target_id,
            attacker_id,
        )
    {
        return RetaliationAction::SlaveMinerTargetQueued;
    }
    RetaliationAction::None
}

/// Queue a target-only return-fire assignment for a Slave Miner (`SMIN` /
/// `YAREFN`) when [`slave_miner_should_return_fire`] admits `attacker_id`.
/// Returns `true` when a follow-up was queued so the caller can flush
/// follow-ups and call [`mark_slave_miner_return_fire_acquired`].
pub(crate) fn maybe_queue_slave_miner_return_fire(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    power_states: &PowerStates,
    rules: &RuleSet,
    target_id: u64,
    attacker_id: u64,
) -> bool {
    if substrate
        .entities
        .get(target_id)
        .zip(substrate.entities.get(attacker_id))
        .is_some_and(|(retaliator, controlled)| {
            mind_control_threat_blocked(
                &substrate.entities,
                interner,
                Some(alliances),
                rules,
                retaliator.owner(),
                substrate.entities.berserk_is_active(target_id),
                controlled,
                session.binary_frame() as i32,
            )
        })
    {
        return false;
    }
    if !slave_miner_should_return_fire(
        &substrate.occupancy,
        &substrate.entities,
        &substrate.spawn_managers,
        &substrate.slave_managers,
        bombs,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        power_states,
        rules,
        target_id,
        attacker_id,
    ) {
        return false;
    }
    let _ = crate::sim::mission::authority::leave_target_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        target_id,
        Some(TargetKind::Entity(attacker_id)),
        rules,
        true,
    );
    true
}

/// Mark a mobile Slave Miner's return-fire target as passively acquired so
/// `retaliate_and_scan` drops it once out of range (`FireError::Range`) and
/// off-mission clears drop it on `Unload`/`Stop`/`Sleep`.
pub(crate) fn mark_slave_miner_return_fire_acquired(
    entities: &mut EntityStore,
    target_id: u64,
    attacker_id: u64,
) {
    if entities
        .get_with_core(target_id)
        .is_some_and(|(entity, core)| {
            entity.category().is_unit()
                && core.attack_target().target() == Some(TargetKind::Entity(attacker_id))
        })
        && let Some(scan) = entities.passive_scan_mut(target_id)
    {
        scan.mark_acquired();
    }
}

/// Original708A8E stores the old score;708A9F..A8 refuses on C0: the
/// attacker must score below the current target, so of several attackers
/// that score the same the unit turns on each one that hits it. With
/// `refuse_equal` (Fix Original Gameplay Bugs, as Phobos's
/// `TechnoClass_CanRetaliate_CheckThreat`, hook `0x708A81`) an equal score
/// refuses too, as the threat scan keeps its best on a strictly greater
/// score only (`TechnoClass::Greatest_Threat @ 0x006F8DF0`).
pub(super) fn retaliation_score_refuses(
    current: MaskedX87Value,
    attacker: MaskedX87Value,
    refuse_equal: bool,
) -> bool {
    let current = X87Chop53::load_f64(X87Chop53::store_f64_masked_chop(current));
    match X87Chop53::compare(attacker, current) {
        X87Ordering::Less | X87Ordering::Unordered => true,
        X87Ordering::Equal => refuse_equal,
        X87Ordering::Greater => false,
    }
}

/// Build the per-attacker fire snapshot from current entity state. PURE READ —
/// the caller has already decremented cooldown/burst-delay for this tick and
/// read any garrison's fire state. Single source of the snapshot field-reads so
/// non-Unit class hosts and the Unit live Fire→Facing host use the same
/// field reads.
pub(crate) fn build_attacker_snapshot(
    entity: &GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    mission: crate::sim::mission::MissionCom,
    target: TargetKind,
    garrison: Option<GarrisonSnapshot>,
) -> AttackerSnapshot {
    AttackerSnapshot {
        stable_id: entity.stable_id(),
        owner: entity.owner(),
        category: entity.category(),
        target,
        pos_rx: entity.position.rx(),
        pos_ry: entity.position.ry(),
        pos_z: entity.position.z(),
        pos_exact_z_leptons: entity.position.exact_z_leptons(),
        sub_x: entity.position.sub_x(),
        sub_y: entity.position.sub_y(),
        type_id: entity.type_ref(),
        veterancy: entity.veterancy.rank(),
        barrel_facing: entity.barrel_facing,
        hull_facing: body_facing,
        garrison,
        scan_mission: threat_range::scan_mission_for(mission),
        building_shot: None,
    }
}
