use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_diplomacy::install_house_alliances;
use crate::util::fixed_math::SimFixed;

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nCloakingStages=9\nCloakDelay=.02\n\
         [AudioVisual]\nCloakSound=NavalUnitEmerge\n\
         [VehicleTypes]\n0=SUB\n1=RANKED\n2=DEST\n\
         [BuildingTypes]\n0=NAYARD\n1=GAPOWR\n\
         [SUB]\nStrength=600\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\nSensorsSight=7\n\
         [DEST]\nStrength=600\nSpeed=6\nSensors=yes\nSensorsSight=8\n\
         [RANKED]\nStrength=600\nSpeed=4\nVeteranAbilities=CLOAK\nEliteAbilities=CLOAK\n\
         [NAYARD]\nStrength=1000\nWeaponsFactory=yes\n\
         [GAPOWR]\nStrength=750\n",
        ),
        &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("stock cloak rules")
}

fn spawned_sub() -> (Simulation, RuleSet, u64) {
    let rules = rules();
    let mut sim = Simulation::with_seed(0xC10A_C001);
    sim.fog.set_width_for_test(64);
    sim.fog.set_height_for_test(64);
    sim.playfield_bounds = Some(PlayfieldBounds::from_normalized_local_size(
        64, 2, 2, 56, 52,
    ));
    let bounds = sim.playfield_bounds.unwrap();
    let (rx, ry) = (8u16..56)
        .flat_map(|ry| (8u16..56).map(move |rx| (rx, ry)))
        .find(|&(rx, ry)| bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
        .expect("interior mode-one cell");
    let id = sim
        .spawn_object_at_height("SUB", "Soviet", rx, ry, 0, 0, &rules)
        .unwrap();
    (sim, rules, id)
}

#[test]
fn stock_cloak_producer_healthy_trace_uses_type_speed_and_no_rng() {
    let (mut sim, rules, id) = spawned_sub();
    let before = sim.scenario_rng.logical_state();
    tick_stock_cloak_producer(
        &mut sim,
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        1
    );
    assert_eq!(sim.scenario_rng.logical_state(), before);
    let entity = sim.substrate.entities.get(id).unwrap();
    assert!(matches!(
        sim.sound_events.as_slice(),
        [crate::sim::world::SimSoundEvent::CloakSound {
            sound_id,
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: 0,
        }] if sound_id.name_in(&rules) == "NavalUnitEmerge"
            && *rx == entity.position.rx()
            && *ry == entity.position.ry()
            && *sub_x == entity.position.sub_x()
            && *sub_y == entity.position.sub_y()
    ));
    assert_eq!(
        sim.interner.get("NavalUnitEmerge"),
        None,
        "the transient entering-cloak cue must not mutate serialized interner state"
    );
    for frame in 1..=5 {
        sim.session.set_binary_frame_for_test(frame);
        tick_stock_cloak_producer(
            &mut sim,
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        2
    );
    assert_eq!(
        sim.sound_events.len(),
        1,
        "states one/two do not replay CloakSound"
    );
}

#[test]
fn stock_cloak_producer_weapons_factory_contact_blocks_entry() {
    let (mut sim, rules, id) = spawned_sub();
    let yard = sim
        .spawn_object_at_height("NAYARD", "Soviet", 30, 40, 0, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(yard);
    tick_stock_cloak_producer(
        &mut sim,
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        0
    );

    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .radio_contacts
        .remove(yard);
    tick_stock_cloak_producer(
        &mut sim,
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        1
    );
}

#[test]
fn chrono_warp_surfaces_a_fully_cloaked_sub() {
    // The surviving live `ShouldUncloak` arm in stock data once EMP is excluded:
    // `vt+0x1D4`/`vt+0x1D8` WarpIn/WarpOut. `StartUncloaking(0)` owns the cue.
    let (mut sim, rules, id) = spawned_sub();
    sim.substrate.entities.update_cloak(id, |cloak| {
        cloak.establish_unlimbo_fully_cloaked();
    });
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(id)
        .unwrap();
    entity.set_temporal_for_test(
        status,
        crate::sim::temporal::TemporalState::warped_by_for_test(99),
    );
    tick_stock_cloak_producer(
        &mut sim,
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        3
    );
    assert!(matches!(
        sim.sound_events.as_slice(),
        [crate::sim::world::SimSoundEvent::CloakSound { sound_id, .. }]
            if sound_id.name_in(&rules) == "NavalUnitEmerge"
    ));
}

#[test]
fn sensor_deposit_alone_never_force_cloaks_an_eligible_unit() {
    // The DRIFT this slice corrects. `TechnoClass+0x420 @ 0x006F4EB0` gates its
    // cloak arm on `CellClass::IsVisibleToHouse` — the `CloakedByHouses` bit
    // written only by a `CloakGenerator=yes` building. VERA substituted
    // `fog.is_cell_visible(owner, ...)`, which is
    // true for a unit standing on its own revealed cell, so every sensor
    // deposit that touched the cell force-cloaked it and played CloakSound.
    let (mut sim, rules, cloaker) = spawned_sub();
    let (cell, owner) = sim
        .substrate
        .entities
        .get(cloaker)
        .map(|entity| ((entity.position.rx(), entity.position.ry()), entity.owner()))
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, cell.0, cell.1);

    sensor_reevaluate_stock_cloak(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_outputs,
        &sim.houses,
        cloaker,
        None,
    );
    sim.apply_call_follow_ups_for_test(&rules);

    assert_eq!(
        sim.substrate
            .entities
            .get(cloaker)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        0,
        "no cloak generator field means the vt+0x420 cloak arm never runs"
    );
    assert!(sim.sound_events.is_empty());
}

#[test]
fn the_weapon_rearm_countdown_blocks_the_next_auto_cloak() {
    // `CanAutoCloak @ 0x006FBDC0` step 3 reads `TechnoClass+0x2EC/+0x2F4`,
    // written by `TechnoClass::Fire_At @ 0x006FDD50`. VERA documented this pair
    // as the ReCloak delay and left it unarmed, so a sub that surfaced to fire
    // could dive again on the very next tick.
    let (mut sim, rules, id) = spawned_sub();
    sim.substrate
        .entities
        .rearm_timer_mut_for_test(id)
        .unwrap()
        .set_for_test(crate::sim::timer::CdTimer::started(0, 20));

    for frame in 0..20 {
        sim.session.set_binary_frame_for_test(frame);
        tick_stock_cloak_producer(
            &mut sim,
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .cloak()
                .unwrap()
                .state(),
            0,
            "frame {frame} is still inside the ROF window"
        );
    }
    sim.session.set_binary_frame_for_test(20);
    tick_stock_cloak_producer(
        &mut sim,
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        1,
        "the rearm countdown has expired, so the auto-cloak may begin"
    );
}

/// The neighbour's House asks about the mover (`0x004D87E8..0x004D87EF`): a
/// sensor whose House allies the mover's one way leaves it cloaked, and the
/// mover's own one-way alliance does not.
#[test]
fn a_sensors_neighbour_asks_its_own_house_about_the_mover() {
    use crate::map::houses::HouseAllianceMap;
    use crate::sim::house_diplomacy::HouseAllianceAdmission;

    let (mut sim, rules, id) = spawned_sub();
    let cell = sim
        .substrate
        .entities
        .get(id)
        .map(|entity| (entity.position.rx(), entity.position.ry()))
        .unwrap();
    sim.substrate.entities.update_cloak(id, |cloak| {
        cloak.establish_unlimbo_fully_cloaked();
    });
    sim.spawn_object_at_height("DEST", "Americans", cell.0 + 1, cell.1, 0, 0, &rules)
        .unwrap();
    let one_way = |asker: &str, other: &str| {
        HouseAllianceAdmission::Admitted(HouseAllianceMap::from([(
            asker.to_ascii_uppercase(),
            [other.to_ascii_uppercase()].into(),
        )]))
    };
    install_house_alliances(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        one_way("Americans", "Soviet"),
        &rules,
    );
    assert!(!uncloak_on_sensor_neighbour_after_cell_entry(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        &rules
    ));
    install_house_alliances(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        one_way("Soviet", "Americans"),
        &rules,
    );
    assert!(uncloak_on_sensor_neighbour_after_cell_entry(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        &rules
    ));
}

#[test]
fn the_sensors_neighbour_pick_is_nearest_to_the_cell_origin_not_lowest_id() {
    // With the `{0, 0}` offset the callsite passes, `Find_Nearest_Object`
    // ranks by `ftol(Sqrt_Approx((X & 0xFF)^2 + (Y & 0xFF)^2))` — the object's
    // own sub-cell lepton offset from the cell's NW corner — and keeps the
    // first of equal distances.
    for dest_wins in [false, true] {
        let (mut sim, rules, id) = spawned_sub();
        let cell = sim
            .substrate
            .entities
            .get(id)
            .map(|entity| (entity.position.rx(), entity.position.ry()))
            .unwrap();
        sim.substrate.entities.update_cloak(id, |cloak| {
            cloak.establish_unlimbo_fully_cloaked();
        });

        let blocker = sim
            .spawn_object_at_height("RANKED", "Neutral", cell.0 + 1, cell.1, 0, 0, &rules)
            .unwrap();
        let dest = sim
            .spawn_object_at_height("DEST", "Americans", cell.0 + 1, cell.1, 0, 0, &rules)
            .unwrap();
        let (near, far) = if dest_wins {
            (dest, blocker)
        } else {
            (blocker, dest)
        };
        for (entity_id, offset) in [(near, 10i32), (far, 200i32)] {
            let entity = sim.substrate.entities.get_mut(entity_id).unwrap();
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(offset));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(offset));
        }

        assert_eq!(
            uncloak_on_sensor_neighbour_after_cell_entry(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &mut sim.sound_events,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                &rules
            ),
            dest_wins,
            "the single inspected object is the one nearest the cell origin"
        );
    }
}

/// Phobos ORs `AE.Cloakable` into the live Techno flag and `AE.ForceDecloak`
/// into the two cloak decisions (`Hooks.Cloak.cpp`): the effect can install
/// the runtime for a type without `Cloakable=`, and a forced decloak vetoes
/// the ready check while requesting the decloak.
#[test]
fn attach_effect_cloakable_and_force_decloak_move_the_gates() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nCloakingStages=9\nCloakDelay=.02\n\
         [VehicleTypes]\n0=TANK\n1=SUB\n\
         [TANK]\nStrength=600\nSpeed=4\nAttachEffect.AttachTypes=AE_CLOAK\n\
         [SUB]\nStrength=600\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\n\
         AttachEffect.AttachTypes=AE_FORCE\n\
         [AttachEffectTypes]\n0=AE_CLOAK\n1=AE_FORCE\n\
         [AE_CLOAK]\nDuration=-1\nCloakable=yes\n\
         [AE_FORCE]\nDuration=-1\nForceDecloak=yes\n",
    ))
    .expect("cloak effect rules");
    let mut sim = Simulation::with_seed(0xC10A_C0DE);
    sim.fog.set_width_for_test(64);
    sim.fog.set_height_for_test(64);
    sim.playfield_bounds = Some(PlayfieldBounds::from_normalized_local_size(
        64, 2, 2, 56, 52,
    ));
    let bounds = sim.playfield_bounds.unwrap();
    let (rx, ry) = (8u16..56)
        .flat_map(|ry| (8u16..56).map(move |rx| (rx, ry)))
        .find(|&(rx, ry)| bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
        .expect("interior mode-one cell");

    let tank = sim
        .spawn_object_at_height("TANK", "Soviet", rx, ry, 0, 0, &rules)
        .unwrap();
    sim.update_phobos_attach_effects(tank, &rules);
    tick_stock_cloak_producer(
        &mut sim,
        tank,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        sim.substrate.entities.get(tank).unwrap().cloak().is_some(),
        "AE Cloakable installs the runtime for a non-Cloakable type"
    );
    let facts = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        Some(&sim.bombs),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        tank,
        &rules,
        None,
    )
    .expect("tank facts");
    assert!(facts.can_auto_cloak);
    assert!(!facts.should_uncloak);

    let sub = sim
        .spawn_object_at_height("SUB", "Soviet", rx + 2, ry, 0, 0, &rules)
        .unwrap();
    sim.update_phobos_attach_effects(sub, &rules);
    tick_stock_cloak_producer(
        &mut sim,
        sub,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let facts = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        Some(&sim.bombs),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        sub,
        &rules,
        None,
    )
    .expect("sub facts");
    assert!(!facts.can_auto_cloak, "ForceDecloak vetoes the ready check");
    assert!(facts.should_uncloak, "ForceDecloak requests the decloak");
}

/// A submarine whose torpedo has `decloak`, and the ship five cells east that
/// it is ordered to sink.
fn hunting_sub(phobos: bool, decloak: &str, strength: i32) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos={phobos}\nCloakingStages=9\nCloakDelay=.02\n\
         [VehicleTypes]\n0=SUB\n1=SHIP\n\
         [SUB]\nStrength=600\nSpeed=4\nSight=10\nCloakable=yes\nCloakingSpeed=1\nCost=1000\n\
         Trainable=yes\nVeteranAbilities=STRONGER\nPrimary=Torpedo\nROT=5\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [SHIP]\nStrength={strength}\nSpeed=4\nSight=5\nCost=1000\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [Torpedo]\nDamage=50\nROF=120\nRange=7\nSpeed=10\nProjectile=Fish\nWarhead=AP\n\
         DecloakToFire={decloak}\n\
         [Fish]\nAG=yes\nROT=60\nImage=none\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .expect("submarine rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6FCFE0);
    let sub = sim
        .spawn_object_at_height("SUB", "Americans", 10, 10, 64, 0, &rules)
        .expect("submarine");
    let ship = sim
        .spawn_object_at_height("SHIP", "Russians", 15, 10, 0, 0, &rules)
        .expect("ship");
    crate::sim::arena_fixture::discover(&mut sim, ship);
    // It has just been surfaced, as a hit does.
    let frame = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .install_cloak_record(sub, crate::sim::cloak_disguise::CloakRuntime::new(frame));
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Attack {
            attacker_id: sub,
            target_id: ship,
        },
        Some(&rules),
    ));
    (sim, rules, sub, ship)
}

/// The original's submarine stays up as long as it has a target in range.
/// With Phobos one whose torpedo has `DecloakToFire=no` dives again and goes
/// on firing.
#[test]
fn a_surfaced_sub_dives_again_while_it_attacks_with_phobos() {
    for (phobos, decloak, dives) in [
        (false, "no", false),
        (true, "no", true),
        (true, "yes", false),
    ] {
        let (mut sim, rules, sub, ship) = hunting_sub(phobos, decloak, 30_000);
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        // Keep it up until its first torpedo has gone and it reloads.
        let (mut submerged_at, mut shots) = (None, Vec::new());
        for frame in 0..600 {
            if shots.first().is_none_or(|&first| frame == first + 1) {
                let now = sim.session.binary_frame() as i32;
                sim.substrate
                    .entities
                    .install_cloak_record(sub, crate::sim::cloak_disguise::CloakRuntime::new(now));
            }
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            // The list keeps every shot so far.
            let fired = sim
                .fire_events
                .iter()
                .filter(|event| event.attacker_id == sub);
            if fired.count() > shots.len() {
                shots.push(frame);
            }
            let state = sim
                .substrate
                .entities
                .get(sub)
                .unwrap()
                .cloak()
                .unwrap()
                .state();
            if state == 2 && submerged_at.is_none() {
                submerged_at = Some(frame);
            }
        }
        let what = format!("Phobos {phobos}, DecloakToFire={decloak}: {submerged_at:?}, {shots:?}");
        assert!(shots.len() >= 4, "{what}");
        assert_eq!(submerged_at.is_some(), dives, "{what}");
        if let Some(at) = submerged_at {
            assert!(at < shots[0] + 60, "it dives while it reloads: {what}");
        }
        assert!(sim.substrate.entities.health(ship).unwrap().current() < 30_000);
    }
}

/// Phobos' reload gate is `TechnoExt::CanCloakDuringRearm`, which the
/// `RearmDelay` hook (`0x6FCFE0`) overwrites from the weapon that just fired,
/// not from the weapon selected now. A surfaced sub whose last shot came from
/// a `DecloakToFire=no` weapon dives while that shot's rearm timer runs even
/// when the currently selected weapon decloaks; a `DecloakToFire=yes` shot
/// keeps it up even when the selected weapon would not decloak.
#[test]
fn phobos_recloak_while_rearming_reads_the_weapon_last_fired() {
    for (phobos, primary, last_fired_decloaks, expects) in [
        (true, "TorpedoHidden", false, true),
        (true, "TorpedoHidden", true, false),
        (true, "TorpedoVisible", false, true),
        (true, "TorpedoVisible", true, false),
        (false, "TorpedoHidden", false, false),
        (false, "TorpedoVisible", false, false),
    ] {
        let secondary = if primary == "TorpedoHidden" {
            "TorpedoVisible"
        } else {
            "TorpedoHidden"
        };
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[General]\nPhobos={phobos}\nCloakingStages=9\nCloakDelay=.02\n\
             [VehicleTypes]\n0=SUB\n\
             [SUB]\nStrength=600\nSpeed=4\nSight=10\nCloakable=yes\nCloakingSpeed=1\nCost=1000\n\
             Primary={primary}\nSecondary={secondary}\nROT=5\n\
             Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
             [TorpedoHidden]\nDamage=50\nROF=120\nRange=7\nSpeed=10\nProjectile=Fish\nWarhead=AP\n\
             DecloakToFire=no\n\
             [TorpedoVisible]\nDamage=50\nROF=120\nRange=7\nSpeed=10\nProjectile=Fish\nWarhead=AP\n\
             DecloakToFire=yes\n\
             [Fish]\nAG=yes\nROT=60\nImage=none\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )))
        .expect("two-weapon submarine rules");
        let mut sim = Simulation::with_seed(0x6FCF_E0);
        sim.fog.set_width_for_test(64);
        sim.fog.set_height_for_test(64);
        sim.playfield_bounds = Some(PlayfieldBounds::from_normalized_local_size(
            64, 2, 2, 56, 52,
        ));
        let bounds = sim.playfield_bounds.unwrap();
        let (rx, ry) = (8u16..56)
            .flat_map(|ry| (8u16..56).map(move |rx| (rx, ry)))
            .find(|&(rx, ry)| bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
            .expect("interior mode-one cell");
        let sub = sim
            .spawn_object_at_height("SUB", "Americans", rx, ry, 64, 0, &rules)
            .expect("submarine");
        let frame = sim.session.binary_frame() as i32;
        sim.substrate
            .entities
            .install_cloak_record(sub, crate::sim::cloak_disguise::CloakRuntime::new(frame));
        {
            let (entity, rearm) = sim
                .substrate
                .entities
                .get_mut_with_rearm_timer(sub)
                .expect("submarine rearm timer");
            entity.rearm_after_fire(rearm, frame, 120, &[], 0, !last_fired_decloaks && phobos);
        }
        assert!(
            !sim.substrate
                .entities
                .rearm_timer(sub)
                .unwrap()
                .timer()
                .expired(frame),
            "the rearm timer must still be running"
        );
        let facts = stock_cloak_tick_facts(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.houses,
            Some(&sim.bombs),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            sub,
            &rules,
            None,
        )
        .expect("submarine facts");
        let what = format!(
            "Phobos {phobos}, selected {primary}, last shot decloaks {last_fired_decloaks}"
        );
        assert_eq!(facts.can_auto_cloak, expects, "{what}");
    }
}

/// A cloakable Gattling unit whose stage-0 pair fires `DecloakToFire=no`
/// guns and whose stage-1 pair fires `DecloakToFire=yes` guns, hunting a ship
/// in range.
fn hunting_gattling_sub(phobos: bool) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos={phobos}\nCloakingStages=9\nCloakDelay=.02\n\
         [VehicleTypes]\n0=GATSUB\n1=SHIP\n\
         [GATSUB]\nStrength=600\nSpeed=4\nSight=10\nCloakable=yes\nCloakingSpeed=1\nCost=1000\n\
         TurretCount=1\nIsGattling=yes\nWeaponCount=4\nWeaponStages=2\nStage1=50\nStage2=100\n\
         RateUp=1\nRateDown=1\nWeapon1=GunHidden\nWeapon2=GunHidden\n\
         Weapon3=GunVisible\nWeapon4=GunVisible\nPrimary=GunHidden\nSecondary=GunHidden\nROT=5\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [SHIP]\nStrength=30000\nSpeed=4\nSight=5\nCost=1000\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [GunHidden]\nDamage=50\nROF=120\nRange=7\nSpeed=10\nProjectile=Fish\nWarhead=AP\n\
         DecloakToFire=no\n\
         [GunVisible]\nDamage=50\nROF=120\nRange=7\nSpeed=10\nProjectile=Fish\nWarhead=AP\n\
         DecloakToFire=yes\n\
         [Fish]\nAG=yes\nROT=60\nImage=none\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .expect("gattling submarine rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6F77_92);
    let sub = sim
        .spawn_object_at_height("GATSUB", "Americans", 10, 10, 64, 0, &rules)
        .expect("gattling submarine");
    let ship = sim
        .spawn_object_at_height("SHIP", "Russians", 15, 10, 0, 0, &rules)
        .expect("ship");
    crate::sim::arena_fixture::discover(&mut sim, ship);
    let frame = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .install_cloak_record(sub, crate::sim::cloak_disguise::CloakRuntime::new(frame));
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Attack {
            attacker_id: sub,
            target_id: ship,
        },
        Some(&rules),
    ));
    (sim, rules, sub)
}

/// `CanFireAtTarget` selects its weapon at the live Gattling stage:
/// `What_Weapon_Should_I_Use` (H @ `0x6F3422`) returns `stage * 2` for a
/// surface target. The range gate of `CanAutoCloak` therefore has to read the
/// `DecloakToFire` of the stage's gun, not of stage 0's pair.
#[test]
fn phobos_range_gate_reads_the_gattling_stage_weapon() {
    for (phobos, stage, expects) in [
        (true, 0, true),
        (true, 1, false),
        (false, 0, false),
        (false, 1, false),
    ] {
        let (mut sim, rules, sub) = hunting_gattling_sub(phobos);
        sim.substrate.entities.set_gattling(
            sub,
            crate::sim::combat::gattling::GattlingState::from_fields(stage, 0, false),
        );
        let facts = stock_cloak_tick_facts(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.houses,
            Some(&sim.bombs),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            sub,
            &rules,
            None,
        )
        .expect("gattling submarine facts");
        assert_eq!(
            facts.can_auto_cloak, expects,
            "Phobos {phobos}, gattling stage {stage}"
        );
    }
}

#[test]
fn a_targeter_keeps_a_building_when_its_centre_is_sensed() {
    let rules = rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);
    let target = sim
        .spawn_object("GAPOWR", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("RANKED", "Russians", 17, 15, 0, &rules)
        .unwrap();
    assert!(crate::sim::combat::install_entity_attack_target_for_test(
        &mut sim.substrate.entities,
        tank,
        target
    ));
    let owner = sim.interner.get("Russians").unwrap();
    sim.fog.increment_sensor_at(owner, 10, 10);
    assert!(
        sensor_targeters_in_native_dispatch_order(&sim.substrate.entities, &sim.fog, target)
            .is_empty()
    );
    sim.fog.increment_sensor_at(owner, 11, 11);
    assert_eq!(
        sensor_targeters_in_native_dispatch_order(&sim.substrate.entities, &sim.fog, target),
        vec![tank]
    );
}
