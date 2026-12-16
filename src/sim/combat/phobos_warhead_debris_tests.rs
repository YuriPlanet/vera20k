//! Phobos warhead debris enhancements through the production Bullet debris path:
//! `DebrisAnims`, `Debris.Conventional`, `DebrisTypes.Limit` and
//! `DebrisMinimums`, plus the Phobos `count = min(types, maximums)` dispatch.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::world::Simulation;

use super::{ReceiverRun, commit_projectiles};

fn make_rules(phobos: bool, general: &str, warhead: &str) -> RuleSet {
    let ini = format!(
        "[General]\nPhobos={}\nMetallicDebris=OLD\n{general}\n\
         [Warheads]\n0=W\n[W]\n{warhead}\n\
         [Animations]\n0=A\n1=B\n2=OLD\n\
         [VoxelAnims]\n0=CHUNK\n1=CHUNK2\n[CHUNK]\n[CHUNK2]\n",
        if phobos { "yes" } else { "no" }
    );
    let art = IniFile::from_str(
        "[A]\nMakeInfantry=0\nMakeInfantryOwner=Invoker\nRate=1\n\
         [B]\nRate=1\n[OLD]\nRate=1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&ini), &art)
        .expect("Phobos warhead debris rules");
    let mut art_registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    for name in ["A", "B", "OLD"] {
        art_registry.bind_anim_frame_count_for_test(name, 1);
    }
    rules.install_art_data(art_registry);
    rules
}

fn arena(rules: &RuleSet, seed: u64) -> Simulation {
    let mut sim = rival_arena(rules, seed);
    sim.resolve_type_handles(rules);
    sim
}

fn detonate(sim: &mut Simulation, rules: &RuleSet, warhead: &str, source_house: Option<&str>) {
    let (rx, ry) = (10, 10);
    if sim.native_unique_ids.is_none() {
        sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
    }
    let source_house = source_house.map(|name| sim.interner.intern(name));
    let payload = ProjectilePayload::new(0, sim.interner.intern(warhead), None, false)
        .with_source_house(source_house);
    let detonation = ProjectileDetonation {
        projectile_id: 900,
        source_id: crate::sim::combat::RAD_NO_ATTACKER,
        target: ProjectileTarget::Cell { rx, ry },
        impact: ProjectileCoord::new(i32::from(rx) * 256 + 128, i32::from(ry) * 256 + 128, 0),
        payload,
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut run = ReceiverRun::default();
    let _ = commit_projectiles(sim, &mut run, &[detonation], rules, None);
    run.finish();
}

fn anim_names(sim: &Simulation) -> Vec<String> {
    sim.anims()
        .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
        .collect()
}

fn flood_cell(sim: &mut Simulation) {
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(10, 10)
        .unwrap()
        .land_type = LandType::Water.as_index();
}

#[test]
fn phobos_debris_anims_replace_metallic_debris_and_set_the_owner() {
    let rules = make_rules(
        true,
        "",
        "MinDebris=1\nMaxDebris=1\nDebrisAnims=A,B,GHOST\n",
    );
    assert!(rules.phobos());
    assert_eq!(rules.general.metallic_debris, vec!["OLD".to_owned()]);
    assert!(rules.has_anim_type("A"), "anim A registered");
    assert!(
        rules.art().anim_runtime_config("A").is_some(),
        "anim A has art metadata"
    );
    let warhead = rules.warhead("W").expect("warhead W");
    assert_eq!((warhead.min_debris, warhead.max_debris), (1, 1));
    assert_eq!(
        warhead.debris_anims(),
        Some(["A".to_owned(), "B".to_owned(), "GHOST".to_owned()].as_slice())
    );
    let mut sim = arena(&rules, 0xD3B);
    let americans = sim.interner.intern("Americans");
    let warhead_id = sim.interner.intern("W");
    assert!(
        sim.interner.warhead_type(warhead_id, &rules).is_some(),
        "payload warhead resolves in the arena interner"
    );
    detonate(&mut sim, &rules, "W", Some("Americans"));

    let names = anim_names(&sim);
    assert_eq!(names.len(), 1, "the single-debris budget spawns one anim");
    assert!(
        names[0] == "A" || names[0] == "B",
        "only registered DebrisAnims names may spawn, got {names:?}"
    );
    let anim = sim.anims().next().expect("spawned debris anim").1;
    assert_eq!(anim.owner_house(), Some(americans));
    assert_eq!(
        anim.remap(),
        Some(crate::sim::anim_class::AnimRemap::House(americans)),
        "MakeInfantryOwner=Invoker makes A remappable to the debris owner"
    );
    assert_eq!(
        anim.world_coord().z,
        0,
        "Phobos SHP debris uses raw GetCoords Z without stock 0x469E65's +20 lift"
    );

    // `<default>` returns to the General.MetallicDebris fallback, whose anim
    // gets the same SetAnimOwnerHouseKind owner but no remap of its own.
    let fallback_rules = make_rules(
        true,
        "",
        "MinDebris=1\nMaxDebris=1\nDebrisAnims=<default>\n",
    );
    let mut fallback = arena(&fallback_rules, 0xD3C);
    let fallback_americans = fallback.interner.intern("Americans");
    detonate(&mut fallback, &fallback_rules, "W", Some("Americans"));
    assert_eq!(anim_names(&fallback), vec!["OLD".to_owned()]);
    let fallback_anim = fallback.anims().next().expect("fallback debris anim").1;
    assert_eq!(fallback_anim.owner_house(), Some(fallback_americans));
    assert_eq!(fallback_anim.remap(), None);
    assert_eq!(
        fallback_anim.world_coord().z,
        0,
        "Phobos MetallicDebris fallback also keeps raw GetCoords Z"
    );

    // A list whose names do not resolve has maxIndex < 0: no anim and no
    // per-piece pick draw (MinDebris=MaxDebris has no pool draw either).
    let unknown_rules = make_rules(true, "", "MinDebris=1\nMaxDebris=1\nDebrisAnims=GHOST\n");
    let mut unknown = arena(&unknown_rules, 0xD3D);
    let before_rng = unknown.scenario_rng.logical_state();
    detonate(&mut unknown, &unknown_rules, "W", None);
    assert!(anim_names(&unknown).is_empty());
    assert_eq!(unknown.scenario_rng.logical_state(), before_rng);

    // With Phobos off the stock selector ignores DebrisAnims and keeps the
    // original 0x469E65 +20 Z lift.
    let stock_rules = make_rules(false, "", "MinDebris=1\nMaxDebris=1\nDebrisAnims=A\n");
    let mut stock = arena(&stock_rules, 0xD3E);
    detonate(&mut stock, &stock_rules, "W", None);
    assert_eq!(anim_names(&stock), vec!["OLD".to_owned()]);
    let stock_anim = stock.anims().next().expect("stock debris anim").1;
    assert_eq!(
        stock_anim.world_coord().z,
        20,
        "stock SHP debris retains the +20 Z lift"
    );
}

#[test]
fn phobos_debris_conventional_skips_water_before_the_budget_draw() {
    let default_rules = make_rules(true, "", "MinDebris=1\nMaxDebris=3\nDebrisAnims=A\n");
    let mut land = arena(&default_rules, 0xDA7A);
    detonate(&mut land, &default_rules, "W", None);
    assert!(
        !anim_names(&land).is_empty(),
        "the default Debris.Conventional=no still spawns debris"
    );

    let mut default_water = arena(&default_rules, 0xDA7A);
    flood_cell(&mut default_water);
    detonate(&mut default_water, &default_rules, "W", None);
    assert!(
        !anim_names(&default_water).is_empty(),
        "default keeps water debris"
    );

    let global_rules = make_rules(
        true,
        "Debris.Conventional=yes",
        "MinDebris=1\nMaxDebris=3\nDebrisAnims=A\n",
    );
    let mut global_water = arena(&global_rules, 0xDA7B);
    flood_cell(&mut global_water);
    let before_rng = global_water.scenario_rng.logical_state();
    detonate(&mut global_water, &global_rules, "W", None);
    assert!(
        anim_names(&global_water).is_empty(),
        "Debris.Conventional=yes suppresses debris on Water"
    );
    assert_eq!(
        global_water.scenario_rng.logical_state(),
        before_rng,
        "Water is checked before the MinDebris..=MaxDebris pool draw"
    );

    let override_no = make_rules(
        true,
        "Debris.Conventional=yes",
        "MinDebris=1\nMaxDebris=3\nDebrisAnims=A\nDebris.Conventional=no\n",
    );
    let mut override_no_water = arena(&override_no, 0xDA7C);
    flood_cell(&mut override_no_water);
    detonate(&mut override_no_water, &override_no, "W", None);
    assert!(
        !anim_names(&override_no_water).is_empty(),
        "the warhead no overrides the global yes"
    );

    let override_yes = make_rules(
        true,
        "",
        "MinDebris=1\nMaxDebris=3\nDebrisAnims=A\nDebris.Conventional=yes\n",
    );
    let mut override_yes_water = arena(&override_yes, 0xDA7D);
    flood_cell(&mut override_yes_water);
    let before_rng = override_yes_water.scenario_rng.logical_state();
    detonate(&mut override_yes_water, &override_yes, "W", None);
    assert!(anim_names(&override_yes_water).is_empty());
    assert_eq!(override_yes_water.scenario_rng.logical_state(), before_rng);

    let stock_rules = make_rules(
        false,
        "Debris.Conventional=yes",
        "MinDebris=1\nMaxDebris=3\nDebrisAnims=A\n",
    );
    let mut stock_water = arena(&stock_rules, 0xDA7E);
    flood_cell(&mut stock_water);
    detonate(&mut stock_water, &stock_rules, "W", None);
    assert!(
        !anim_names(&stock_water).is_empty(),
        "Debris.Conventional stays behind the Phobos switch"
    );
}

#[test]
fn phobos_typed_warhead_debris_uses_limit_and_minimums_and_count_dispatch() {
    let voxel_counts = |sim: &Simulation| {
        let mut counts = [0usize; 2];
        for (_, piece) in sim.voxel_anims().iter() {
            counts[piece.type_id().0 as usize] += 1;
        }
        counts
    };

    // Two entries, Limit default (count > 1 => true), budget 3: one pass of
    // floor 1 each stops at 2 pieces and leaves the last pool point unspent
    // rather than falling through to DebrisAnims.
    let limited = make_rules(
        true,
        "",
        "MinDebris=3\nMaxDebris=3\nDebrisTypes=CHUNK,CHUNK2\n\
         DebrisMaximums=1,1\nDebrisMinimums=1\nDebrisAnims=A\n",
    );
    let mut sim = arena(&limited, 0x7E1);
    detonate(&mut sim, &limited, "W", Some("Americans"));
    assert_eq!(anim_names(&sim), Vec::<String>::new());
    assert_eq!(voxel_counts(&sim), [1, 1]);
    let americans = sim.interner.intern("Americans");
    let owned = sim
        .voxel_anims()
        .iter()
        .all(|(_, piece)| piece.owner_house() == Some(americans));
    assert!(owned, "typed debris receives the Phobos firing house");

    // Limit=no restarts the pass and drains the third point into entry 0.
    let unlimited = make_rules(
        true,
        "",
        "MinDebris=3\nMaxDebris=3\nDebrisTypes=CHUNK,CHUNK2\n\
         DebrisMaximums=1,1\nDebrisMinimums=1\nDebrisAnims=A\nDebrisTypes.Limit=no\n",
    );
    let mut sim = arena(&unlimited, 0x7E2);
    detonate(&mut sim, &unlimited, "W", None);
    assert_eq!(anim_names(&sim), Vec::<String>::new());
    assert_eq!(voxel_counts(&sim), [2, 1]);

    // Phobos counts min(DebrisTypes, DebrisMaximums): non-empty DebrisTypes
    // with no DebrisMaximums takes the SHP arm instead of the stock typed arm.
    let empty_maximums = make_rules(
        true,
        "",
        "MinDebris=1\nMaxDebris=1\nDebrisTypes=CHUNK\nDebrisAnims=A\n",
    );
    let mut sim = arena(&empty_maximums, 0x7E3);
    detonate(&mut sim, &empty_maximums, "W", None);
    assert_eq!(anim_names(&sim), vec!["A".to_owned()]);
    assert!(sim.voxel_anims().is_empty());

    // Stock keeps its own typed branch and ignores DebrisAnims/Limit.
    let stock = make_rules(
        false,
        "",
        "MinDebris=2\nMaxDebris=2\nDebrisTypes=CHUNK,CHUNK2\n\
         DebrisMaximums=2,2\nDebrisMinimums=1\nDebrisAnims=A\nDebrisTypes.Limit=no\n",
    );
    let mut sim = arena(&stock, 0x7E4);
    detonate(&mut sim, &stock, "W", None);
    assert!(anim_names(&sim).is_empty());
    assert!(!sim.voxel_anims().is_empty());
}

#[test]
fn kratos_warhead_debris_handles_the_stock_bullet_path_when_phobos_is_off() {
    let rules = make_rules(
        false,
        "Kratos=yes",
        "MinDebris=3\nMaxDebris=4\nDebrisTypes=CHUNK,CHUNK2\n\
         DebrisMaximums=1,1\nDebrisAnims=A\n",
    );
    assert!(rules.kratos());
    assert!(!rules.phobos());
    let mut sim = arena(&rules, 0x7E5);
    detonate(&mut sim, &rules, "W", Some("Americans"));

    let mut counts = [0usize; 2];
    for (_, piece) in sim.voxel_anims().iter() {
        counts[piece.type_id().0 as usize] += 1;
    }
    assert_eq!(counts, [1, 1]);
    assert_eq!(
        anim_names(&sim),
        vec!["OLD".to_owned()],
        "Kratos fills the remaining budget from MetallicDebris"
    );
    let americans = sim.interner.intern("Americans");
    let anim = sim.anims().next().expect("metallic remainder anim").1;
    assert_eq!(anim.owner_house(), Some(americans));
    assert!(
        sim.voxel_anims()
            .iter()
            .all(|(_, piece)| piece.owner_house() == Some(americans))
    );
}

#[test]
fn phobos_keeps_the_bullet_debris_path_when_kratos_is_also_enabled() {
    let rules = make_rules(
        true,
        "Kratos=yes",
        "MinDebris=4\nMaxDebris=4\nDebrisTypes=CHUNK,CHUNK2\n\
         DebrisMaximums=1,1\nDebrisMinimums=1\nDebrisAnims=A\n",
    );
    assert!(rules.phobos());
    assert!(rules.kratos());
    let mut sim = arena(&rules, 0x7E6);
    detonate(&mut sim, &rules, "W", Some("Americans"));

    let mut counts = [0usize; 2];
    for (_, piece) in sim.voxel_anims().iter() {
        counts[piece.type_id().0 as usize] += 1;
    }
    assert_eq!(counts, [1, 1]);
    assert!(
        anim_names(&sim).is_empty(),
        "Phobos' 0x469D1A hook skips Kratos' 0x469D5C bullet debris hook"
    );
}
