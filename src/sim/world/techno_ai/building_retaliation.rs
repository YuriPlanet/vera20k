//! The block `BuildingClass::ReceiveDamage` (`0x00442230`) runs at
//! `0x00442942..0x00442A90`, after the TechnoClass receiver (`0x00442425`,
//! whose ShouldRetaliate has already had its say), the result switch and the
//! IsAlive re-test (`0x00442905`), for a building a hit with a source left
//! alive with a non-zero result:
//!
//! - unless the type is `Insignificant=` (`+0x232`) or 1x1 with
//!   `UndeploysInto=` (vt+0x80, `0x00465D40`), the owner's
//!   `HouseClass::NotifyUnderAttack` (`0x004F93E0`): its radar/EVA ping,
//!   then its event-6 raise on the owner's House Tags
//!   ([`Simulation::notify_house_under_attack`]), both synchronous here,
//!   before the source is read again;
//! - `+0x53C` takes the source house's index (`0x00442980..0x0044298B`),
//!   before the retaliation gates. RecordKill tests it against -1 to suppress
//!   a sale's building-loss accounting (`0x0070304D`, `0x007033C3`);
//! - nothing more when the raw mission (`+0xAC`) is Selling, the owner is
//!   allied with the source (`0x004F9A90`), weapon 0 cannot aim
//!   ([`building_weapon0_aims`]), or TarCom is in range of the weapon
//!   SelectWeapon picks for it (vt+0x3AC, `0x006F7780`);
//! - an Aircraft source, or any source while the owner is human and
//!   `[CombatDamage] PlayerReturnFire=` (`Rules+0x17EC`) is clear, turns
//!   `+0x388` to a random direction. That happens only if `+0x388` is not
//!   still rotating (`0x004C9480`) and the building is operational (vt+0x350).
//!   One Scenario `Random::Next` (`0x00442A73`) draws it; its low byte is the
//!   direction's high byte (`Set_Desired` `0x004C9220`, at the type's
//!   `ROT=`). For a `Turret=yes` type `+0x388` is the turret; for any other
//!   it is the body;
//! - any other source is offered to BuildingClass::SetTarget (vt+0x3C8,
//!   `0x00443B90`), which takes it only in range.
//!
//! Evidence: `tools/spatial_oracle/building_retaliation.json` runs the block
//! natively, with Set_Desired, Is_Rotating, SetTarget, GetWeapon and the RNG;
//! the tests replay its rows through [`Simulation::building_hit_response`]
//! and one sourced hit through the production receiver.
//!
//! RESIDUALS:
//! - A V3, Dreadnought or Boomer missile's hit names its launcher as the
//!   source; native names the rocket, an AircraftClass
//!   (`RocketLocomotionClass` `0x006632B8..0x006632C7`). Trigger: such a
//!   missile hits an armed AI building. Effect: native turns `+0x388` and
//!   draws once; VERA offers the launcher to SetTarget and draws nothing.
//!   Frequency: common in AI games. Later owner: the missile-source chain,
//!   which also owns kill credit, ShouldRetaliate and experience.
//! - The killing blow of a Selling or `Explodes=` building, which keeps
//!   IsAlive and runs the block natively: the residual at the call in
//!   `combat::world_receiver::commit_entities`.
//! - A heal with a source and a non-zero result runs the block natively; the
//!   receiver's healing arm returns before it. Trigger, reachability not
//!   traced: a repair IFV's RepairBullet (`[Mechanical]`, `Damage=-50`, 100%
//!   against `medium`) healing a deployed Slave Miner (YAREFN,
//!   `Armor=medium`), if its targeting admits the building. Effect: native
//!   pings the ore-miner line and stops at the ally test; VERA pings nothing.
//! - Is_Operational has no EMP state; no retail EMP source was traced.
//!   Its Tesla charger count comes from `sim::tesla_charging`.
//!
//! No RNG beyond the one Scenario draw per turn; `+0x388`'s timer is the only
//! timer written; nothing is detached.

use super::building_missions::building_weapon0_aims;
use super::target_scan::{can_fire_at, select_weapon};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::is_ally_by_object;
use crate::sim::combat::damage::DamageState;
use crate::sim::combat::{TargetKind, UnderAttackEvent, resolve_target_coords};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::sim_combat_commit::notify_house_under_attack;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::{FrameEffects, Simulation};

/// NPatch (NPExt item 81, #2939): a C4 demolition is one fatal packet,
/// so the receiver's non-fatal hit response never runs. NPExt still
/// warns the owner; this emits the same NotifyUnderAttack ping without
/// the retaliation tail a dying building cannot use. Its House Tag walk
/// is left for the world caller ([`Self::notify_house_under_attack`]).
pub(crate) fn building_c4_alarm(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(building) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    if obj.insignificant || obj.is_1x1_with_undeploy() {
        return;
    }
    let Some((rx, ry, _, _)) =
        resolve_target_coords(&TargetKind::Entity(id), entities, terrain_objects, terrain)
    else {
        return;
    };
    let ping = UnderAttackEvent {
        rx,
        ry,
        owner: building.owner(),
        victim_type: building.type_ref(),
        own_alert: true,
        line: crate::sim::combat::UnderAttackLine::House { allies: true },
    };
    notify_house_under_attack(
        entities,
        call_follow_ups,
        interner,
        session,
        fog,
        alliances,
        sounds,
        houses,
        terrain,
        super_weapons,
        ping,
        rules,
        effects,
    );
}

impl Simulation {
    /// The block for building `id`, alive after a hit whose ReceiveDamage
    /// `result` is not PostMortem. Returns the already submitted
    /// NotifyUnderAttack ping for component observations.
    /// NotifyUnderAttack's House Tag walk and the retaliation after it
    /// (`0x00442980` on, [`building_hit_retaliation`]) are left for the
    /// world caller in that order, which applies them when its
    /// call returns: the retaliation reads what the walk's actions changed.
    ///
    /// `source` is the source object; one no longer in the store is NULL, as
    /// native detaches a destroyed object (a bullet's source is cleared when
    /// its firer expires). `malicious` is the hit warhead's Ares
    /// `Malicious=` (BuildingClass_ReceiveDamage_Malicious, hook 0x442974,
    /// hands it to NotifyUnderAttack); a game without Ares passes true.
    pub(crate) fn building_hit_response(
        &mut self,
        id: u64,
        source: Option<u64>,
        result: DamageState,
        malicious: bool,
        notify: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<UnderAttackEvent> {
        building_hit_response(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            source,
            result,
            malicious,
            notify,
            rules,
            effects,
        )
    }
}

/// The block for building `id`, alive after a hit whose ReceiveDamage
/// `result` is not PostMortem. Returns the already submitted
/// NotifyUnderAttack ping for component observations.
/// NotifyUnderAttack's House Tag walk and the retaliation after it
/// (`0x00442980` on, [`building_hit_retaliation`]) are left for the
/// world caller in that order, which applies them when its
/// call returns: the retaliation reads what the walk's actions changed.
///
/// `source` is the source object; one no longer in the store is NULL, as
/// native detaches a destroyed object (a bullet's source is cleared when
/// its firer expires). `malicious` is the hit warhead's Ares
/// `Malicious=` (BuildingClass_ReceiveDamage_Malicious, hook 0x442974,
/// hands it to NotifyUnderAttack); a game without Ares passes true.
pub(crate) fn building_hit_response(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    source: Option<u64>,
    result: DamageState,
    malicious: bool,
    notify: bool,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> Option<UnderAttackEvent> {
    // No source (`0x00442942`) or a result of 0 (`0x0044294A`).
    let source = source.filter(|&source| entities.contains(source))?;
    if result == DamageState::Unaffected {
        return None;
    }
    let building = entities.get(id)?;
    let obj = interner.object_type(building.type_ref(), rules)?;
    // The radar cell is the building's GetCoords (vt+0x48, `0x00447AC0`,
    // the foundation centre; `0x004F94AE`, `0x004F950E`, `0x004F956A`).
    let (rx, ry, _, _) =
        resolve_target_coords(&TargetKind::Entity(id), entities, terrain_objects, terrain)?;
    let ping = (notify && !obj.insignificant && !obj.is_1x1_with_undeploy()).then(|| UnderAttackEvent {
        rx,
        ry,
        owner: building.owner(),
        victim_type: building.type_ref(),
        own_alert: malicious,
        line: crate::sim::combat::UnderAttackLine::House { allies: true },
    });
    // NotifyUnderAttack (`0x0044297B`) ends with its House Tag raise
    // before `0x00442980` asks the source for its House.
    if let Some(ping) = ping {
        notify_house_under_attack(
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            ping,
            rules,
            effects,
        );
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::BuildingHitTail { id, source });
    ping
}

/// The rest of [`building_hit_response`] after NotifyUnderAttack
/// (`0x00442980..`), for building `id` hit by `source`: the source's House
/// index, then turning to face or targeting the source. The source is
/// read again, as the House Tag walk before it may have removed it.
pub(crate) fn building_hit_retaliation(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    capture_managers: &crate::sim::capture_manager::CaptureManagerStore,
    bombs: &crate::sim::bomb::BombList,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    source: u64,
    rules: &RuleSet,
) {
    let Some(source_entity) = entities.get(source) else {
        return;
    };
    let source_owner = source_entity.owner();
    let source_category = source_entity.category();
    //442980..44298B runs for every nonzero receiver result, including
    // Dead while IsAlive remains set. Insignificant and undeploy only
    // gate the earlier ping, not this retained House-index write.
    if let Some(index) = houses.index_of(source_owner)
        && let Some(building) = entities.get_mut(id)
    {
        building.record_building_damage_house_index(index as i32);
    }
    let Some((building, building_hot)) = entities.get_with_hot(id) else {
        return;
    };
    if building_hot.mission().current().known() == Some(MissionType::Selling)
        || is_ally_by_object(Some(alliances), interner, building.owner(), source_owner)
        || !building_weapon0_aims(&*entities, interner, rules, id)
        || entities.attack_target_of(id).is_some_and(|attack| {
            let weapon = select_weapon(
                &*entities,
                interner,
                terrain_objects,
                alliances,
                terrain,
                overlays,
                session.binary_frame(),
                rules,
                id,
                Some(attack),
            );
            can_fire_at(
                occupancy,
                &*entities,
                &*spawn_managers,
                &*capture_managers,
                bombs,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                fog,
                alliances,
                active_wave_links,
                houses,
                terrain,
                overlays,
                power_states,
                rules,
                id,
                attack,
                weapon,
            )
        })
    {
        return;
    }
    let human = owner_is_human(session, houses, building.owner());
    if source_category == EntityCategory::Aircraft || (human && !rules.general.player_return_fire) {
        let frame = session.binary_frame();
        let rotating = entities
            .body_facing(id)
            .is_some_and(|facing| facing.is_rotating(frame));
        if !rotating
            && building_operational_state(
                &*entities,
                interner,
                power_states,
                session.binary_frame(),
                id,
                rules,
            ) == Some(true)
        {
            let direction = ((rng.next_u32() & 0xFF) as u16) << 8;
            if let Some(body_facing) = entities.body_facing_mut(id) {
                body_facing.set(direction, frame);
            }
        }
    } else {
        let _ = leave_target_represented(
            &*entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            Some(TargetKind::Entity(source)),
            rules,
            true,
        );
    }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_retaliation_tests.rs"]
mod tests;
