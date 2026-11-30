//! Ares 3.0 AnimTypeExt (`ares-src/src/Ext/AnimType`) through AnimClass::AI.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::world::Simulation;

/// Three looping damage anims on a target: PULSE every frame, SLOW with
/// `Damage.Delay=3`, ZAPPER with `Weapon=ZAP`. `DropPodWeapon=` allocates
/// ZAP before the anims' ART bodies are read, so its Find-only read finds it.
fn scene() -> (Simulation, RuleSet) {
    let verses = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=100000\nArmor=light\n\
         [Animations]\n0=PULSE\n1=SLOW\n2=ZAPPER\n\
         [General]\nDropPodWeapon=ZAP\n\
         [ZAP]\nDamage=1\nWarhead=WZAP\n\
         [Warheads]\n0=WPULSE\n1=WSLOW\n2=WZAP\n3=WANIM\n\
         [WPULSE]\nCellSpread=.3\n{verses}[WSLOW]\nCellSpread=.3\n{verses}\
         [WZAP]\nCellSpread=.3\n{verses}[WANIM]\nCellSpread=.3\n{verses}"
    ));
    let art = IniFile::from_str(
        "[PULSE]\nRate=900\nEnd=40\nDamage=10\nWarhead=WPULSE\n\
         [SLOW]\nRate=900\nEnd=40\nDamage=10\nWarhead=WSLOW\nDamage.Delay=3\n\
         [ZAPPER]\nRate=900\nEnd=40\nDamage=10\nWarhead=WANIM\nWeapon=ZAP\n",
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    for name in ["PULSE", "SLOW", "ZAPPER"] {
        registry.bind_anim_frame_count_for_test(name, 40);
    }
    rules.install_art_data(registry);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x424538);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    for (x, name) in [(10, "PULSE"), (20, "SLOW"), (30, "ZAPPER")] {
        let target = sim
            .spawn_object("TARGET", "Russians", x, 20, 0, &rules)
            .unwrap();
        let coord = crate::sim::movement::ground_pose::position_world_coord(
            &sim.entities().get(target).unwrap().position,
        );
        let world = AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        };
        let (rx, ry, sx, sy, z) = world.to_cell_sub_z();
        let kind = sim.interner.intern(name);
        sim.spawn_anim_at_world(
            &rules,
            AnimClassSpawnDescriptor::new(kind, rx, ry, sx, sy, z),
            world,
        )
        .unwrap();
    }
    (sim, rules)
}

/// AnimClass_Update_DamageDelay (1000AFE0, hook 0x424538): `Damage.Delay=3`
/// lands the whole Damage once every third damage frame; `Weapon=`
/// detonates a bullet of that weapon (its Warhead) instead of the area
/// damage with the anim's own Warhead.
#[test]
fn ares_anim_damage_delay_and_weapon() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules) = scene();
    let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
        for _ in 0..9 {
            sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 22);
        }
    });
    let count = |warhead: &str| visits.iter().filter(|v| v["warhead"] == warhead).count();
    let every_frame = count("WPULSE");
    assert!(every_frame >= 6, "{visits:?}");
    // The constructor seeds the +0x188 count with 1.0 (0x00421FA4), so the
    // first delivery comes on the second damage frame.
    assert_eq!(count("WSLOW"), (every_frame + 1) / 3);
    assert_eq!(count("WZAP"), every_frame);
    assert_eq!(count("WANIM"), 0);
}

/// P1 AnimClass::AI creates a parent at Empty, detonates it at the anim,
/// and releases it. The native split child keeps the target cell and remains
/// in limbo after its MoveTo rejects the parent's Empty location.
#[cfg(not(feature = "phobos"))]
#[test]
fn builtin_animation_weapon_constructs_the_split_parent_and_refused_child() {
    use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
    use crate::sim::world::LifecycleTestEvent;

    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Animations]\n0=ZAPPER\n[Warheads]\n0=WH\n[VehicleTypes]\n0=TARGET\n\
         [WeaponTypes]\n0=PARENT\n1=CHILD\n\
         [TARGET]\nStrength=500\n\
         [PARENT]\nDamage=90\nProjectile=SCATTER\nWarhead=WH\nBright=yes\n\
         [CHILD]\nDamage=13\nProjectile=LEAF\nWarhead=WH\nSpeed=70\n\
         [SCATTER]\nSplits=yes\nCluster=1\nRetargetAccuracy=1\nAirburstWeapon=CHILD\n\
         [LEAF]\nROT=1\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let art = IniFile::from_str("[ZAPPER]\nRate=900\nEnd=8\nDamage=7\nWeapon=PARENT\n");
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("ZAPPER", 8);
    rules.install_art_data(registry);
    assert!(!rules.ares());
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x424538);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let target = sim
        .spawn_object("TARGET", "Russians", 12, 15, 0, &rules)
        .unwrap();
    let owner = sim
        .spawn_object("TARGET", "Americans", 7, 9, 0, &rules)
        .unwrap();
    let kind = sim.interner.intern("ZAPPER");
    let anim_coord = AnimWorldCoord {
        x: 12 * 256 + 128,
        y: 15 * 256 + 128,
        z: 0,
    };
    let anim = sim
        .spawn_anim_at_world(
            &rules,
            AnimClassSpawnDescriptor::new(
                kind,
                12,
                15,
                crate::util::fixed_math::SIM_HALF,
                crate::util::fixed_math::SIM_HALF,
                0,
            ),
            anim_coord,
        )
        .unwrap();
    assert!(sim.set_anim_owner_object(anim, Some(owner), &rules));
    sim.clear_lifecycle_test_events_for_test();
    for _ in 0..5 {
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 22);
        if !sim.projectiles.is_empty() {
            break;
        }
    }
    let constructed: Vec<_> = sim
        .lifecycle_test_events_for_test()
        .iter()
        .filter_map(|event| match *event {
            LifecycleTestEvent::UnfiredProjectileConstructed {
                stable_id,
                source_id,
                target,
                payload,
                position,
                in_logic,
                in_display,
                ..
            } => {
                assert_eq!(source_id, crate::sim::combat::RAD_NO_ATTACKER);
                assert_eq!(target, ProjectileTarget::Cell { rx: 5, ry: 6 });
                assert_eq!(position, ProjectileCoord::new(0, 0, 0));
                assert!(!in_logic && !in_display);
                Some((stable_id, payload))
            }
            _ => None,
        })
        .collect();
    let [(parent, parent_payload), (child, child_payload)] = constructed.as_slice() else {
        panic!("expected one parent and one child, got {constructed:?}");
    };
    assert_eq!(
        parent_payload.installed_weapon(),
        sim.interner.get("PARENT")
    );
    // Anim constructor seeds the accumulator to 1.0; the first damage
    // delivery uses it with Damage=7 (421FA4 and 1000B0CE..1000B0EC).
    assert_eq!(parent_payload.base_damage, 8);
    assert!(parent_payload.bright());
    assert_eq!(sim.entities().get(target).unwrap().health.current(), 492);
    assert_eq!(child_payload.base_damage, 13);
    assert!(sim.projectiles.get(*parent).is_none());
    let dormant_child = |sim: &Simulation| {
        let child = sim.projectiles.get(*child).unwrap();
        assert!(!child.in_logic_vector());
        assert_eq!(child.position(), ProjectileCoord::new(0, 0, 0));
    };
    dormant_child(&sim);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "anim-split", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    dormant_child(&restored);
}
