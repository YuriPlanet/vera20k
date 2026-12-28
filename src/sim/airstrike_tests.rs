use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::combat::world_receiver;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};

#[test]
fn sparse_airstrike_state_avoids_default_storage_and_roundtrips() {
    let mut state = crate::util::sparse::Sparse::<AirstrikeState>::default();
    assert!(!state.is_stored());
    assert_eq!(
        crate::util::save_codec::serialize(&state).unwrap(),
        crate::util::save_codec::serialize(&AirstrikeState::default()).unwrap()
    );
    state.set_test_link(Some(7));
    assert!(state.is_stored());
    let bytes = crate::util::save_codec::serialize(&state).unwrap();
    let loaded: crate::util::sparse::Sparse<AirstrikeState> =
        crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(*loaded, *state);
    assert!(loaded.links_to(7));
    assert_eq!(
        crate::util::save_codec::layout::describe::<crate::util::sparse::Sparse<AirstrikeState>>()
            .unwrap(),
        crate::util::save_codec::layout::describe::<AirstrikeState>().unwrap()
    );
}

#[test]
fn previous_layout_reads_the_marker_as_none_and_keeps_the_manager() {
    let mut state = AirstrikeState::default();
    state.set_test_link(Some(7));
    state.set_test_marker(Some(8));
    state.install_manager(AirstrikeManager::from_raw_for_test(
        crate::rules::airstrike::AirstrikeSettings::default(),
        vec![9],
        1,
        true,
        true,
        Some(10),
        Some(11),
    ));
    let previous = crate::util::save_codec::PreviousLayout {
        absent_fields: &[("AirstrikeState", &["marker_owner"])],
        common_absent_fields: &[],
        always_absent_fields: &[],
        absent_fills: &[],
        removed_fields: &[],
        widened_fields: &[],
        absent_variants: &[],
    };
    let old = crate::util::save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (loaded, rest) = crate::util::save_codec::deserialize_previous::<AirstrikeState>(
        &old,
        previous,
        &mut missing,
    )
    .unwrap();
    assert!(rest.is_empty());
    assert_eq!(loaded.link(), Some(7));
    assert_eq!(loaded.marker_owner(), None);
    assert_eq!(loaded.manager(), state.manager());
    assert_eq!(missing.len(), 1);
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    boris: u64,
    target: u64,
}
impl Fixture {
    fn new() -> Option<Self> {
        let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let boris = sim
            .spawn_object("BORIS", "Americans", 12, 12, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("GAPOWR", "Russians", 15, 12, 0, &rules)
            .unwrap();
        Some(Self {
            sim,
            rules,
            boris,
            target,
        })
    }
    fn hit(&mut self, firer: u64, target: u64) {
        let weapon = self.rules.weapon("Flare").unwrap();
        let (target_entity, target_status) =
            self.sim.substrate.entities.get_with_status(target).unwrap();
        let c = crate::sim::movement::ground_pose::object_get_coords(
            target_entity,
            target_status.on_bridge(),
            self.sim.map.resolved_terrain.as_ref(),
        );
        let payload = ProjectilePayload::new(
            weapon.damage,
            self.sim.interner.intern(weapon.warhead.as_deref().unwrap()),
            weapon
                .projectile
                .as_deref()
                .map(|name| self.sim.interner.intern(name)),
            weapon.bright,
        )
        .with_installed_weapon(Some(self.sim.interner.intern("Flare")));
        world_receiver::commit_projectiles(
            &mut self.sim,
            &mut world_receiver::ReceiverRun::default(),
            &[ProjectileDetonation {
                projectile_id: 999,
                source_id: firer,
                target: ProjectileTarget::Entity(target),
                impact: ProjectileCoord::new(c.x, c.y, c.z),
                payload,
                reason: ProjectileDetonationReason::ReachedTarget,
            }],
            &self.rules,
            None,
        );
    }
}

/// Phobos `AirstrikeLineColor` through the production readers: the drawing
/// techno type's `Nullable<ColorStruct>` wins, and a type text that
/// `Parser<BYTE,3>` rejects (two channels, or one above 255), like an unknown
/// techno, leaves `[AudioVisual]`'s value. `AirstrikeLineZAdjust` is read from
/// `[AudioVisual]` too.
#[test]
fn airstrike_line_color_resolves_from_the_owner_type_then_the_global() {
    use crate::rules::ini_parser::IniFile;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nAirstrikeLineColor=0,64,0\nAirstrikeLineZAdjust=-5\n\
         [InfantryTypes]\n0=BLUE\n1=SHORT\n2=WIDE\n\
         [BLUE]\nAirstrikeLineColor=0,0,255\n[SHORT]\nAirstrikeLineColor=1,2\n\
         [WIDE]\nAirstrikeLineColor=1,2,300\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    for (id, name) in [(1, "BLUE"), (2, "SHORT"), (3, "WIDE")] {
        let ty = sim.interner_mut_for_test().intern(name);
        let mut techno = GameEntity::test_default(id, name, "Americans", 10, 10);
        techno.set_type_ref_for_test(ty);
        sim.entities_mut_for_test().insert(techno);
    }
    assert_eq!(
        airstrike_line_color(&sim.substrate.entities, &sim.interner, 1, &rules),
        [0, 0, 255]
    );
    for id in [2, 3, 99] {
        assert_eq!(
            airstrike_line_color(&sim.substrate.entities, &sim.interner, id, &rules),
            [0, 64, 0],
            "{id}"
        );
    }
    assert_eq!(rules.general.airstrike_line_z_adjust, -5);
}

#[test]
fn airstrike_laser_target_color_resolves_from_the_strike_owner_type_then_the_global() {
    use crate::rules::ini_parser::IniFile;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nLaserTargetColor=0\n\
         [InfantryTypes]\n0=RED\n1=GREEN\n\
         [RED]\nLaserTargetColor=1\n[GREEN]\nLaserTargetColor=2\n",
    ))
    .unwrap();
    assert!(rules.phobos(), "the per-type key turns Phobos on");
    let mut sim = Simulation::new();
    for (id, name) in [(1, "RED"), (2, "GREEN")] {
        let ty = sim.interner_mut_for_test().intern(name);
        let mut techno = GameEntity::test_default(id, name, "Americans", 10, 10);
        techno.set_type_ref_for_test(ty);
        sim.entities_mut_for_test().insert(techno);
    }
    let mut marker = GameEntity::test_default(3, "MARKER", "Americans", 10, 10);
    marker.seldom.airstrike.set_test_marker(Some(1));
    sim.entities_mut_for_test().insert(marker);
    assert_eq!(
        airstrike_laser_target_color(&sim.substrate.entities, &sim.interner, 3, &rules),
        1
    );
    assert_eq!(
        airstrike_laser_target_color(&sim.substrate.entities, &sim.interner, 2, &rules),
        0,
        "a target with no strike owner uses [AudioVisual]"
    );
}

#[test]
fn retail_boris_building_attack_enters_designation_pose_and_starts_sortie() {
    let Some(mut f) = Fixture::new() else { return };
    let boris_type = f.rules.object("BORIS").unwrap();
    assert_eq!(boris_type.primary(), Some("AKM"));
    assert_eq!(boris_type.secondary(), Some("Flare"));
    assert_eq!(boris_type.airstrike.normal_count, 2);
    assert_eq!(boris_type.secondary_fire_frame, 0);
    assert_eq!(
        f.rules
            .animation_sequence("BORIS")
            .unwrap()
            .infantry_action(40)
            .unwrap()
            .start_frame,
        401
    );
    let health = f
        .sim
        .substrate
        .entities
        .health(f.target)
        .unwrap()
        .current();
    assert!(
        (f.sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &crate::sim::command::Command::Attack {
                attacker_id: f.boris,
                target_id: f.target,
            },
            &f.rules,
            None,
            &mut FrameEffects::default(),
        ))
        .is_ok()
    );
    f.sim.advance_tick(&[], Some(&f.rules), None, None, 67);
    let boris = f.sim.substrate.entities.get(f.boris).unwrap();
    // Original Infantry52083E..5208FE requests SecondaryFire on the first
    // designation; the existing Doing40/41 alone admits the Stage-only restart.
    assert_eq!(boris.mission_leaf.as_infantry().unwrap().doing(), 40);
    assert_eq!(
        f.sim.substrate.entities.infantry_sprite_pose(f.boris),
        Some((40, 0))
    );
    for _ in 0..120 {
        if f.sim.substrate.airstrike_manager(f.boris).unwrap().active() {
            break;
        }
        f.sim.advance_tick(&[], Some(&f.rules), None, None, 67);
    }
    let manager = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(manager.active() && manager.busy());
    assert_eq!(manager.target(), Some(f.target));
    assert_eq!(manager.aircraft().len(), 2);
    assert!(
        airstrike_designation_coordinates(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.terrain_objects,
            f.sim.map.resolved_terrain.as_ref(),
            &f.sim.map.shared_cell_dummy,
            f.sim.session.binary_frame(),
            f.boris,
            &f.rules
        )
        .is_some()
    );
    assert_eq!(
        f.sim
            .substrate
            .entities
            .health(f.target)
            .unwrap()
            .current(),
        health
    );
    airstrike_clear_target(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.house_alliances,
        &f.sim.houses,
        &f.sim.map,
        f.boris,
        &f.rules,
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    assert!(
        airstrike_designation_coordinates(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.terrain_objects,
            f.sim.map.resolved_terrain.as_ref(),
            &f.sim.map.shared_cell_dummy,
            f.sim.session.binary_frame(),
            f.boris,
            &f.rules
        )
        .is_none()
    );
}

#[test]
fn phobos_draws_the_designation_line_to_a_non_building_target() {
    let Some(mut f) = Fixture::new() else { return };
    let unit = f
        .sim
        .spawn_object_limbo_at_height("MTNK", "Russians", 15, 13, 0, 0, &f.rules)
        .unwrap();
    f.sim
        .substrate
        .airstrike_manager_mut(f.boris)
        .unwrap()
        .aim_at(unit);

    f.rules.set_phobos_for_test(false);
    assert!(
        airstrike_designation_coordinates(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.terrain_objects,
            f.sim.map.resolved_terrain.as_ref(),
            &f.sim.map.shared_cell_dummy,
            f.sim.session.binary_frame(),
            f.boris,
            &f.rules
        )
        .is_none(),
        "without Phobos the designation line still requires a building"
    );

    f.rules.set_phobos_for_test(true);
    assert!(
        airstrike_designation_coordinates(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.terrain_objects,
            f.sim.map.resolved_terrain.as_ref(),
            &f.sim.map.shared_cell_dummy,
            f.sim.session.binary_frame(),
            f.boris,
            &f.rules
        )
        .is_some(),
        "Phobos lets the line reach a moving unit"
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_flare_starts_two_aircraft_and_preserves_special_damage_suppression() {
    let Some(mut f) = Fixture::new() else { return };
    assert!(f.sim.substrate.airstrike_manager(f.boris).is_some());
    let health = f
        .sim
        .substrate
        .entities
        .health(f.target)
        .unwrap()
        .current();
    f.hit(f.boris, f.target);
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.busy() && m.active());
    assert_eq!(m.target(), Some(f.target));
    assert_eq!(m.aircraft().len(), 2);
    assert_eq!(m.remaining(), 2);
    for &plane in m.aircraft() {
        let e = f.sim.substrate.entities.get(plane).unwrap();
        assert_eq!(f.sim.interner.resolve(e.type_ref()), "BPLN");
        assert_eq!(e.airstrike_link(), Some(f.boris));
        assert!(matches!(
            f.sim.substrate.entities.attack_target_of(plane),
            Some(TargetKind::Cell(_, _))
        ));
        assert_eq!(e.veterancy.rank_kind(), VeterancyRank::Rookie);
    }
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(f.target)
            .unwrap()
            .airstrike_link(),
        Some(f.boris)
    );
    assert_eq!(
        f.sim
            .substrate
            .entities
            .health(f.target)
            .unwrap()
            .current(),
        health
    );
    assert!(airstrike_tint_active(&f.sim.substrate, f.target));
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn last_departure_starts_recharge_without_erasing_target() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    let aircraft = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    f.sim.session.set_binary_frame_for_test(40);
    crate::sim::world::Simulation::airstrike_remove_aircraft(
        &f.sim.session,
        &mut f.sim.substrate,
        f.boris,
        aircraft[0],
    );
    assert!(f.sim.substrate.airstrike_manager(f.boris).unwrap().busy());
    crate::sim::world::Simulation::airstrike_remove_aircraft(
        &f.sim.session,
        &mut f.sim.substrate,
        f.boris,
        aircraft[1],
    );
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(!m.busy() && !m.active());
    assert_eq!(m.target(), Some(f.target));
    assert_eq!(m.returned_at(), Some(40));
    f.sim.session.set_binary_frame_for_test(139);
    f.hit(f.boris, f.target);
    assert!(!f.sim.substrate.airstrike_manager(f.boris).unwrap().busy());
    f.sim.session.set_binary_frame_for_test(140);
    f.hit(f.boris, f.target);
    assert!(f.sim.substrate.airstrike_manager(f.boris).unwrap().busy());
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn unequal_ammo_retarget_cancels_and_empties_entire_sortie() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    let aircraft = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    f.sim
        .substrate
        .entities
        .get_mut(aircraft[0])
        .unwrap()
        .ammo_mut()
        .unwrap()
        .empty();
    let next = f
        .sim
        .spawn_object("GAPOWR", "Russians", 18, 12, 0, &f.rules)
        .unwrap();
    f.hit(f.boris, next);
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.busy());
    assert!(!m.active());
    assert_eq!(m.target(), None);
    for id in aircraft {
        let e = f.sim.substrate.entities.get(id).unwrap();
        assert_eq!(e.ammo().unwrap().current(), 0);
        assert_eq!(f.sim.substrate.entities.attack_target_of(id), None);
    }
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(f.target)
            .unwrap()
            .airstrike_link(),
        None
    );
}

#[test]
fn stopping_a_strike_after_a_failed_edge_search_kills_the_moving_plane_once() {
    use crate::sim::command::Command;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::motion_query::is_moving;

    crate::test_fixture::on_game_stack(|| {
        let Some(stock) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = stock.rules;
        // From the north, even the last search ring falls short of this
        // playable area. Both planes enter at zero, one already in motion.
        let header =
            crate::map::map_file::parse_header(&crate::rules::ini_parser::IniFile::from_str(
                "[Map]\nSize=0,0,40,144\nLocalSize=2,62,36,74\n",
            ))
            .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 7, 184);
        sim.install_playfield_from_map_header(&header);
        let owner = sim.intern("Russians");
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_is_human_for_test(true);
        house.set_current_iq_for_test(0);
        house.set_waypoint_edge_for_test(0);
        let boris = sim
            .spawn_object("BORIS", "Russians", 100, 100, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("GAPOWR", "Americans", 103, 100, 0, &rules)
            .unwrap();
        let attack = Command::Attack {
            attacker_id: boris,
            target_id: target,
        };
        assert!(sim.apply_command("Russians", &attack, Some(&rules)));
        let path = sim.path_grid_snapshot().unwrap();
        let registry = Some(rules.overlay_registry());
        let advance = |sim: &mut Simulation| {
            let tick = sim.advance_tick(&[], Some(&rules), Some(&path), registry, 67);
            assert!(tick.frame_committed);
        };
        for _ in 0..3 {
            advance(&mut sim);
        }
        let planes = sim
            .substrate
            .airstrike_manager(boris)
            .unwrap()
            .aircraft()
            .clone();
        let [moving, waiting] = planes[..] else {
            panic!("expected the two-plane sortie")
        };
        let moving_blocks_landing = sim.entities().flight_attitude(moving).blocks_landing();
        let waiting_blocks_landing = sim.entities().flight_attitude(waiting).blocks_landing();
        let mover = sim.entities().get(moving).unwrap();
        assert_eq!((mover.position.rx(), mover.position.ry()), (0, 0));
        assert_eq!(is_moving(mover, moving_blocks_landing), Some(true));
        assert_eq!(
            is_moving(sim.entities().get(waiting).unwrap(), waiting_blocks_landing),
            Some(false)
        );
        let hp = sim.entities().health(waiting).unwrap();
        assert!(sim.airstrike_tint_active(target));
        let stop = Command::Stop { entity_id: boris };
        assert!(sim.apply_command("Russians", &stop, Some(&rules)));
        assert!(!sim.airstrike_tint_active(target));
        assert_eq!(sim.entities().health(waiting), Some(hp));
        assert_eq!(sim.entities().health(moving).unwrap().current(), 0);
        let wreck = sim.entities().get(moving).unwrap();
        assert!(wreck.crash.is_crashing());
        let fly = wreck.locomotor.as_ref().unwrap().fly_runtime().unwrap();
        assert_eq!(fly.destination(), DriveCoord { x: 0, y: 0, z: 0 });
        for _ in 0..44 {
            advance(&mut sim);
        }
        assert!(planes.iter().all(|&id| !sim.entities().contains(id)));
        assert_eq!(sim.houses.get(&owner).unwrap().stats().units_lost(), 1);
    });
}

#[test]
fn only_the_current_designator_hands_off_a_building_marker_on_stop() {
    let rules = RuleSet::empty_for_test();
    assert!(!rules.phobos());
    let mut sim = Simulation::new();
    let target = 4;
    let mut building = GameEntity::test_default(target, "GAPOWR", "Americans", 15, 12);
    building.set_category_for_test(EntityCategory::Structure);
    sim.entities_mut_for_test().insert(building);
    for (id, house) in [(1, "Russians"), (2, "Arabs"), (3, "Africans")] {
        let mut unit = GameEntity::test_default(id, "BORIS", house, 12, 12);
        unit.set_category_for_test(EntityCategory::Infantry);
        unit.seldom.airstrike.attach_link(id);
        let mut strike = AirstrikeManager::new(Default::default());
        strike.aim_at(target);
        unit.seldom.airstrike.install_manager(strike);
        sim.entities_mut_for_test().insert(unit);
    }
    // The most recent designation need not be the last manager created.
    for id in [3, 1, 2] {
        Simulation::airstrike_mark_target(&sim.session, &mut sim.substrate, id, target, rules);
    }
    assert_eq!(airstrike_target_owner(sim.entities(), target), Some(2));
    for stops in [
        [(1, Some(2)), (2, Some(3)), (3, None)],
        // With two replacements, the last manager created takes over.
        [(2, Some(3)), (3, Some(1)), (1, None)],
    ] {
        let mut sim = sim.clone();
        for (id, expected) in stops {
            airstrike_clear_target(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                &sim.map,
                id,
                rules,
            );
            assert_eq!(sim.substrate.airstrike_manager(id).unwrap().target(), None);
            assert_eq!(airstrike_target_owner(sim.entities(), target), expected);
            assert_eq!(sim.airstrike_tint_active(target), expected.is_some());
        }
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn marker_restoration_uses_last_other_manager_even_after_its_sortie_finished() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    let second = f
        .sim
        .spawn_object("BORIS", "Americans", 12, 14, 0, &f.rules)
        .unwrap();
    f.hit(second, f.target);
    let first_planes = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    for id in first_planes {
        crate::sim::world::Simulation::airstrike_remove_aircraft(
            &f.sim.session,
            &mut f.sim.substrate,
            f.boris,
            id,
        );
    }
    airstrike_clear_target(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.house_alliances,
        &f.sim.houses,
        &f.sim.map,
        second,
        &f.rules,
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(f.target)
            .unwrap()
            .airstrike_link(),
        Some(f.boris)
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_non_building_marker_is_one_pointer_not_a_manager_target_set() {
    let Some(mut f) = Fixture::new() else { return };
    f.rules.set_phobos_for_test(true);
    let unit = f
        .sim
        .spawn_object_limbo_at_height("MTNK", "Russians", 15, 13, 0, 0, &f.rules)
        .unwrap();
    let second = f
        .sim
        .spawn_object("BORIS", "Americans", 12, 14, 0, &f.rules)
        .unwrap();
    f.hit(f.boris, unit);
    f.hit(second, unit);
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_marker(),
        Some(second),
        "the later manager overwrites Phobos' single marker pointer"
    );
    let next = f
        .sim
        .spawn_object("GAPOWR", "Russians", 18, 12, 0, &f.rules)
        .unwrap();
    f.hit(second, next);
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_marker(),
        None,
        "ResetTarget clears the old target's marker even while the first manager still targets it"
    );
    assert_eq!(
        f.sim.substrate.airstrike_manager(f.boris).unwrap().target(),
        Some(unit),
        "the first manager still designates the unit; it does not restore a derived marker"
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_non_building_marker_restores_the_last_other_manager_on_stop() {
    let Some(mut f) = Fixture::new() else { return };
    f.rules.set_phobos_for_test(true);
    let unit = f
        .sim
        .spawn_object_limbo_at_height("MTNK", "Russians", 15, 13, 0, 0, &f.rules)
        .unwrap();
    let second = f
        .sim
        .spawn_object("BORIS", "Americans", 12, 14, 0, &f.rules)
        .unwrap();
    f.hit(f.boris, unit);
    f.hit(second, unit);
    airstrike_clear_target(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.house_alliances,
        &f.sim.houses,
        &f.sim.map,
        second,
        &f.rules,
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_marker(),
        Some(f.boris),
        "Stop_ResetForTarget restores the last other manager that still targets the unit"
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_dead_non_building_target_cancels_the_sortie() {
    let Some(mut f) = Fixture::new() else { return };
    f.rules.set_phobos_for_test(true);
    let unit = f
        .sim
        .spawn_object_limbo_at_height("MTNK", "Russians", 15, 13, 0, 0, &f.rules)
        .unwrap();
    f.hit(f.boris, unit);
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.busy() && m.active());
    assert_eq!(m.target(), Some(unit));
    assert_eq!(m.aircraft().len(), 2);
    assert_eq!(
        airstrike_target_owner(&f.sim.substrate.entities, unit),
        Some(f.boris),
        "a non-building target keeps the manager marker"
    );
    assert!(
        f.sim
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_marker()
            == Some(f.boris),
        "the non-building target stores Phobos' single manager marker"
    );
    assert_eq!(
        f.sim.substrate.entities.get(unit).unwrap().airstrike_link(),
        None,
        "the marker is not a Techno+294 aircraft/designator link"
    );
    assert_ne!(
        f.sim.substrate.entities.airstrike_tint(unit).unwrap(),
        Default::default(),
        "Phobos StartAirstrikeTimer runs on the non-building target"
    );
    assert_eq!(
        f.sim.substrate.entities.get(unit).unwrap().airstrike_link(),
        None,
        "the marker is not a Techno+294 aircraft/designator link"
    );

    f.sim
        .substrate
        .entities
        .health_mut_for_test(unit)
        .unwrap()
        .set(0);
    airstrike_pointer_expired(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.fog,
        &f.sim.house_alliances,
        &mut f.sim.sound_events,
        &f.sim.houses,
        &f.sim.map,
        &f.sim.super_weapons,
        f.boris,
        unit,
        &f.rules,
        &mut FrameEffects::default(),
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert_eq!(m.target(), None);
    assert!(!m.active());
    assert!(
        m.busy(),
        "the aircraft still have to retreat and be removed"
    );
    assert_eq!(
        airstrike_target_owner(&f.sim.substrate.entities, unit),
        None,
        "clearing the manager removes the single non-building marker"
    );
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_marker(),
        None,
        "the marker field itself is cleared"
    );
    let house = f.sim.substrate.entities.get(f.boris).unwrap().owner();
    assert!(
        !f.sim.sound_events.iter().any(|event| matches!(event,
            SimSoundEvent::VocAt { sound_id, audible_to: Some(houses), .. }
                if sound_id.name_in(&f.rules) == "MIGMissionAborted" && *houses == [house, house]
        )),
        "target death cancels the sortie silently without playing the abort voice"
    );
    for &plane in m.aircraft() {
        assert_eq!(f.sim.substrate.entities.attack_target_of(plane), None);
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn live_target_expiry_preserves_strike_dead_target_expiry_cancels_it() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    airstrike_pointer_expired(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.fog,
        &f.sim.house_alliances,
        &mut f.sim.sound_events,
        &f.sim.houses,
        &f.sim.map,
        &f.sim.super_weapons,
        f.boris,
        f.target,
        &f.rules,
        &mut FrameEffects::default(),
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    assert_eq!(
        f.sim.substrate.airstrike_manager(f.boris).unwrap().target(),
        Some(f.target)
    );
    f.sim
        .substrate
        .entities
        .health_mut_for_test(f.target)
        .unwrap()
        .set(0);
    airstrike_pointer_expired(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.fog,
        &f.sim.house_alliances,
        &mut f.sim.sound_events,
        &f.sim.houses,
        &f.sim.map,
        &f.sim.super_weapons,
        f.boris,
        f.target,
        &f.rules,
        &mut FrameEffects::default(),
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    assert_eq!(
        f.sim.substrate.airstrike_manager(f.boris).unwrap().target(),
        None
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn owner_target_change_cancels_but_leaves_planes_until_their_departure() {
    let Some(mut f) = Fixture::new() else { return };
    f.sim
        .assign_target_represented(
            f.boris,
            Some(TargetKind::Entity(f.target)),
            &f.rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    f.hit(f.boris, f.target);
    f.sim
        .assign_target_represented(f.boris, None, &f.rules, &mut FrameEffects::default())
        .unwrap();
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.busy());
    assert_eq!(m.target(), None);
    assert_eq!(m.aircraft().len(), 2);
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn equal_ammo_retarget_transfers_marker_and_gives_planes_object_targets() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    let next = f
        .sim
        .spawn_object("GAPOWR", "Russians", 18, 12, 0, &f.rules)
        .unwrap();
    let original = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    f.hit(f.boris, next);
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert_eq!(*m.aircraft(), original);
    assert_eq!(m.target(), Some(next));
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(f.target)
            .unwrap()
            .airstrike_link(),
        None
    );
    for plane in original {
        assert_eq!(
            f.sim.substrate.entities.attack_target_of(plane),
            Some(TargetKind::Entity(next))
        );
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn owner_expiry_unlinks_surviving_planes_and_clears_the_designation() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    let planes = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    airstrike_pointer_expired(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.fog,
        &f.sim.house_alliances,
        &mut f.sim.sound_events,
        &f.sim.houses,
        &f.sim.map,
        &f.sim.super_weapons,
        f.boris,
        f.boris,
        &f.rules,
        &mut FrameEffects::default(),
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    let house = f.sim.substrate.entities.get(f.boris).unwrap().owner();
    assert!(f.sim.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::VocAt { sound_id, audible_to: Some(houses), .. }
            if sound_id.name_in(&f.rules) == "MIGMissionAborted" && *houses == [house, house]
    )));
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.aircraft().is_empty());
    assert!(!m.busy() && !m.active());
    for id in planes {
        assert_eq!(
            f.sim.substrate.entities.get(id).unwrap().airstrike_link(),
            None
        );
    }
    assert_eq!(
        f.sim
            .substrate
            .entities
            .get(f.target)
            .unwrap()
            .airstrike_link(),
        None
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn snapshot_preserves_cancelled_sortie_and_rejects_unresolved_manager_references() {
    use crate::sim::snapshot::GameSnapshot;
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    airstrike_clear_target(
        &mut f.sim.substrate,
        &f.sim.interner,
        &f.sim.terrain_objects,
        &f.sim.session,
        &f.sim.house_alliances,
        &f.sim.houses,
        &f.sim.map,
        f.boris,
        &f.rules,
    );
    f.sim.apply_call_follow_ups_for_test(&f.rules);
    // Scenario RNG intentionally reseeds on native-shaped load; compare the
    // manager's retained state, not the whole pre-load simulation hash.
    let before = f
        .sim
        .substrate
        .entities
        .get(f.boris)
        .unwrap()
        .seldom
        .airstrike
        .clone();
    let bytes = GameSnapshot::save(&f.sim, 0, 0, "airstrike", 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(
        *loaded
            .substrate
            .entities
            .get(f.boris)
            .unwrap()
            .seldom
            .airstrike,
        *before
    );
    let m = loaded.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.busy());
    assert!(!m.active());
    assert!(m.target().is_none());
    assert_eq!(m.aircraft().len(), 2);
    for &plane in m.aircraft() {
        assert_eq!(
            loaded
                .substrate
                .entities
                .get(plane)
                .unwrap()
                .airstrike_link(),
            Some(f.boris)
        );
    }
    f.sim
        .substrate
        .airstrike_manager_mut(f.boris)
        .unwrap()
        .aircraft_mut_for_test()
        .push(u64::MAX);
    let bytes = GameSnapshot::save(&f.sim, 0, 0, "invalid", 0);
    let mut invalid = GameSnapshot::load(&bytes).unwrap().sim;
    assert!(invalid.restore_after_snapshot_load().is_err());
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn snapshot_preserves_a_non_building_marker_owner() {
    use crate::sim::snapshot::GameSnapshot;

    let Some(mut f) = Fixture::new() else { return };
    f.rules.set_phobos_for_test(true);
    let unit = f
        .sim
        .spawn_object_limbo_at_height("MTNK", "Russians", 15, 13, 0, 0, &f.rules)
        .unwrap();
    f.hit(f.boris, unit);
    let bytes = GameSnapshot::save(&f.sim, 0, 0, "airstrike-marker", 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(
        loaded
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_marker(),
        Some(f.boris),
        "the saved Techno keeps its single Phobos marker owner"
    );
    assert_eq!(
        loaded
            .substrate
            .entities
            .get(unit)
            .unwrap()
            .airstrike_link(),
        None,
        "a non-building marker never becomes a Techno+294 link"
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn live_detach_keeps_designator_and_aircraft_aimed_at_the_strike_target() {
    let Some(mut f) = Fixture::new() else { return };
    f.sim
        .assign_target_represented(
            f.boris,
            Some(TargetKind::Entity(f.target)),
            &f.rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    f.hit(f.boris, f.target);
    f.sim
        .stop_all_targeting_on_detach(f.target, &f.rules, &mut FrameEffects::default());
    assert_eq!(
        f.sim.substrate.entities.attack_target_of(f.boris),
        Some(TargetKind::Entity(f.target))
    );
    assert!(f.sim.substrate.airstrike_manager(f.boris).unwrap().active());
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn elite_boris_selects_four_rookie_planes_and_the_shorter_recharge() {
    let Some(mut f) = Fixture::new() else { return };
    f.sim
        .substrate
        .entities
        .get_mut(f.boris)
        .unwrap()
        .veterancy
        .set_elite();
    f.hit(f.boris, f.target);
    let aircraft = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    assert_eq!(aircraft.len(), 4);
    for &id in &aircraft {
        assert_eq!(
            f.sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .veterancy
                .rank_kind(),
            VeterancyRank::Rookie
        );
    }
    f.sim.session.set_binary_frame_for_test(10);
    for id in aircraft {
        crate::sim::world::Simulation::airstrike_remove_aircraft(
            &f.sim.session,
            &mut f.sim.substrate,
            f.boris,
            id,
        );
    }
    f.sim.session.set_binary_frame_for_test(59);
    f.hit(f.boris, f.target);
    assert!(!f.sim.substrate.airstrike_manager(f.boris).unwrap().busy());
    f.sim.session.set_binary_frame_for_test(60);
    f.hit(f.boris, f.target);
    assert_eq!(
        f.sim
            .substrate
            .airstrike_manager(f.boris)
            .unwrap()
            .aircraft()
            .len(),
        4
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_different_target_is_admitted_before_same_target_recharge() {
    let Some(mut f) = Fixture::new() else { return };
    f.hit(f.boris, f.target);
    let planes = f
        .sim
        .substrate
        .airstrike_manager(f.boris)
        .unwrap()
        .aircraft()
        .clone();
    f.sim.session.set_binary_frame_for_test(20);
    for id in planes {
        crate::sim::world::Simulation::airstrike_remove_aircraft(
            &f.sim.session,
            &mut f.sim.substrate,
            f.boris,
            id,
        );
    }
    let other = f
        .sim
        .spawn_object("GAPOWR", "Russians", 18, 12, 0, &f.rules)
        .unwrap();
    f.hit(f.boris, other);
    let m = f.sim.substrate.airstrike_manager(f.boris).unwrap();
    assert!(m.busy());
    assert_eq!(m.target(), Some(other));
}
