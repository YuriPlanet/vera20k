//! The two production Firepower consumers must read the one House bias owner.
//! Arithmetic expected values come from the existing original fire/estimator
//! corpora; these checks cover the binding of that owner to both call sites.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::{CountryDifficultyBiases, RuleSet};
use crate::sim::combat::Health;
use crate::sim::docking::bunker_link::BunkerLink;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::world::Simulation;
use crate::util::native_x87::NativeF64Bits;

fn scene(damage: i32, firepower: u64) -> (Simulation, RuleSet) {
    scene_with_options("", damage, firepower, 5)
}

fn scene_with_options(
    general: &str,
    damage: i32,
    firepower: u64,
    bunker_rof: i32,
) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general}VeteranCombat=1\nVeteranArmor=1\n\
         [CombatDamage]\nMaxDamage=2147483647\n\
         OccupyDamageMultiplier=2\nOccupyROFMultiplier=1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
         [BuildingTypes]\n0=GARR\n1=BUNK\n\
         [MTNK]\nStrength=100\nPrimary=Gun\nVeteranAbilities=FIREPOWER\n\
         [E1]\nStrength=100\nArmor=plate\nVeteranAbilities=STRONGER\n\
         [GARR]\nStrength=100\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
         MaxNumberOccupants=5\nOccupyDamageMultiplier=3\nOccupyROFMultiplier=2\n\
         [BUNK]\nStrength=100\nBunkerDamageMultiplier=5\nBunkerROFMultMultiplier={bunker_rof}\n\
         [Gun]\nDamage={damage}\nROF=100\nBurst=0\nWarhead=WH\nProjectile=P\n\
         [P]\nInviso=yes\n\
         [WH]\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ))).unwrap();
    let mut sim = Simulation::new();
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let owner = sim.interner.intern(name);
        let mut house = HouseState::new(owner, 0, Some(owner), index == 0, 0, 10);
        let mut general = rules.general.clone();
        general.difficulty_rows[1].firepower = f64::from_bits(if index == 0 {
            firepower
        } else {
            17f64.to_bits()
        });
        house.set_difficulty(
            HouseDifficulty::Normal,
            &general,
            CountryDifficultyBiases::default(),
            crate::rules::rule_policy::RulePolicy::stock_campaign(),
            index as i32,
            0,
        );
        sim.houses.register(house);
    }
    for (id, kind, owner, rx) in [(1, "MTNK", "Americans", 2), (2, "E1", "Russians", 3)] {
        let mut entity = GameEntity::test_default(id, kind, owner, rx, 2);
        entity.set_owner_for_test(sim.interner.get(owner).unwrap());
        entity.set_type_ref_for_test(sim.interner.intern(kind));
        // The estimator fixture's retained raw rank is2.0 (40000000).
        entity.veterancy.set_rank_for_test(200);
        entity
            .seldom
            .crate_multipliers
            .set_firepower_multiplier_for_test(NativeF64Bits::from_bits(if id == 1 {
                1f64.to_bits()
            } else {
                19f64.to_bits()
            }));
        entity
            .seldom
            .crate_multipliers
            .set_armor_multiplier_for_test(NativeF64Bits::from_bits(if id == 1 {
                1f64.to_bits()
            } else {
                23f64.to_bits()
            }));
        sim.substrate.entities.insert(entity);
    }
    (sim, rules)
}

#[test]
fn fire_at_uses_house_firepower_before_the_existing_native_fold() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/damage_build.json",
    ))
    .unwrap();
    let rows: Vec<_> = native["fire"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            let input = &row["input"];
            input["house_firepower"].as_u64() == Some(1.5f64.to_bits())
                && input["unit_firepower"].as_u64() == Some(1f64.to_bits())
                && input["damage"].as_i64().unwrap() > 0
                && [
                    "sonic",
                    "fire_particles",
                    "occupied",
                    "bunker_link",
                    "open_topped",
                    "veteran_firepower",
                    "elite_firepower",
                ]
                .iter()
                .all(|key| input[*key].as_u64() == Some(0))
        })
        .collect();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let (sim, rules) = scene(
            row["input"]["damage"].as_i64().unwrap() as i32,
            row["input"]["house_firepower"].as_u64().unwrap(),
        );
        let mut snap = super::super::build_attacker_snapshot(
            sim.substrate.entities.get(1).unwrap(),
            sim.substrate.entities.body_facing(1).unwrap(),
            sim.substrate.entities.mission(1).unwrap(),
            super::super::TargetKind::Entity(2),
            None,
        );
        snap.veterancy = 0;
        let actual = super::fireat_damage(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            &rules,
            &snap,
            rules.object("MTNK").unwrap(),
            rules.weapon("Gun").unwrap(),
            false,
        );
        assert_eq!(actual, row["damage"].as_i64().unwrap() as i32);
    }
}

#[test]
fn threat_estimate_uses_the_attacking_house_firepower() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/estimated_damage.json",
    ))
    .unwrap();
    let row = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "finite64_attacker_house_firepower_3fe0000000000000")
        .unwrap();
    let bits = u64::from_str_radix(
        row["input"]["attacker_house_firepower"].as_str().unwrap(),
        16,
    )
    .unwrap();
    let (sim, rules) = scene(row["input"]["weapon_damage"].as_i64().unwrap() as i32, bits);
    assert_eq!(
        super::super::estimated_damage_on(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            1,
            2,
            rules.weapon("Gun").unwrap()
        ),
        row["result_i32"].as_i64().unwrap() as i32
    );
}

#[test]
fn per_type_occupy_damage_multiplier_replaces_the_global_stage() {
    let (sim, rules) = scene(100, 1f64.to_bits());
    let mut snap = super::super::build_attacker_snapshot(
        sim.substrate.entities.get(1).unwrap(),
        sim.substrate.entities.body_facing(1).unwrap(),
        sim.substrate.entities.mission(1).unwrap(),
        super::super::TargetKind::Entity(2),
        None,
    );
    snap.veterancy = 0;
    let actual = super::fireat_damage(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("GARR").unwrap(),
        rules.weapon("Gun").unwrap(),
        true,
    );
    // [CombatDamage] OccupyDamageMultiplier=2; GARR's own key is 3.
    assert_eq!(actual, 300);
}

#[test]
fn per_type_bunker_damage_multiplier_replaces_the_global_stage() {
    let (mut sim, rules) = scene(100, 1f64.to_bits());
    let owner = sim.interner.intern("Americans");
    let type_id = sim.interner.intern("BUNK");
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            3,
            10,
            10,
            0,
            0,
            owner,
            Health::new(1000),
            type_id,
            EntityCategory::Structure,
            0,
            5,
            false,
        ));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(BunkerLink::Installed(3));
    let mut snap = super::super::build_attacker_snapshot(
        sim.substrate.entities.get(1).unwrap(),
        sim.substrate.entities.body_facing(1).unwrap(),
        sim.substrate.entities.mission(1).unwrap(),
        super::super::TargetKind::Entity(2),
        None,
    );
    snap.veterancy = 0;
    let actual = super::fireat_damage_with_bunker(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("MTNK").unwrap(),
        rules.weapon("Gun").unwrap(),
        rules.object("BUNK").unwrap(),
    );
    // BUNK's BunkerDamageMultiplier=5 overrides [CombatDamage]'s 1.0.
    assert_eq!(actual, 500);
}

fn bunker_reload_with_multiplier(multiplier: i32) -> i32 {
    let (mut sim, rules) = scene_with_options("", 100, 1f64.to_bits(), multiplier);
    let owner = sim.interner.intern("Americans");
    let type_id = sim.interner.intern("BUNK");
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            3,
            10,
            10,
            0,
            0,
            owner,
            Health::new(1000),
            type_id,
            EntityCategory::Structure,
            0,
            5,
            false,
        ));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(BunkerLink::Installed(3));
    let snap = super::super::build_attacker_snapshot(
        sim.substrate.entities.get(1).unwrap(),
        sim.substrate.entities.body_facing(1).unwrap(),
        sim.substrate.entities.mission(1).unwrap(),
        super::super::TargetKind::Entity(2),
        None,
    );
    super::snapshot_get_rof(
        &mut sim.scenario_rng,
        &sim.substrate,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("MTNK").unwrap(),
        rules.weapon("Gun"),
        Default::default(),
        0,
    )
}

#[test]
fn per_type_bunker_rof_multiplier_replaces_the_global_stage() {
    let rof = bunker_reload_with_multiplier(5);
    // BUNK's BunkerROFMultMultiplier=5 overrides [CombatDamage]'s 1.0; the
    // fixed seed contributes the same small jitter the existing ROF test sees.
    assert!((20..=22).contains(&rof), "BUNK ROF override: {rof}");
}

#[test]
fn per_type_bunker_rof_skips_nonpositive_divisors() {
    let unchanged = bunker_reload_with_multiplier(1);
    assert!((100..=104).contains(&unchanged));
    for divisor in [0, -2] {
        assert_eq!(bunker_reload_with_multiplier(divisor), unchanged);
    }
}

#[test]
fn per_type_occupy_rof_multiplier_replaces_the_global_stage() {
    let (mut sim, rules) = scene(100, 1f64.to_bits());
    let mut snap = super::super::build_attacker_snapshot(
        sim.substrate.entities.get(1).unwrap(),
        sim.substrate.entities.body_facing(1).unwrap(),
        sim.substrate.entities.mission(1).unwrap(),
        super::super::TargetKind::Entity(2),
        Some(super::super::GarrisonSnapshot {
            fire_index: 0,
            occupant_count: 2,
        }),
    );
    snap.veterancy = 0;
    let rof = super::snapshot_get_rof(
        &mut sim.scenario_rng,
        &sim.substrate,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("GARR").unwrap(),
        rules.weapon("Gun"),
        Default::default(),
        0,
    );
    // ROF=100, two occupants, then GARR's OccupyROFMultiplier=2.
    assert_eq!(rof, 25);
}

#[test]
fn per_type_occupancy_overrides_require_the_phobos_switch() {
    let (mut sim, rules) = scene_with_options("Phobos=no\n", 100, 1f64.to_bits(), 5);
    assert!(!rules.phobos());
    let mut snap = super::super::build_attacker_snapshot(
        sim.substrate.entities.get(1).unwrap(),
        sim.substrate.entities.body_facing(1).unwrap(),
        sim.substrate.entities.mission(1).unwrap(),
        super::super::TargetKind::Entity(2),
        Some(super::super::GarrisonSnapshot {
            fire_index: 0,
            occupant_count: 2,
        }),
    );
    snap.veterancy = 0;

    let damage = super::fireat_damage(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("GARR").unwrap(),
        rules.weapon("Gun").unwrap(),
        true,
    );
    // GARR's OccupyDamageMultiplier=3 stays dormant; the global 2 applies.
    assert_eq!(damage, 200);

    let rof = super::snapshot_get_rof(
        &mut sim.scenario_rng,
        &sim.substrate,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("GARR").unwrap(),
        rules.weapon("Gun"),
        Default::default(),
        0,
    );
    // GARR's OccupyROFMultiplier=2 stays dormant; the global 1 applies.
    assert!((50..=52).contains(&rof), "dormant type ROF: {rof}");

    let owner = sim.interner.intern("Americans");
    let type_id = sim.interner.intern("BUNK");
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            3,
            10,
            10,
            0,
            0,
            owner,
            Health::new(1000),
            type_id,
            EntityCategory::Structure,
            0,
            5,
            false,
        ));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(BunkerLink::Installed(3));
    let damage = super::fireat_damage_with_bunker(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        &snap,
        rules.object("MTNK").unwrap(),
        rules.weapon("Gun").unwrap(),
        rules.object("BUNK").unwrap(),
    );
    // BUNK's BunkerDamageMultiplier=5 stays dormant; the global 1 applies.
    assert_eq!(damage, 100);
}

#[test]
fn phobos_firepower_multiplier_folds_the_constructor_stages() {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

    let stages = super::damage::attacker::FireDamageStages {
        house_firepower: NativeF64Bits::from_bits(1.5_f64.to_bits()),
        unit_firepower: NativeF64Bits::from_bits(2.0_f64.to_bits()),
        rank_firepower: Some(NativeF64Bits::from_bits(1.2_f64.to_bits())),
        occupied: Some(NativeF32Bits::from_bits(0.5_f32.to_bits())),
        bunkered: None,
        open_topped: None,
        open_topped_phobos: None,
        open_topped_phobos_has_transporter: false,
        ae_firepower: 1.1,
    };
    let value = super::phobos_firepower_multiplier(&stages);
    assert!((f64::from_bits(value.bits()) - 1.98).abs() < 1e-12);

    let split = super::damage::attacker::FireDamageStages {
        house_firepower: NativeF64Bits::ONE,
        unit_firepower: NativeF64Bits::ONE,
        rank_firepower: None,
        occupied: None,
        bunkered: None,
        open_topped: Some(NativeF32Bits::from_bits((2.0_f32 * 1.5_f32).to_bits())),
        open_topped_phobos: Some((
            NativeF32Bits::from_bits(2.0_f32.to_bits()),
            NativeF32Bits::from_bits(1.5_f32.to_bits()),
        )),
        open_topped_phobos_has_transporter: true,
        ae_firepower: 1.0,
    };
    let value = super::phobos_firepower_multiplier(&split);
    assert_eq!(
        f64::from_bits(value.bits()),
        3.0,
        "GetCurrentFirepowerMultiplier applies the two open-topped factors separately"
    );

    let without_transporter = super::damage::attacker::FireDamageStages {
        open_topped_phobos_has_transporter: false,
        ..split
    };
    assert_eq!(
        f64::from_bits(super::phobos_firepower_multiplier(&without_transporter).bits()),
        1.0,
        "GetCurrentFirepowerMultiplier skips open-topped factors without a live Transporter"
    );
    assert_eq!(
        super::damage::attacker::fire_damage(100, false, &without_transporter),
        300,
        "FireAt's damage build still applies the open-topped product"
    );
}

/// Regression for C5: `world_fire` stamps `firepower_multiplier` on launched
/// projectiles when Phobos is enabled (on both the serial and worker
/// `PreparedShot` paths so `ApplyFirepowerMult=yes` works in normal builds),
/// and leaves stock projectiles at `1.0` when Phobos is off.
#[test]
fn world_fire_stamps_phobos_firepower_multiplier_only_when_phobos_is_enabled() {
    use crate::sim::combat::TargetKind;
    use crate::util::native_x87::NativeF64Bits;

    let run = |phobos: bool, use_prepared: bool| {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Projectiles]\n0=Cannon\n\
             [Cannon]\nSpeed=40\n\
             [Weapons]\n0=105mm\n\
             [105mm]\nDamage=50\nROF=60\nRange=6\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let mut rules = RuleSet::from_ini(&ini).expect("rules");
        rules.set_phobos_for_test(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC5);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 8, 9, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("MTNK", "Russians", 8, 13, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(shooter)
            .unwrap()
            .seldom
            .crate_multipliers
            .set_firepower_multiplier_for_test(NativeF64Bits::from_bits(2.0_f64.to_bits()));

        let snap = super::super::build_attacker_snapshot(
            sim.substrate.entities.get(shooter).unwrap(),
            sim.substrate.entities.body_facing(shooter).unwrap(),
            sim.substrate.entities.mission(shooter).unwrap(),
            TargetKind::Entity(target),
            None,
        );
        let obj = rules.object("MTNK").unwrap();
        let selected = super::super::combat_weapon::SelectedWeapon::for_test(
            "105mm",
            rules.weapon("105mm").unwrap(),
            rules.warhead("AP").unwrap(),
            super::super::combat_weapon::WeaponSlot::Primary,
            0,
        );
        let target_entity = sim.substrate.entities.get(target).unwrap();
        let target_coords = (
            target_entity.position.rx(),
            target_entity.position.ry(),
            target_entity.position.sub_x(),
            target_entity.position.sub_y(),
        );
        let target_type_ref = target_entity.type_ref();
        let prepared = use_prepared.then(|| {
            let slot = sim.substrate.entities.slot_of(shooter).unwrap();
            let firer = sim.substrate.entities.get(shooter).unwrap();
            let mission = sim.substrate.entities.mission(shooter).unwrap();
            let target_status = sim
                .substrate
                .entities
                .status(target)
                .expect("target status");
            let prep = super::try_prepare_shot(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &rules,
                slot,
                firer,
                obj,
                mission,
                TargetKind::Entity(target),
                target_coords,
                target_status,
                &selected,
            )
            .expect("try_prepare_shot must produce a PreparedShot");
            Box::new(prep)
        });
        let mut out = super::super::CombatEmit::default();
        let mut effects = crate::sim::world::FrameEffects::empty();
        let frame = sim.session.binary_frame();
        let bullet_id = super::emit_admitted_fire(
            &mut sim,
            &rules,
            super::AdmittedFire {
                prepared,
                attacker_override: None,
                snap,
                obj,
                selected,
                target_coords,
                target_type_ref,
                is_garrison: false,
                force_full_rearm: false,
            },
            frame,
            &mut out,
            None,
            &mut effects,
            true,
        )
        .expect("emit_admitted_fire must launch a bullet");
        sim.projectiles()
            .get(bullet_id)
            .expect("launched bullet in store")
            .payload()
            .firepower_multiplier()
    };

    for use_prepared in [false, true] {
        let phobos_mult = run(true, use_prepared);
        assert!(
            (f64::from_bits(phobos_mult.bits()) - 2.0).abs() < 1e-12,
            "Phobos projectile (prepared={use_prepared}) must carry the firer's firepower multiplier, got {}",
            f64::from_bits(phobos_mult.bits())
        );
        let stock_mult = run(false, use_prepared);
        assert_eq!(
            stock_mult,
            NativeF64Bits::ONE,
            "stock YR projectile (prepared={use_prepared}) must keep firepower_multiplier == 1.0"
        );
    }
}
