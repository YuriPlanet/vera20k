//! KillDriver: installed Ares701914/702819 and10052B40/100456D0.
//! The transaction uses Cargo, control, team, spawning and House owners.

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ares_warhead::HouseSelector;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::capture_manager::clear_permanent_control_and_ring;
use crate::sim::combat::damage::DamageState;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::passenger::remove_cargo_passenger;
use crate::sim::passenger::{DepartureRoute, depart_cargo_head};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::WorldMap;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_kind;
use crate::sim::world::{FrameEffects, UninitContext};
use crate::util::native_x87::{
    MaskedX87Chop53 as X, MaskedX87Ordering as Ordering, NativeF32Bits, NativeF64Bits,
};

/// TechnoClass_Update1004B65D..1004B6A6 keeps a driverless hull harmless
/// on every AI visit. Foot+6AD is the locomotor swap, not ordinary motion.
/// Assign_Target(NULL), Assign_Destination(NULL) and
/// Queue_Mission(Harmless, 1) are left as notes, in that order.
pub(crate) fn update_ares_driver_killed_mission(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    target: u64,
    rules: &RuleSet,
) {
    use crate::sim::mission::MissionType;
    let Some(actor) = entities.get(target) else {
        return;
    };
    if !actor.driver_killed()
        || actor.mission.current().known() == Some(MissionType::Harmless)
        || (actor.category().is_foot() && actor.lift.swap_active())
    {
        return;
    }
    let _ = crate::sim::mission::authority::leave_target_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        target,
        None,
        rules,
        false,
    );
    let _ = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        target,
        None,
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id: target,
        mission: MissionType::Harmless,
        commence: true,
    });
}

impl Simulation {
    /// ReceiveDamage_Aftermath1004AB50, after protected-Techno responses and
    /// before the native Uncloak70281D. Unlike EMP this is not a Bullet AoE.
    /// A damaging hit first restarts the victim's self-heal combat timer with
    /// its type's `SelfHealing.CombatDelay`. Behind the EffectsRequireDamage/
    /// EffectsRequireVerses gates it applies KillDriver (10052B40), then
    /// `Sonar.Duration`, `DisableWeapons.Duration` and `Flash.Duration`.
    pub(crate) fn ares_driver_kill_aftermath(
        &mut self,
        event: &EntityDamageEvent,
        state: DamageState,
        initially_positive: bool,
        current_damage: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        //1004AB9C..1004ABC4: a nonzero result of an initially positive hit
        // starts SelfHealingCombatTimer (TechnoExt+5C) for a positive delay,
        // before the warhead is read.
        if state != DamageState::Unaffected && initially_positive {
            let frame = self.session.binary_frame() as i32;
            let delay = self
                .substrate
                .entities
                .get(event.target_id)
                .and_then(|target| entity_object_type(&self.interner, target, rules))
                .map_or(0, |kind| kind.techno_combat().self_healing().combat_delay());
            if delay > 0
                && let Some(target) = self.substrate.entities.get_mut(event.target_id)
            {
                target.seldom.ares.ares_self_heal_combat.start(frame, delay);
            }
        }
        let Some(warhead) = self.interner.warhead_type(event.warhead_ref, rules) else {
            return;
        };
        let Some(settings) = warhead.ares_rules() else {
            return;
        };
        let flash = settings.combat().flash_duration();
        let disable_weapons = settings.combat().disable_weapons_duration();
        let sonar = settings.combat().sonar_duration();
        if !settings.kill_driver().enabled() && flash <= 0 && disable_weapons <= 0 && sonar <= 0 {
            return;
        }
        if state == DamageState::Unaffected
            && !event.receiver_flags.ignore_defenses
            && initially_positive
            && current_damage == 0
            && settings.effects_require_damage()
        {
            return;
        }
        let Some(target) = self.substrate.entities.get(event.target_id) else {
            return;
        };
        let Some(kind) = entity_object_type(&self.interner, target, rules) else {
            return;
        };
        //1004AC25: positive Verses cutoff, not an absolute-value test.
        if settings.effects_require_verses()
            && X::compare(
                X::load_f64(NativeF64Bits::from_bits(0x3f1a_36e2_eb1c_432d)),
                X::load_f64(warhead.interaction(kind.armor_id()).multiplier()),
            ) == Ordering::Greater
        {
            return;
        }
        if settings.kill_driver().enabled() {
            self.ares_apply_kill_driver(event, warhead, settings, rules, registry, effects);
        }
        // Sonar.Duration (WarheadExt+F8) and then DisableWeapons.Duration
        // (+FC) restart SonarTimer (TechnoExt+44) and DisableWeaponTimer
        // (+50) when longer than the timer's GetTimeLeft.
        let frame = self.session.binary_frame() as i32;
        if sonar > 0
            && let Some(target) = self.substrate.entities.get_mut(event.target_id)
            && target.seldom.ares.sonar_timer.remaining(frame) < sonar
        {
            target.seldom.ares.sonar_timer.start(frame, sonar);
        }
        if disable_weapons > 0
            && let Some(target) = self.substrate.entities.get_mut(event.target_id)
            && target.seldom.ares.ares_disable_weapons.remaining(frame) < disable_weapons
        {
            target
                .seldom
                .ares
                .ares_disable_weapons
                .start(frame, disable_weapons);
        }
        // 1004AB50 last: a Flash.Duration above Flashing (+0xF0) calls vt+0x148.
        if flash > 0
            && self
                .substrate
                .entities
                .get(event.target_id)
                .is_some_and(|target| flash > target.flashing.frames())
        {
            Simulation::flash_object(
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.substrate,
                event.target_id,
                flash,
            );
        }
    }

    /// WarheadTypeExt::applyKillDriver 10052B40 for an aftermath that passed
    /// its gates.
    fn ares_apply_kill_driver(
        &mut self,
        event: &EntityDamageEvent,
        warhead: &crate::rules::warhead_type::WarheadType,
        settings: &crate::rules::ares_warhead::AresWarheadRules,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(target) = self.substrate.entities.get(event.target_id) else {
            return;
        };
        //10052B4D/5F: no invoker or non-Foot target never attempts the draw.
        let Some(invoker) = (event.attacker_id != RAD_NO_ATTACKER)
            .then(|| self.substrate.entities.get(event.attacker_id))
            .flatten()
        else {
            return;
        };
        if !matches!(
            target.category(),
            EntityCategory::Unit | EntityCategory::Aircraft | EntityCategory::Infantry
        ) {
            return;
        }
        let source_owner = self.houses.get(&invoker.owner()).map(|house| house.name());
        let target_owner = self.houses.get(&target.owner()).map(|house| house.name());
        let same_owner = source_owner.is_some() && source_owner == target_owner;
        let allied = same_owner
            || source_owner
                .zip(target_owner)
                .is_some_and(|(source, target)| {
                    crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(&self.house_alliances),
                        &self.interner,
                        source,
                        target,
                    )
                });
        if !settings.can_affect_house(
            source_owner.is_some(),
            same_owner,
            allied,
            warhead.affects_allies,
        ) || !ares_can_kill_driver(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            event.target_id,
            settings.kill_driver().kill_below_percent(),
            rules,
        ) {
            return;
        }
        //10052BF8..10052C2F: exactly one Scenario draw even at chance0/1.
        // The file-backed scale at100954C8 is binary64 2^-31.
        let draw = self.scenario_rng.next_range_i32_inclusive(1, i32::MAX);
        let scaled = X::mul(
            X::load_i32(draw),
            X::load_f64(NativeF64Bits::from_bits(0x3e00_0000_0000_0000)),
        );
        if X::compare(scaled, X::load_f64(settings.kill_driver().chance())) == Ordering::Greater {
            return;
        }
        let owner = house_kind(
            &self.interner,
            &self.houses,
            settings.kill_driver().owner(),
            None,
            source_owner,
            source_owner,
            target_owner,
            rules,
            None,
        )
        .or_else(|| {
            house_kind(
                &self.interner,
                &self.houses,
                HouseSelector::Special,
                None,
                None,
                None,
                None,
                rules,
                None,
            )
        });
        if let Some(owner) = owner {
            self.ares_replace_driver(
                event.target_id,
                Some(event.attacker_id),
                owner,
                settings.kill_driver().remove_veterancy(),
                rules,
                registry,
                effects,
            );
        }
    }
}

/// CanKillDriver100434C0: live class/radio/type/XP/health facts. Cell
/// lookup is canonical here (runtime), unlike cursor-only admission.
pub(crate) fn ares_can_kill_driver(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    threshold: NativeF64Bits,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };
    let Some(kind) = entity_object_type(interner, actor, rules) else {
        return false;
    };
    //100434D8..100434F7 tests WhatAmI==2 (Aircraft41C180), not
    // Unit746E20==1. AircraftType+E0D is AirportBound41CC61..41CC8A;
    // UnitType's unrelated CrateGoodie happens to share that offset.
    if !matches!(
        actor.category(),
        EntityCategory::Unit | EntityCategory::Aircraft
    ) || actor.category() == EntityCategory::Aircraft
        && (kind.airport_bound || !kind.dock.is_empty())
        || actor.is_warped_out()
        || crate::sim::superweapon::invulnerability::is_invulnerable(
            actor.invulnerability.as_ref(),
            binary_frame,
        )
    {
        return false;
    }
    if actor.category() == EntityCategory::Unit {
        //1004352A..1004355F compares the cell's building with RADIO
        //slot0 (+E4 items[0]), not the head of its object list.
        let building = resolved_terrain.and_then(|terrain| {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let cell = ground_pose::query_object_cell(
                &cells,
                ground_pose::object_location(actor, Some(terrain)),
            );
            let (rx, ry) = cells.coord(cell);
            u16::try_from(rx)
                .ok()
                .zip(u16::try_from(ry).ok())
                .and_then(|(rx, ry)| {
                    occupancy.first_building_on_layer(rx, ry, MovementLayer::Ground)
                })
        });
        if let Some(building) =
            building.filter(|building| actor.seldom.radio_contacts.slot(0) == Some(*building))
            && entities
                .get(building)
                .and_then(|building| entity_object_type(interner, building, rules))
                .is_some_and(|kind| kind.weapons_factory && !kind.naval)
        {
            return false;
        }
    }
    if kind.natural
        || kind.organic
        || kind
            .promotion_abilities()
            .is_some_and(|abilities| abilities.driver_protected(actor.veterancy.raw()))
    {
        return false;
    }
    let protected =
        kind.driver_rules()
            .protected_min_health()
            .unwrap_or(if kind.driver_rules().protected() {
                NativeF64Bits::POSITIVE_ZERO
            } else {
                NativeF64Bits::ONE
            });
    let limit = if X::compare(X::load_f64(protected), X::load_f64(threshold)) == Ordering::Greater {
        threshold
    } else {
        protected
    };
    //10044C60 is the existing Object5F5C60 ratio, including masked NaN.
    X::compare(actor.health.ratio(kind.strength), X::load_f64(limit)) != Ordering::Greater
}

impl Simulation {
    /// TechnoExt::KillDriver100456D0: the admitted vehicle changes driver,
    /// preserving the distinct operator-death, ejection and cleanup order.
    /// `invoker` is the killer (none for trigger action 147). Answers whether
    /// the owner changed: a vehicle already owned by `owner` only takes the
    /// DriverKilled byte (100456F1..10045708).
    pub(crate) fn ares_replace_driver(
        &mut self,
        target: u64,
        invoker: Option<u64>,
        owner: crate::sim::intern::InternedId,
        remove_veterancy: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(passive) = self.houses.get(&owner).map(|house| {
            rules.country_multiplay_passive(self.interner.resolve(house.house_type_id()))
        }) else {
            return false;
        };
        let Some(actor) = self.substrate.entities.get_mut(target) else {
            return false;
        };
        actor
            .seldom
            .ares
            .vehicle_driver
            .set_killed_from_owner(passive);
        if actor.owner() == owner {
            return false;
        }
        let mut context = UninitContext::new(rules).with_effects(effects);
        let operator = self
            .substrate
            .entities
            .get(target)
            .and_then(|actor| entity_object_type(&self.interner, actor, rules))
            .map(|kind| kind.driver_rules().operator());
        let passengers = || {
            self.substrate
                .entities
                .get(target)
                .and_then(|actor| actor.passenger_role().cargo())
                .map_or(&[][..], |cargo| cargo.passengers())
        };
        match operator {
            //1004572C..10045756: _ANY_ removes ONE operator, the head.
            Some(crate::rules::ares_driver::OperatorRequirement::Any)
                if !passengers().is_empty() =>
            {
                let _ = depart_cargo_head(
                    self,
                    rules,
                    target,
                    DepartureRoute::DeathEscape,
                    |sim, id, effects| {
                        sim.record_kill_and_uninit(
                            id,
                            invoker,
                            UninitContext::new(rules).with_effects(effects),
                        );
                        Ok(())
                    },
                    context.effects(),
                );
            }
            Some(crate::rules::ares_driver::OperatorRequirement::Types(types)) => {
                //100457D0 falls through to100457D6 after the first
                //matching operator; only nonmatches advance the list.
                let matched = passengers().iter().copied().find(|&passenger| {
                    self.substrate
                        .entities
                        .get(passenger)
                        .and_then(|actor| entity_object_type(&self.interner, actor, rules))
                        .is_some_and(|kind| {
                            types.iter().any(|required| {
                                required.category == kind.category
                                    && required.id.eq_ignore_ascii_case(&kind.id)
                            })
                        })
                });
                if let Some(passenger) = matched {
                    remove_cargo_passenger(
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &mut self.houses,
                        self.map.resolved_terrain.as_ref(),
                        &mut self.power_states,
                        &self.super_weapons,
                        target,
                        Some(passenger),
                        rules,
                        context.effects(),
                    );
                    self.record_kill_and_uninit(passenger, invoker, context.reborrow());
                }
            }
            _ => {}
        }
        let count = self
            .substrate
            .entities
            .get(target)
            .map_or(0, |actor| actor.passenger_role().passenger_count());
        for _ in 0..count {
            let result = depart_cargo_head(
                self,
                rules,
                target,
                DepartureRoute::DeathEscape,
                |sim, id, effects| {
                    let point = sim
                        .substrate
                        .entities
                        .get(target)
                        .map(|actor| ground_pose::position_world_coord(&actor.position));
                    if point.is_none_or(|point| {
                        !sim.place_ares_survivor(rules, registry, id, point, 128, false, effects)
                    }) {
                        sim.record_kill_and_uninit(
                            id,
                            None,
                            UninitContext::new(rules).with_effects(effects),
                        );
                    }
                    // Shared placement owns successful carrier/+82 clearing
                    // (native100448A0 ->7104A0), including parachutes.
                    Ok(())
                },
                context.effects(),
            );
            if result.is_err() {
                break;
            }
        }
        if let Some(actor) = self.substrate.entities.get_mut(target) {
            actor.seldom.capture_infantry_type_index.record(-1);
            if remove_veterancy {
                actor.veterancy.inherit_raw(NativeF32Bits::from_bits(0));
            }
        }
        if let Some(controller) = self
            .substrate
            .entities
            .get(target)
            .and_then(|actor| actor.seldom.mind_control.controller())
        {
            self.free_unit(controller, target, rules, registry, context.effects());
        }
        clear_permanent_control_and_ring(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            target,
            rules,
        );
        if let Some(actor) = self.substrate.entities.get_mut(target) {
            actor.seldom.mind_control.clear_house_controller();
        }
        self.free_all_captures(target, rules, registry, context.effects());
        leave_team(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &mut self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            target,
            false,
        );
        self.apply_call_follow_ups(rules, context.effects());
        crate::sim::spawn_manager::kill_all_spawns_with_context(self, target, context.reborrow());
        crate::sim::spawn_manager::clear_all_spawn_targets(self, target, rules, context.effects());
        self.free_slaves_for_driver_change(
            target,
            invoker,
            passive,
            rules,
            registry,
            context.effects(),
        );
        self.change_owner_with_rules(target, owner, rules, registry, context.effects());
        if passive {
            let _ = self.mission_queue_exact(
                target,
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Harmless,
                ),
                1,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        let _ = self.assign_target_represented(target, None, rules, context.effects());
        // ReplaceDriver10045995 passes mode 0; the later AI enforcement uses 1.
        let _ = self.assign_destination_keeping_queue(target, None, rules, context.effects());
        self.dispatch_object_tag_event(target, 68, Some(target), invoker, context.reborrow());
        if self
            .substrate
            .entities
            .get(target)
            .is_some_and(|actor| actor.lifecycle.object_alive())
        {
            self.dispatch_object_tag_event(target, 67, Some(target), None, context);
        }
        true
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::sim::combat::ReceiverCallFlags;
    use crate::sim::house_state::HouseState;
    use crate::sim::passenger::{BoardingArm, board_passenger};

    #[test]
    fn driver_hit_kills_one_operator_ejects_rider_and_allows_a_new_driver() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for operator_rule in ["_ANY_", "OP"] {
            exercise_driver_handoff(operator_rule);
        }
    }

    fn exercise_driver_handoff(operator_rule: &str) {
        let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            &"[Countries]\n0=Americans\n1=Russians\n2=Special\n3=French\n\
             [Special]\nMultiplayPassive=yes\n\
             [InfantryTypes]\n2=OP\n3=DRIVER\n4=CONTROLLER\n[VehicleTypes]\n0=HOST\n\
             [CONTROLLER]\nStrength=100\nPrimary=ControlGun\nSpeedType=Foot\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [ControlGun]\nDamage=1\nRange=6\nProjectile=Invisible\nWarhead=CONTROL_WH\n\
             [OP]\nStrength=100\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [DRIVER]\nStrength=100\nCanDrive=yes\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [HOST]\nStrength=300\nPassengers=3\nOperator=_ANY_\nSpeed=5\nPrimary=HostGun\n\
             CrateGoodie=yes\nDock=CABHUT\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [HostGun]\nDamage=1\nRange=6\nROF=20\nProjectile=Invisible\nWarhead=DRIVER_WH\n\
             [Warheads]\n0=DRIVER_WH\n1=ZERO_CHANCE\n2=CONTROL_WH\n\
             [CONTROL_WH]\nMindControl=yes\n\
             [DRIVER_WH]\nKillDriver=yes\nKillDriver.RemoveVeterancy=yes\n\
             [ZERO_CHANCE]\nKillDriver=yes\nKillDriver.Chance=0\nAffectsOwner=yes\n"
                .replace("Operator=_ANY_", &format!("Operator={operator_rule}")),
        );
        for (name, side) in [
            ("Americans", 0),
            ("Russians", 1),
            ("Special", 0),
            ("French", 0),
        ] {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(owner, side, Some(owner), false, 0, 10));
        }
        let host = sim
            .spawn_object_at_height("HOST", "Russians", 16, 15, 0, 0, &rules)
            .unwrap();
        let rider = sim
            .spawn_object_at_height("OP", "Russians", 17, 15, 0, 0, &rules)
            .unwrap();
        let operator = sim
            .spawn_object_at_height("OP", "Russians", 17, 16, 0, 0, &rules)
            .unwrap();
        for passenger in [rider, operator] {
            assert!(board_passenger(
                &mut sim,
                &rules,
                passenger,
                host,
                BoardingArm::InfantryTransport,
                Some(&overlays),
                &mut Default::default()
            ));
        }
        let invoker = sim
            .spawn_object_at_height("OP", "Americans", 15, 15, 0, 0, &rules)
            .unwrap();
        let driver = sim
            .spawn_object_at_height("DRIVER", "Americans", 15, 16, 0, 0, &rules)
            .unwrap();
        let controller = sim
            .spawn_object_at_height("CONTROLLER", "French", 14, 16, 0, 0, &rules)
            .unwrap();
        assert!(crate::sim::capture_manager::can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            controller,
            host,
            &rules
        ));
        assert!(crate::sim::capture_manager::can_be_perma_mind_controlled(
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            host,
            &rules
        ));
        sim.assign_target_represented(
            host,
            Some(crate::sim::combat::TargetKind::Entity(invoker)),
            &rules,
            &mut Default::default(),
        )
        .unwrap();
        sim.assign_destination_represented(
            host,
            Some(crate::sim::components::NavTargetRef::cell(18, 15)),
            &rules,
            &mut Default::default(),
        )
        .unwrap();
        assert!(
            sim.entities()
                .get(host)
                .unwrap()
                .attack_target
                .target()
                .is_some()
        );
        assert!(
            sim.entities()
                .get(host)
                .unwrap()
                .navigation
                .nav_com()
                .is_some()
        );
        sim.substrate
            .entities
            .get_mut(host)
            .unwrap()
            .veterancy
            .set_raw_for_test(NativeF32Bits::from_bits(1.5f32.to_bits()));
        let warhead_ref = sim.interner.intern("DRIVER_WH");
        let hit = EntityDamageEvent::direct_receiver(
            host,
            1,
            0,
            invoker,
            None,
            warhead_ref,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        sim.commit_noncombat_aoe_hits(&rules, Some(&overlays), &[hit], &mut Default::default());
        let vehicle = sim.entities().get(host).unwrap();
        assert_eq!(sim.interner.resolve(vehicle.owner()), "Special");
        assert!(vehicle.driver_killed());
        assert!(vehicle.attack_target.target().is_none());
        assert!(vehicle.navigation.nav_com().is_none());
        assert_eq!(vehicle.passenger_role().passenger_count(), 0);
        assert_eq!(vehicle.veterancy.raw(), NativeF32Bits::from_bits(0));
        assert!(
            sim.entities()
                .get(operator)
                .is_none_or(|actor| !actor.lifecycle.object_alive()),
            "{operator_rule} kills only the first matching operator"
        );
        let passenger = sim.entities().get(rider).unwrap();
        assert!(
            !passenger.lifecycle.in_limbo() && !passenger.passenger_role().is_inside_transport(),
            "{operator_rule} ejects the other matching passenger alive"
        );
        assert!(!crate::sim::capture_manager::can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            controller,
            host,
            &rules
        ));
        assert!(!crate::sim::capture_manager::can_be_perma_mind_controlled(
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            host,
            &rules
        ));
        crate::sim::powered_unit::update_ares_operator_operability(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            host,
            &rules,
        );
        sim.apply_call_follow_ups(&rules, &mut Default::default());
        assert!(sim.entities().get(host).unwrap().deactivated.is_offline());
        // A subsequent order cannot reactivate a driverless hull.
        let frame = sim.session.binary_frame();
        let actor = sim.substrate.entities.get_mut(host).unwrap();
        actor.mission = crate::sim::mission::MissionCom::at_frame(frame);
        actor.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
        );
        assert_eq!(actor.mission.queued(), crate::sim::mission::MissionId::NONE);
        update_ares_driver_killed_mission(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            host,
            &rules,
        );
        sim.apply_call_follow_ups_for_test(&rules);
        assert_eq!(
            sim.entities().get(host).unwrap().mission.current().known(),
            Some(crate::sim::mission::MissionType::Harmless)
        );
        assert_eq!(
            sim.entities().get(host).unwrap().mission.queued(),
            crate::sim::mission::MissionId::NONE
        );
        assert_eq!(
            crate::sim::radio::receive::unit_can_enter_radio(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                host,
                Some(driver),
                &rules
            ),
            crate::sim::radio::RadioResponse::None
        );
        let captured = sim
            .ares_capture_vehicle(
                driver,
                host,
                &rules,
                Some(&overlays),
                &mut Default::default(),
            )
            .unwrap();
        assert!(!captured.consumed);
        let vehicle = sim.entities().get(host).unwrap();
        assert_eq!(sim.interner.resolve(vehicle.owner()), "Americans");
        assert!(!vehicle.driver_killed());
        assert_eq!(vehicle.passenger_role().passenger_count(), 1);
        assert!(sim.entities().get(driver).unwrap().lifecycle.in_limbo());
        assert!(crate::sim::capture_manager::can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            controller,
            host,
            &rules
        ));
        assert!(crate::sim::capture_manager::can_be_perma_mind_controlled(
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            host,
            &rules
        ));

        // A generic driver satisfies _ANY_; a named operator requirement
        // still needs its matching passenger before either recovery caller
        // may power the hull back on.
        sim.techno_reactivate(host, &rules, &mut Default::default());
        assert_eq!(
            sim.entities().get(host).unwrap().deactivated.is_offline(),
            operator_rule == "OP"
        );
        if operator_rule == "OP" {
            let replacement = sim
                .spawn_object_at_height("OP", "Americans", 17, 14, 0, 0, &rules)
                .unwrap();
            assert!(board_passenger(
                &mut sim,
                &rules,
                replacement,
                host,
                BoardingArm::InfantryTransport,
                Some(&overlays),
                &mut Default::default(),
            ));
        }
        crate::sim::powered_unit::update_ares_operator_operability(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            host,
            &rules,
        );
        sim.apply_call_follow_ups(&rules, &mut Default::default());
        assert!(!sim.entities().get(host).unwrap().deactivated.is_offline());

        // Chance zero still spends the native single draw after all gates.
        // Calling the production aftermath isolates it from unrelated damage
        // feedback and scatter draws, which the full receiver above exercised.
        let mut expected = sim.scenario_rng.clone();
        expected.next_range_i32_inclusive(1, i32::MAX);
        let zero = EntityDamageEvent {
            warhead_ref: sim.interner.intern("ZERO_CHANCE"),
            ..hit
        };
        sim.ares_driver_kill_aftermath(
            &zero,
            DamageState::Damaged,
            true,
            1,
            &rules,
            Some(&overlays),
            &mut Default::default(),
        );
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
        assert!(!sim.entities().get(host).unwrap().driver_killed());
    }

    #[test]
    fn driver_eligibility_applies_aircraft_airport_and_dock_limits() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for (airport_bound, dock, expected) in [
            ("yes", "", false),
            ("no", "CABHUT", false),
            ("no", "", true),
        ] {
            let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
                &format!(
                    "[Countries]\n0=Americans\n[HORNET]\nAirportBound={airport_bound}\nDock={dock}\n"
                ),
            );
            let owner = sim.interner.intern("Americans");
            sim.houses
                .register(HouseState::new(owner, 0, Some(owner), false, 0, 10));
            let plane = sim
                .spawn_object_at_height("HORNET", "Americans", 20, 15, 0, 0, &rules)
                .unwrap();
            assert_eq!(
                ares_can_kill_driver(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.interner,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    plane,
                    NativeF64Bits::ONE,
                    &rules
                ),
                expected,
                "AirportBound={airport_bound}, Dock={dock}"
            );
        }
    }

    /// Ares GetFlags (table `0x1004F704`) makes driver killed 67/68 and
    /// vehicle taken 69/70 attached-object events; HasOccurred
    /// (`0x1004F881..0x1004F8C7`, `0x1004F8CA..0x1004F91F`) admits 67/69 for
    /// the affected Techno and 68/70 only when the source's House+0x30 is the
    /// event value.
    #[test]
    fn driver_and_takeover_events_spring_the_vehicles_tag() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let (mut sim, rules, _overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n2=OP\n[VehicleTypes]\n0=HOST\n\
             [OP]\nStrength=100\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [HOST]\nStrength=300\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        );
        for (name, side) in [("Americans", 0), ("Russians", 1)] {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(owner, side, Some(owner), false, 0, 10));
        }
        let host = sim
            .spawn_object_at_height("HOST", "Russians", 16, 15, 0, 0, &rules)
            .unwrap();
        let invoker = sim
            .spawn_object_at_height("OP", "Americans", 15, 15, 0, 0, &rules)
            .unwrap();
        let house = crate::sim::world::base_reservation_house_index(
            &sim.houses,
            sim.entities().get(invoker).unwrap().owner(),
        )
        .unwrap();
        let map = crate::map::map_file::MapFile::from_bytes(
            format!(
                "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
                 [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
                 [Basic]\nNewINIFormat=4\n\
                 [Triggers]\nE67=Americans,E68,E67,0,1,1,1,0\n\
                 E68=Americans,E69,E68,0,1,1,1,0\nE69=Americans,E70,E69,0,1,1,1,0\n\
                 E70=Americans,<none>,E70,0,1,1,1,0\n\
                 [Events]\nE67=1,67,0,0\nE68=1,68,0,{house}\nE69=1,69,0,0\n\
                 E70=1,70,0,{other}\n\
                 [Actions]\nE67=1,56,0,0,0,0,0,0,A\nE68=1,56,0,1,0,0,0,0,A\n\
                 E69=1,56,0,2,0,0,0,0,A\nE70=1,56,0,3,0,0,0,0,A\n\
                 [Tags]\nTAG=2,TAG,E67\n",
                other = house + 1
            )
            .as_bytes(),
        )
        .unwrap();
        crate::sim::trigger_runtime::initialize_trigger_definitions(
            &sim.session,
            &mut sim.trigger_runtime,
            &map,
            &Default::default(),
            None,
            None,
            None,
        );
        crate::sim::trigger_runtime::attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            host,
            Some("TAG"),
        );

        let mut context = UninitContext::new(&rules);
        for (kind, source) in [
            (68, Some(invoker)),
            (67, None),
            (70, Some(invoker)),
            (69, None),
        ] {
            sim.dispatch_object_tag_event(host, kind, Some(host), source, context.reborrow());
        }

        assert!(
            crate::sim::trigger_runtime::trigger_local_is_set_for_test(&sim.trigger_runtime, 0),
            "67"
        );
        assert!(
            crate::sim::trigger_runtime::trigger_local_is_set_for_test(&sim.trigger_runtime, 1),
            "68 by the event's house"
        );
        assert!(
            crate::sim::trigger_runtime::trigger_local_is_set_for_test(&sim.trigger_runtime, 2),
            "69"
        );
        assert!(
            !crate::sim::trigger_runtime::trigger_local_is_set_for_test(&sim.trigger_runtime, 3),
            "70 by another house"
        );
    }
}
