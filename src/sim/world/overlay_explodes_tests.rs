//! Conditional retail Overlay explosions through the ordinary damage owners.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::{TargetKind, world_receiver};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::command_schedule::queue_command;
use crate::sim::world::sim_combat_commit::receive_own_health_c4;
use crate::sim::world::sim_construction::resolve_rule_animation_lists;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::techno_ai::selected_weapon_fire_error;
use crate::sim::world::voxel_anim_effects::voxel_type_damage;

fn scene() -> Option<(Simulation, RuleSet)> {
    // Ares 3.0 1002C8E0 (hook 0x48A2D9) keeps an Explodes overlay below
    // [General] OverlayExplodeThreshold (0); -1 keeps the stock outcomes.
    scene_with(if crate::rules::ares_switch::ares_way() {
        "[General]\nOverlayExplodeThreshold=-1\n"
    } else {
        ""
    })
}

fn scene_with(patch: &str) -> Option<(Simulation, RuleSet)> {
    let battle = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &IniFile::from_str(&format!(
            "[TROCK05]\nExplodes=yes\n[Animations]\n999=FIRE3\n{patch}"
        )),
    )?;
    let mut rules = battle.rules;
    let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, ".tem", "TEMPERATE");
    rules.bind_effect_assets(&assets, ".tem", "TEMPERATE");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    resolve_rule_animation_lists(
        &mut sim.interner,
        &mut sim.bridge_explosions,
        &mut sim.metallic_debris,
        &rules,
    );
    *sim.overlay_grid_mut_for_test() = Some(OverlayGrid::new(32, 32));
    Some((sim, rules))
}

fn rock(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16)) -> u8 {
    let registry = rules.overlay_registry();
    let overlay = registry.id_for_name("TROCK05").unwrap();
    sim.with_object_placement_scope(|sim| {
        sim.mark_overlay_for_test(rules, registry, cell, overlay)
    });
    assert_eq!(
        sim.overlay_grid().unwrap().cell(cell.0, cell.1).overlay_id,
        Some(overlay)
    );
    overlay
}

#[test]
#[ignore = "slow; CI runs it"]
fn queued_retail_mtnk_ground_attack_reaches_exploding_rock() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::projectile::ProjectileTarget;

    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let registry = rules.overlay_registry();
    for cell in [(14, 13), (12, 12)] {
        assert!(crate::map::playfield::size_diamond_contains(
            sim.playfield_bounds().unwrap().base,
            sim.playfield_size_height().unwrap(),
            cell,
        ));
    }
    let tank = sim
        .spawn_object_with_overlay_registry("MTNK", "Americans", 14, 13, 0, &rules, registry)
        .unwrap();
    sim.spawn_object_with_overlay_registry("TRUCKA", "Russians", 26, 26, 0, &rules, registry)
        .unwrap();
    let overlay = rock(&mut sim, &rules, (12, 12));
    assert!(!registry.flags(overlay).unwrap().legal_target);
    let owner = sim.entities().get(tank).unwrap().owner();
    sim.session.set_current_house_for_test(Some(owner));
    // Forced Cell orders bypass Overlay.LegalTarget (Techno700926/7009B0).
    // Ordinary Unit736E3A -> GetFireError740FD0 must still admit real FireAt.
    queue_command(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        CommandEnvelope::new(
            owner,
            1,
            Command::ForceAttackCell {
                attacker_id: tank,
                target_rx: 12,
                target_ry: 12,
            },
        ),
    );
    let (mut commanded, mut fired, mut bullet) = (false, false, false);
    for _ in 0..120 {
        let tick = sim.advance_tick(&[], Some(&rules), None, Some(registry), 22);
        assert!(tick.frame_committed);
        commanded |= tick.executed_commands != 0;
        fired |= sim
            .fire_events()
            .iter()
            .any(|event| event.attacker_id == tank);
        bullet |= sim.projectiles().iter().any(|(_, projectile)| {
            projectile.source_id() == tank
                && projectile.target() == ProjectileTarget::Cell { rx: 12, ry: 12 }
                && projectile.in_logic_vector()
        });
        if sim
            .overlay_grid()
            .unwrap()
            .cell(12, 12)
            .overlay_id
            .is_none()
        {
            break;
        }
    }
    assert!(
        commanded,
        "ordinary command admission executed the ground order"
    );
    assert!(
        fired,
        "MTNK must fire; error={:?}, target={:?}, turret={:?}, latch={:?}",
        selected_weapon_fire_error(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            tank,
            TargetKind::Cell(12, 12),
            true,
        ),
        sim.entities().get(tank).unwrap().attack_target.target(),
        sim.entities().get(tank).unwrap().barrel_facing,
        sim.entities().get(tank).unwrap().turret_rotation_latch,
    );
    assert!(
        bullet,
        "ordinary 105mm fire must create a live Cannon projectile"
    );
    assert_eq!(
        sim.overlay_grid().unwrap().cell(12, 12).overlay_id,
        None,
        "the real projectile impact reaches the Overlay.Explodes tail"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_exploding_overlay_clears_only_identity_and_recurses_with_the_original_house() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let cell = (12, 12);
    let target = sim
        .spawn_object_with_overlay_registry(
            "E1",
            "Russians",
            cell.0,
            cell.1,
            0,
            &rules,
            rules.overlay_registry(),
        )
        .unwrap();
    rock(&mut sim, &rules, cell);
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .write_cell_data(cell.0, cell.1, 7);
    assert_eq!(rules.combat_damage.ammo_crate_damage, 200);
    let house = sim.interner.intern("Americans");
    let warhead_ref = sim.interner.intern("SA");
    let warhead = rules.warhead("SA").unwrap();
    assert!(
        !warhead.wall,
        "the bridge-only guard must not suppress the tail"
    );
    // Stock Super has CellSpread=0. Infantry placement481180 chooses a
    // subcell: AreaDamage4898A7/489A91 requires its exact Location, not the
    // nominal cell center, to admit this ordinary receiver.
    let location = crate::sim::movement::ground_pose::object_location(
        sim.entities().get(target).unwrap(),
        sim.map.resolved_terrain.as_ref(),
    );
    let impact = ProjectileCoord::new(location.x, location.y, location.z);
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    world_receiver::apply_area_damage(
        &mut sim,
        &rules,
        Some(rules.overlay_registry()),
        impact,
        0,
        warhead,
        true,
        (0, Some(house), warhead_ref),
        &mut FrameEffects::default(),
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng,
        "damage zero returns before the suffix"
    );
    world_receiver::apply_area_damage(
        &mut sim,
        &rules,
        Some(rules.overlay_registry()),
        impact,
        -1,
        warhead,
        true,
        (0, Some(house), warhead_ref),
        &mut FrameEffects::default(),
    );
    let overlay = sim.overlay_grid().unwrap().cell(cell.0, cell.1);
    assert_eq!(
        overlay.overlay_id, None,
        "48A2F0 removes the Explodes overlay"
    );
    assert_eq!(overlay.overlay_data, 7, "48A2F0 preserves the data byte");
    assert_eq!(
        sim.entities().get(target).unwrap().health.current(),
        0,
        "the recursive C4 actually kills the ordinary receiver"
    );
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .seldom
            .kill_record
            .killer(),
        Some(house)
    );
    assert!(
        sim.anims()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "EXPLOLRG")
    );
    assert!(
        sim.voxel_anims().len() <= 1,
        "first successful debris trial exits the list"
    );
    assert!(sim.path_grid().unwrap().is_walkable(cell.0, cell.1));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_barrel_death_checks_cardinal_overlay_before_arming_its_death_fuse() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let cell = (12, 12);
    let neighbor = (13, 12);
    let barrel = sim
        .spawn_object_with_overlay_registry(
            "CAMISC02",
            "Russians",
            cell.0,
            cell.1,
            0,
            &rules,
            rules.overlay_registry(),
        )
        .unwrap();
    let overlay = rock(&mut sim, &rules, neighbor);
    // Coord49F550 keeps the barrel's height above ground on the raised
    // neighbor: Z 0 - ground 0 + ground at level 2 (208).
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    let index = terrain.index(neighbor.0, neighbor.1).unwrap();
    terrain.cells_mut_for_test()[index].level = 2;
    assert!(rules.object("CAMISC02").unwrap().explodes);
    assert!(
        rules
            .anim_type_art_read_states()
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("FIRE3"))
    );
    receive_own_health_c4(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &mut sim.interner,
        barrel,
        &rules,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert_eq!(
        sim.overlay_grid()
            .unwrap()
            .cell(neighbor.0, neighbor.1)
            .overlay_id,
        Some(overlay)
    );
    let fires: Vec<_> = sim
        .anims()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "FIRE3")
        .collect();
    assert_eq!(
        fires.len(),
        1,
        "DestructionEffects441A31 checks the neighboring overlay"
    );
    let fire = fires[0].1;
    assert_eq!(
        fire.world_coord(),
        crate::sim::anim_class::AnimWorldCoord {
            x: 13 * 256 + 128,
            y: 12 * 256 + 128,
            z: 208
        }
    );
    assert_eq!(fire.draw_flags(), 0x600);
    assert_eq!(fire.z_adjust(), 0);
    assert!(fire.in_logic_vector());
}

#[test]
fn a_tire_bouncing_onto_an_ammo_crate_hits_without_a_warhead() {
    let Some(battle) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("SOV02SMD.MAP")
    else {
        return;
    };
    let rules = battle.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    resolve_rule_animation_lists(
        &mut sim.interner,
        &mut sim.bridge_explosions,
        &mut sim.metallic_debris,
        &rules,
    );
    let ammo = sim
        .spawn_object_with_overlay_registry(
            "AMMOCRAT",
            "Americans",
            11,
            10,
            0,
            &rules,
            rules.overlay_registry(),
        )
        .unwrap();
    let neighbour = sim
        .spawn_object_with_overlay_registry(
            "MTNK",
            "Russians",
            12,
            10,
            0,
            &rules,
            rules.overlay_registry(),
        )
        .unwrap();
    let health = sim.entities().get(neighbour).unwrap().health.current();
    let tire = rules.voxel_anim_type_id_by_name("TIRE").unwrap();
    assert!(rules.voxel_anim_type(tire).warhead.is_none());
    *sim.scenario_rng = crate::sim::rng::SimRng::new(2906);
    // Native constructor 7494EE..749824 launches at (6, 0, 32).
    // On visit 45 its 74A8A9 contact reaches the neighbouring crate's exact XY.
    emit_debris_voxel(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.map.resolved_terrain,
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        tire,
        rules.voxel_anim_type(tire),
        None,
        glam::IVec3::new(2688, 2688, 0),
        true,
        &mut Vec::new(),
        &rules,
    )
    .unwrap();
    let piece = sim.voxel_anims().ids()[0];
    for _ in 0..44 {
        sim.visit_voxel_anim(piece, &rules, &mut FrameEffects::default())
            .unwrap();
    }
    assert_eq!(sim.entities().get(ammo).unwrap().health.current(), 1);
    sim.visit_voxel_anim(piece, &rules, &mut FrameEffects::default())
        .unwrap();
    // Ares' 74A884 hook skips a zero-damage contact altogether.
    let remaining = sim
        .entities()
        .get(ammo)
        .map_or(0, |object| object.health.current());
    assert_eq!(remaining, i32::from(rules.ares()));
    let after_blast = sim
        .entities()
        .get(neighbour)
        .map_or(0, |object| object.health.current());
    assert_eq!(
        after_blast < health,
        !rules.ares(),
        "the crate's BarrelExplosion"
    );
    assert_eq!(
        voxel_type_damage(&sim.voxel_type_damage, tire, &rules),
        i32::from(!rules.ares())
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_voxel_contact_cap_survives_snapshot_and_piece_retirement() {
    use crate::sim::snapshot::GameSnapshot;
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    // Match Runtime's native per-Type initialization before a save. The arena
    // starts with no ore classes; native map restore rebuilds all registered
    // classes even on this empty overlay grid (runtime1123 / snapshot2204).
    let (width, height) =
        map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height()).unwrap();
    sim.ore_growth_state.reset_native_tiberium_classes_for_rect(
        (width as u16, height as u16),
        rules.tiberium_types.len(),
        sim.session.binary_frame(),
    );
    let type_id = rules.voxel_anim_type_id_by_name("GASTANK").unwrap();
    let kind = rules.voxel_anim_type(type_id);
    assert_eq!(kind.damage, 20);
    assert_eq!(kind.warhead.as_deref(), Some("TankOGas"));
    let victim = sim
        .spawn_object_with_overlay_registry(
            "E1",
            "Russians",
            12,
            12,
            0,
            &rules,
            rules.overlay_registry(),
        )
        .unwrap();
    sim.substrate
        .entities
        .get_mut(victim)
        .unwrap()
        .health
        .set(3);
    let coord = crate::sim::movement::ground_pose::object_location(
        sim.entities().get(victim).unwrap(),
        sim.resolved_terrain(),
    );
    let position = glam::IVec3::new(coord.x, coord.y, coord.z);
    emit_debris_voxel(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.map.resolved_terrain,
        sim.map.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        type_id,
        kind,
        None,
        position,
        true,
        &mut Vec::new(),
        &rules,
    )
    .unwrap();
    let piece = sim.voxel_anims().ids()[0];
    let warhead = sim.interner.intern("TankOGas");
    // Voxel74A884..929's shared contact walk and concrete Object receiver.
    // Object5F54A4 caps the *shared Type.Damage packet* to current Health.
    sim.apply_bounce_contact_damage(
        position,
        kind.damage_radius,
        BounceContactDamage::VoxelType(type_id),
        Some(warhead),
        &rules,
        &mut FrameEffects::default(),
    );
    assert_eq!(sim.entities().get(victim).unwrap().health.current(), 0);
    assert_eq!(
        voxel_type_damage(&sim.voxel_type_damage, type_id, &rules),
        3
    );
    sim.uninit_with_context(piece, UninitContext::new(&rules));
    sim.process_pending_delete_with(
        &rules,
        &mut FrameEffects::default(),
        1,
        sim.session().started(),
    );
    assert!(sim.voxel_anims().is_empty());
    // Isolated snapshot continuation: the native full-load RNG reset remains
    // separate; restore the supplied pre-save cursor for this equality check.
    let rng = (*sim.scenario_rng).clone();
    let expected_hash = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "shared Voxel damage", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    *restored.scenario_rng = rng;
    restored.restore_after_snapshot_load().unwrap();
    rebuild_caches_after_load(
        &mut restored.interner,
        &restored.terrain_objects,
        &mut restored.map.resolved_terrain,
        &restored.map.shared_cell_dummy,
        &mut restored.bridge_explosions,
        &mut restored.metallic_debris,
        &mut restored.terrain_speed_config,
        sim.resolved_terrain().unwrap().clone(),
        (*sim.terrain_speed_config).clone(),
        &rules,
    );
    resolve_type_handles(&mut restored.interner, &mut restored.rule_handles, &rules);
    restored
        .restore_map_authority_after_snapshot_load(&rules, rules.overlay_registry(), None)
        .unwrap();
    assert!(restored.voxel_anims().is_empty());
    assert_eq!(
        voxel_type_damage(&restored.voxel_type_damage, type_id, &rules),
        3
    );
    assert_eq!(
        restored.state_hash(),
        expected_hash,
        "source owners={:?}; restored owners={:?}",
        sim.hash_owner_diagnostics_for_test(),
        restored.hash_owner_diagnostics_for_test()
    );
    // No piece owns this mutable value: process retirement transfers it by
    // exact family name even after every piece has physically left storage.
    assert_eq!(
        restored.retire_voxel_type_damage(),
        vec![("GASTANK".to_owned(), 3)]
    );
    assert_eq!(
        voxel_type_damage(&restored.voxel_type_damage, type_id, &rules),
        20
    );
    assert_ne!(restored.state_hash(), expected_hash);
}

/// Ares 3.0 1002C8E0 (hook 0x48A2D9): an Explodes overlay blows up only from
/// `damage >= [General] OverlayExplodeThreshold`.
#[test]
#[ignore = "slow; CI runs it"]
fn ares_overlay_explode_threshold_gates_the_explodes_tail() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((mut sim, rules)) = scene_with("[General]\nOverlayExplodeThreshold=50\n") else {
        return;
    };
    let cell = (12, 12);
    rock(&mut sim, &rules, cell);
    let house = sim.interner.intern("Americans");
    let warhead_ref = sim.interner.intern("SA");
    let warhead = rules.warhead("SA").unwrap();
    let impact = ProjectileCoord::new(12 * 256 + 128, 12 * 256 + 128, 0);
    for (damage, survives) in [(49, true), (50, false)] {
        world_receiver::apply_area_damage(
            &mut sim,
            &rules,
            Some(rules.overlay_registry()),
            impact,
            damage,
            warhead,
            true,
            (0, Some(house), warhead_ref),
            &mut FrameEffects::default(),
        );
        assert_eq!(
            sim.overlay_grid()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id
                .is_some(),
            survives,
            "damage {damage}"
        );
    }
}
