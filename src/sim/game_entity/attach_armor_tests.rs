//! Ground warhead armor effects through real Bullet damage and crate/restore owners.
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::attach_effect::receiver::limbo_ares_attach_effects;
use crate::sim::game_entity::attach_effect::receiver::validate_attached_stats_after_restore;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::{components::DriveCoord, projectile::ProjectileCoord, world::Simulation};
use crate::util::native_x87::NativeF64Bits;

fn scene() -> (Simulation, RuleSet, u64, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=EMITTER\n1=VICTIM\n[Warheads]\n0=AE\n1=STACK\n2=HIT\n\
         [EMITTER]\nStrength=1000\nArmor=heavy\nPrimary=PULSE\nSecondary=GUN\n\
         [VICTIM]\nStrength=1000\nArmor=heavy\nSpeed=4\n\
         [PULSE]\nDamage=0\nROF=1\nRange=10\nSpeed=100\nProjectile=INVIS\nWarhead=AE\n\
         [GUN]\nDamage=96\nROF=1\nRange=10\nSpeed=100\nProjectile=INVIS\nWarhead=HIT\n\
         [INVIS]\nInviso=yes\nAG=yes\n\
         [AE]\nCellSpread=.7\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         AttachEffect.Duration=4\nAttachEffect.ArmorMultiplier=2\nAttachEffect.DiscardOnEntry=yes\n\
         [STACK]\nCellSpread=.7\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         AttachEffect.Duration=2\nAttachEffect.ArmorMultiplier=.5\nAttachEffect.Cumulative=yes\n\
         [HIT]\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    let emitter = sim
        .spawn_object("EMITTER", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("VICTIM", "Russians", 10, 10, 0, &rules)
        .unwrap();
    sim.resolve_type_handles(&rules);
    (sim, rules, emitter, victim)
}

fn hit(sim: &mut Simulation, rules: &RuleSet, emitter: u64, victim: u64, wh: &str) {
    let p = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(victim).unwrap().position,
    );
    sim.apply_ares_attach_effect_detonation(
        ProjectileCoord::new(p.x, p.y, p.z),
        Some(sim.entities().get(emitter).unwrap().owner()),
        rules.warhead(wh).unwrap(),
        rules,
    );
}

fn armor(sim: &Simulation, victim: u64) -> f64 {
    f64::from_bits(
        sim.entities()
            .get(victim)
            .unwrap()
            .armor_multiplier()
            .bits(),
    )
}

fn armor_crate(sim: &mut Simulation, rules: &RuleSet, victim: u64) -> bool {
    armor_crate_up_to(sim, rules, victim, None)
}

fn armor_crate_up_to(
    sim: &mut Simulation,
    rules: &RuleSet,
    victim: u64,
    limit: Option<u16>,
) -> bool {
    let p = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(victim).unwrap().position,
    );
    !crate::sim::crates::apply_multiplier_crate(
        &mut sim.substrate,
        rules,
        &sim.interner,
        DriveCoord {
            x: p.x,
            y: p.y,
            z: p.z,
        },
        1,
        NativeF64Bits::from_bits(1.5_f64.to_bits()),
        crate::sim::crates::Multiplier::Armor,
        limit,
    )
    .is_empty()
}

/// VERA's Upgrade Crate Limit: each Armor crate up to the limit adds the
/// first one's bonus (1 + n * 0.5 at magnitude 1.5) and counts; gamemd's
/// own arm (`None`) takes one and leaves the count alone.
#[test]
fn armor_crates_stack_up_to_the_upgrade_crate_limit() {
    let (mut sim, rules, _, victim) = scene();
    assert!(armor_crate_up_to(&mut sim, &rules, victim, Some(2)));
    assert!(armor_crate_up_to(&mut sim, &rules, victim, Some(2)));
    assert!(!armor_crate_up_to(&mut sim, &rules, victim, Some(2)));
    assert_eq!(armor(&sim, victim), 2.0);
    let levels = |sim: &Simulation, victim: u64| {
        sim.entities()
            .get(victim)
            .unwrap()
            .seldom
            .crate_multipliers
            .level(crate::sim::crates::UpgradeKind::Armor)
    };
    assert_eq!(levels(&sim, victim), 2);
    let (mut sim, rules, _, victim) = scene();
    assert!(armor_crate(&mut sim, &rules, victim));
    assert!(!armor_crate(&mut sim, &rules, victim));
    assert_eq!(armor(&sim, victim), 1.5);
    assert_eq!(levels(&sim, victim), 0);

    for extreme in [1e308_f64, f64::INFINITY] {
        let (mut sim, rules, _, victim) = scene();
        let p = crate::sim::movement::ground_pose::position_world_coord(
            &sim.entities().get(victim).unwrap().position,
        );
        let center = crate::sim::components::DriveCoord {
            x: p.x,
            y: p.y,
            z: p.z,
        };
        for _ in 0..3 {
            let changed = crate::sim::crates::apply_multiplier_crate(
                &mut sim.substrate,
                &rules,
                &sim.interner,
                center,
                1,
                NativeF64Bits::from_bits(extreme.to_bits()),
                crate::sim::crates::Multiplier::Armor,
                Some(4),
            );
            assert!(!changed.is_empty());
            assert!(armor(&sim, victim).is_finite());
        }
        assert_eq!(armor(&sim, victim), f64::MAX);
    }
}

#[test]
fn attached_armor_restore_checks_both_values_and_discard_recovers_the_crate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, emitter, victim) = scene();
    assert!(armor_crate(&mut sim, &rules, victim));
    hit(&mut sim, &rules, emitter, victim, "AE");
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "attached armor", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(armor(&loaded, victim), 3.0);
    validate_attached_stats_after_restore(
        &loaded.substrate.entities,
        &loaded.substrate.pending_delete,
        &loaded.interner,
        &rules,
    )
    .unwrap();
    let hash = loaded.state_hash();
    loaded
        .substrate
        .entities
        .get_mut(victim)
        .unwrap()
        .seldom
        .crate_multipliers
        .set_armor_multiplier_for_test(NativeF64Bits::ONE);
    loaded
        .substrate
        .entities
        .get_mut(victim)
        .unwrap()
        .set_attached_armor(NativeF64Bits::from_bits(3.0_f64.to_bits()));
    assert_eq!(
        armor(&loaded, victim),
        3.0,
        "only the baseline was corrupted"
    );
    assert_ne!(loaded.state_hash(), hash);
    assert!(
        validate_attached_stats_after_restore(
            &loaded.substrate.entities,
            &loaded.substrate.pending_delete,
            &loaded.interner,
            &rules
        )
        .is_err()
    );
    limbo_ares_attach_effects(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        victim,
        &rules,
    );
    assert_eq!(armor(&sim, victim), 1.5);
}
