//! Production command regressions for native CellClass membership authority.
use super::SuperWeaponInstance;
use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::components::DriveCoord;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::overlay_cell_mut_for_test;
use crate::sim::{command::Command, house_state::HouseState, production, world::Simulation};

fn fixture() -> (Simulation, RuleSet) {
    fixture_with_extra("")
}

fn fixture_with_extra(extra: &str) -> (Simulation, RuleSet) {
    fixture_with_art(extra, Some(&terminal_art(3, 3)))
}

fn terminal_art(die1_count: i32, die2_count: i32) -> IniFile {
    // Authored counts go through the same ART reader as the physical GI
    // records. The native action table, not a sprite-only delay, owns time.
    let mut art = IniFile::from_str(
        &crate::rules::retail_ini_fixture::GI_ART_EXCERPT
            .replace("Die1=134,15,0", &format!("Die1=134,{die1_count},0"))
            .replace("Die2=149,15,0", &format!("Die2=149,{die2_count},0")),
    );
    art.merge(&IniFile::from_str("[BIG]\nFoundation=3x1\n"));
    art
}

fn fixture_with_art(extra: &str, art: Option<&IniFile>) -> (Simulation, RuleSet) {
    let base = "[Countries]\n0=Americans\n\
         [InfantryTypes]\n0=E1\n1=BRUTE\n2=BOOM\n[VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n[BuildingTypes]\n0=GAPILE\n1=BIG\n\
         [SuperWeaponTypes]\n0=IC\n1=GM\n\
         [IC]\nType=IronCurtain\nRechargeTime=1\n\
         [GM]\nType=GeneticConverter\nRechargeTime=1\n\
         [General]\nMutateExplosion=no\n\
         [CombatDamage]\nC4Warhead=Super\nIronCurtainDuration=750\n[SpecialWeapons]\nMutateWarhead=Mutate\n\
         [Warheads]\n0=Super\n1=Mutate\n2=DeathWH\n\
         [Super]\nInfDeath=2\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Mutate]\nInfDeath=9\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BOOM]\nImage=GI\nStrength=100\nSpeed=4\nExplodes=yes\nDeathWeapon=DeathBoom\n\
         [DeathBoom]\nDamage=400\nWarhead=DeathWH\n\
         [DeathWH]\nCellSpread=1\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BIG]\nStrength=1000\nFoundation=3x1\n\
         [E1]\nImage=GI\nStrength=100\nSpeed=4\nCost=200\nTechLevel=1\nOwner=Americans\n\
         [BRUTE]\nImage=GI\nStrength=200\nSpeed=4\n\
         [MTNK]\nStrength=300\nSpeed=6\n\
         [GAPILE]\nStrength=1000\nFoundation=1x1\nFactory=InfantryType\nOwner=Americans\n";
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(base);
    ini.merge(&IniFile::from_str(extra));
    let mut rules = if let Some(art) = art {
        RuleSet::from_ini_with_fixed_art_for_test(&ini, art).unwrap()
    } else {
        RuleSet::from_ini(&ini).unwrap()
    };
    if let Some(art) = art {
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(art));
        assert_eq!(
            rules
                .animation_sequence("E1")
                .unwrap()
                .infantry_action(0)
                .unwrap()
                .frames_per_facing,
            1,
            "the production catalog must resolve GISequence"
        );
    }
    assert!(!rules.general.mutate_explosion);
    assert_eq!(rules.general.mutate_warhead, "Mutate");
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 50_000, 10));
    sim.session.game_options_mut_for_test().super_weapons = true;
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(16, 16, |x, y| {
        test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.spawn_object_at_height("GAPILE", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    (sim, rules)
}

fn launch_command(sim: &mut Simulation, rules: &RuleSet, name: &str, rx: u16, ry: u16) {
    let owner = sim.interner.intern("Americans");
    let sw_type_id = sim.interner.intern(name);
    // Charged on a running timer: ClickFire refuses a stopped one.
    let mut instance = SuperWeaponInstance::new(sw_type_id, owner, 0);
    instance.is_active = true;
    instance.charge_start_tick = (sim.session.binary_frame()) as i32;
    instance.charge_duration = 1;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type_id, instance);
    // ClickFire admits the Super and calls Launch; the cases' own effects
    // are each caller's to check.
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx: rx,
                target_ry: ry,
            },
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ))
        .is_ok()
    );
    assert!(
        !sim.super_weapons[&owner][&sw_type_id].is_ready,
        "actual command consumes readiness"
    );
}

fn held_infantry_survives_launch(name: &str) {
    let (mut sim, rules) = fixture();
    let owner = sim.interner.intern("Americans");
    assert!(
        production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let held = sim
        .production
        .factories()
        .view(owner, production::ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();
    let twin = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    // Supplied unmarked Cell0,0 pose, independent of the fresh constructor.
    sim.substrate
        .entities
        .get_mut(twin)
        .unwrap()
        .position
        .put_location(DriveCoord {
            x: 128,
            y: 128,
            z: 0,
        });
    let marked = sim
        .spawn_object_at_height("E1", "Americans", 1, 1, 0, 0, &rules)
        .unwrap();
    assert!(
        sim.substrate
            .entities
            .status(marked)
            .unwrap()
            .cell_marked()
    );
    assert!(sim.substrate.entities.in_limbo(held));
    assert!(!sim.substrate.occupancy.contains_entity(0, 0, held));
    assert!(!sim.substrate.occupancy.contains_entity(0, 0, twin));
    assert!(
        sim.substrate
            .occupancy
            .get(1, 1)
            .unwrap()
            .iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
            .any(|member| member.entity_id == marked)
    );
    let before_factory = sim
        .production
        .factories()
        .iter_insertion_ordered()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    launch_command(&mut sim, &rules, name, 0, 0);
    for id in [held, twin] {
        let (object, core) = sim
            .substrate
            .entities
            .get_with_core(id)
            .expect("unmarked object retained");
        let status = core.status();
        assert_eq!(
            core.health().current(),
            100,
            "{name} must use marked cell membership: {id}"
        );
        assert!(!status.is_dying());
        assert!(
            status.in_limbo()
                && !status.cell_marked()
                && !object.seldom.in_logic_vector.is_member()
        );
    }
    assert!(
        sim.substrate
            .entities
            .health(marked)
            .is_none_or(|health| health.current() == 0),
        "marked control receives the launch"
    );
    assert_eq!(
        sim.production
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>(),
        before_factory
    );
    production::validate_restored_factory_state(
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.substrate.spawn_managers,
        &sim.interner,
        &sim.production,
        &rules,
    )
    .unwrap();
}

#[cfg(tests_sim_superweapon)]
#[test]
fn iron_curtain_command_does_not_damage_factory_held_or_unmarked_infantry() {
    held_infantry_survives_launch("IC");
}

#[cfg(tests_sim_superweapon)]
#[test]
fn genetic_converter_per_cell_retires_animated_victim_through_production_frames() {
    animated_mutation_victim_retires(false);
}

#[cfg(tests_sim_superweapon)]
#[test]
fn genetic_converter_explosion_retires_animated_victim_through_production_frames() {
    animated_mutation_victim_retires(true);
}

fn animated_mutation_victim_retires(explosion: bool) {
    let (mut sim, mut rules) = fixture_with_extra(
        "[Warheads]\n3=MutationAoE\n[SpecialWeapons]\nMutateExplosionWarhead=MutationAoE\n\
         [MutationAoE]\nCellSpread=1\nPercentAtMax=1\nInfDeath=9\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    rules.general.mutate_explosion = explosion;
    let victim = sim
        .spawn_object_at_height("E1", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    let (object, object_status) = sim.substrate.entities.get_with_status(victim).unwrap();
    assert_eq!(
        sim.substrate.entities.infantry_sprite_pose(victim),
        Some((-1, 0))
    );
    assert!(
        sim.substrate
            .entities
            .hot_of(victim)
            .unwrap()
            .animation()
            .is_none(),
        "Doing owns the Infantry pose",
    );
    assert!(object_status.cell_marked() && object.seldom.in_logic_vector.is_member());
    launch_command(&mut sim, &rules, "GM", 5, 5);
    // InfDeath 9's admitted arm UnInits the victim inside its receiver
    // (`0x005185F1`); no death sequence keeps a corpse.
    assert!(!sim.substrate.entities.is_object_alive(victim));
    assert!(!sim.substrate.occupancy.contains_entity(5, 5, victim));
    assert!(!sim.live_object_order_snapshot().contains(&victim));
    sim.advance_tick(&[], Some(&rules), None, None, 100);
    assert!(sim.substrate.entities.get(victim).is_none());
}

#[cfg(tests_sim_superweapon)]
#[test]
fn infantry_effect_only_cleanup_follows_recursive_deaths() {
    use crate::sim::world::LifecycleTestEvent;
    // InfDeath3's external-effect receiver UnInits inline. Missing sprite
    // data is not a native substitute for selecting that death recipe.
    let (mut sim, rules) =
        fixture_with_extra("[Super]\nInfDeath=3\n[DeathWH]\nCellSpread=2\nInfDeath=3\n");
    let parent = sim
        .spawn_object_at_height("BOOM", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    let child = sim
        .spawn_object_at_height("E1", "Americans", 7, 5, 0, 0, &rules)
        .unwrap();
    launch_command(&mut sim, &rules, "IC", 5, 5);
    let uninit_order: Vec<_> = sim
        .lifecycle_test_events_for_test()
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::UninitClassPre { stable_id }
                if [parent, child].contains(stable_id) =>
            {
                Some(*stable_id)
            }
            _ => None,
        })
        .collect();
    // Infantry517FA0 resumes its concrete cleanup only after the shared
    // Techno701900 receiver's recursive DeathWeapon has completed.
    assert_eq!(uninit_order, [child, parent]);
    for id in [parent, child] {
        let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
        assert!(status.in_limbo() && !entity.seldom.in_logic_vector.is_member());
    }
    sim.advance_tick(&[], Some(&rules), None, None, 100);
    assert!(!sim.substrate.entities.contains(parent));
    assert!(!sim.substrate.entities.contains(child));
}

#[cfg(tests_sim_superweapon)]
#[test]
fn retained_zero_count_death_retires_at_the_native_boundary() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_death_completion.json",
    ))
    .unwrap();
    let native = rows
        .iter()
        .find(|row| {
            row["input"]["doing"] == 11 && row["input"]["stage"] == 0 && row["input"]["count"] == 0
        })
        .unwrap();
    assert!(
        native["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["call"] == "uninit"),
        "original520AE0 completes an already-retained Die1 at count0"
    );
    let art = terminal_art(0, 3);
    let (mut sim, rules) = fixture_with_art("[Super]\nInfDeath=1\n", Some(&art));
    let victim = sim
        .spawn_object_at_height("E1", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    // The original corpus supplies this retained Doing/Stage. This is not
    // a claim that Do_Action can admit a zero-count death from Ready.
    let (object, stage) = sim.substrate.entities.get_mut_with_stage(victim).unwrap();
    object.mission_leaf.set_infantry_doing_verified(11).unwrap();
    stage.set_value(0);
    launch_command(&mut sim, &rules, "IC", 5, 5);
    assert_eq!(
        sim.substrate.entities.infantry_sprite_pose(victim),
        Some((11, 0))
    );
    sim.advance_tick(&[], Some(&rules), None, None, 100);
    assert!(!sim.substrate.entities.contains(victim));
    assert!(!sim.substrate.occupancy.contains_entity(5, 5, victim));
    assert!(!sim.live_object_order_snapshot().contains(&victim));
}

#[cfg(tests_sim_superweapon)]
#[test]
fn iron_curtain_command_selects_deck_members_and_overlapping_foundation() {
    use crate::sim::movement::locomotor::MovementLayer;
    let (mut sim, rules) = fixture();
    let ground = sim
        .spawn_object_at_height("MTNK", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    {
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(5, 5)
            .unwrap();
        cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_deck_level = 4;
    }
    let deck = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            5,
            5,
            0,
            4,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let (actor, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(deck)
            .unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 416,
        });
        actor.position.set_z_for_test(4);
        status.set_on_bridge_for_test(true);
    }
    sim.reveal(deck);
    let big = sim
        .spawn_object_at_height("BIG", "Americans", 2, 4, 0, 0, &rules)
        .unwrap();
    let outside = sim
        .spawn_object_at_height("MTNK", "Americans", 7, 7, 0, 0, &rules)
        .unwrap();
    let twin = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            4,
            4,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    sim.substrate
        .entities
        .get_mut(twin)
        .unwrap()
        .position
        .put_location(DriveCoord {
            x: 1152,
            y: 1152,
            z: 0,
        });
    assert!(
        sim.substrate
            .occupancy
            .get(5, 5)
            .unwrap()
            .iter_layer(MovementLayer::Bridge)
            .any(|member| member.entity_id == deck)
    );
    assert!(sim.substrate.occupancy.contains_entity(4, 4, big));
    assert_eq!(sim.substrate.entities.get(big).unwrap().position.rx(), 2);
    launch_command(&mut sim, &rules, "IC", 5, 5);
    for id in [deck, big] {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .invulnerability()
                .is_some(),
            "selected member {id}"
        );
    }
    for id in [ground, outside, twin] {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .invulnerability()
                .is_none(),
            "excluded member {id}"
        );
    }
}

#[cfg(tests_sim_superweapon)]
#[test]
fn iron_curtain_command_observes_native_deck_order_after_nested_bridge_drop_in() {
    use crate::sim::bridge_state::BridgeRuntimeState;
    use crate::sim::movement::locomotor::MovementLayer;
    let (mut sim, rules) = fixture_with_extra("[DeathWH]\nWall=yes\n[DeathBoom]\nDamage=2000\n");
    assert!(rules.warhead("DeathWH").unwrap().wall);
    // The selected damaged anchor takes one hit to collapse. Seed the existing
    // runtime map/record boundary with native NS/dir0 Mark and overlay24;
    // launch, nested death and fallout are real. The former overlay0 was not
    // admitted by native587180's structural body branch.
    let span = [(5, 5), (5, 4), (5, 3), (5, 2), (5, 6)];
    // The ground is raised before the Mark: the stamp is what records the
    // span's deck, and a level written afterwards would leave that deck four
    // levels above the old ground.
    for &(x, y) in &span {
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .unwrap()
            .level = 3;
    }
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .apply_runtime_bridge_mark_stamp(
            crate::map::bridge_facts::BridgeFlagStamp::new((5, 5), 0, true),
            crate::map::bridge_facts::BridgeStampFamily::Nesw,
        );
    for &(x, y) in &span {
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .unwrap();
        // Ground level 3 puts the deck at level 7 (Z 728), inside the
        // dispatcher's height window, so the death exercises its actual
        // collapse/DropIn path.
        cell.level = 3;
        cell.has_bridge_deck = cell.bridge_facts.has_structural_bridge();
        cell.bridge_walkable = cell.has_bridge_deck;
        cell.bridge_deck_level = if cell.has_bridge_deck { 7 } else { 3 };
    }
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(5, 5)
        .unwrap()
        .bridge_facts
        .raw_flags |= 0x2000;
    let anchor = overlay_cell_mut_for_test(
        sim.map.resolved_terrain.as_ref(),
        &mut sim.map.overlay_grid,
        5,
        5,
    );
    anchor.overlay_id = Some(24);
    anchor.overlay_data = 6;
    let state = BridgeRuntimeState::from_resolved_terrain(
        sim.map.resolved_terrain.as_ref().unwrap(),
        true,
        1,
    );
    sim.map.bridge_state = Some(state);
    // Older deck recipient is visited only after the newer Infantry's callback.
    let tank = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            5,
            5,
            0,
            7,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let (actor, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(tank)
            .unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 728,
        });
        actor.position.set_z_for_test(7);
        status.set_on_bridge_for_test(true);
    }
    sim.reveal(tank);
    // Keep it alive through the nested DeathWeapon without setting IC first.
    sim.substrate
        .entities
        .health_mut_for_test(tank)
        .unwrap()
        .set_for_test(10_000);
    let boomer = sim
        .construct_object_limbo_at_height(
            "BOOM",
            "Americans",
            5,
            5,
            0,
            7,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let (actor, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(boomer)
            .unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 728,
        });
        actor.position.set_z_for_test(7);
        status.set_on_bridge_for_test(true);
    }
    sim.reveal(boomer);
    assert_eq!(
        sim.substrate
            .occupancy
            .get(5, 5)
            .unwrap()
            .snapshot_layer(MovementLayer::Bridge),
        vec![boomer, tank]
    );
    let unmarked = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            5,
            5,
            0,
            7,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let (actor, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(unmarked)
            .unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 728,
        });
        actor.position.set_z_for_test(7);
        status.set_on_bridge_for_test(true);
    }
    launch_command(&mut sim, &rules, "IC", 5, 5);
    let current_core = sim.substrate.entities.core_of(boomer).unwrap();
    assert!(
        current_core.health().current() == 0 && !current_core.status().on_bridge(),
        "nested fallout relayers the retained current receiver"
    );
    let (recipient, recipient_core) = sim.substrate.entities.get_with_core(tank).unwrap();
    assert!(!recipient_core.status().on_bridge() && recipient_core.health().current() > 0);
    assert!(
        recipient.invulnerability().is_none(),
        "native deck traversal prepends tank after boomer; current boomer then has no successor"
    );
    let ground = sim
        .substrate
        .occupancy
        .get(5, 5)
        .unwrap()
        .snapshot_layer(MovementLayer::Ground);
    assert_eq!(ground, vec![tank, boomer]);
    let (twin, twin_status) = sim.substrate.entities.get_with_status(unmarked).unwrap();
    assert!(twin_status.on_bridge() && twin_status.in_limbo() && !twin_status.cell_marked());
    assert_eq!(
        twin.position.z(),
        7,
        "unmarked deck coordinate is not a DropIn recipient"
    );
    assert_eq!(
        sim.substrate
            .occupancy
            .get(5, 5)
            .unwrap()
            .snapshot_layer(MovementLayer::Bridge),
        Vec::<u64>::new()
    );
}

// Wide native diamond used by the existing production admission fixtures;
// explicitly supplies the mandatory mode-one bounds, including edge-cell tests.
pub(super) fn test_playfield_bounds() -> crate::sim::cell_rect::PlayfieldBounds {
    crate::sim::cell_rect::PlayfieldBounds {
        base: 0,
        off_fc: -100,
        off_100: -100,
        off_104: 200,
        off_108: 200,
    }
}

pub(super) fn test_terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..SpeedCostProfile::default()
        },
        base_speed_costs: SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..SpeedCostProfile::default()
        },
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}
