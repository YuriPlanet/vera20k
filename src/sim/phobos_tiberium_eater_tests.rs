//! Phobos `FootExt::UpdateTiberiumEater` (`Ext/Foot/Body.cpp:16-124`) through
//! the production hook and rules reader.
use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_shields::AffectedHouse;
use crate::rules::ruleset::RuleSet;
use crate::sim::bounty::BountyText;
use crate::sim::miner::ResourceType;
use crate::sim::tiberium::test_support::{bales_at, place_tiberium_on_map};
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};

const ANIMS: [&str; 12] = [
    "ONLY", "A0", "A1", "A2", "A3", "A4", "A5", "A6", "A7", "GLOBAL", "GEMANIM", "SHARED",
];

fn rules_with(eater_keys: &str, phobos: bool) -> RuleSet {
    let anim_sections: String = ANIMS
        .iter()
        .map(|name| format!("[{name}]\nLoopCount=1\nRate=450\n"))
        .collect();
    let anim_list: String = ANIMS
        .iter()
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();
    let text = format!(
        "[General]\nPhobos={}\n{}\
         [InfantryTypes]\n0=EATER\n1=PLAIN\n\
         [BuildingTypes]\n0=PUR\n\
         [EATER]\nStrength=100\nSpeed=4\n{eater_keys}\
         [PLAIN]\nStrength=100\nSpeed=4\n\
         [PUR]\nStrength=500\nCost=100\nOrePurifier=yes\n\
         [Animations]\n{anim_list}{anim_sections}",
        if phobos { "yes" } else { "no" },
        crate::sim::tiberium::test_support::tiberium_rules_text(),
    );
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text))
        .expect("tiberium-eater rules");
    let art_text: String = ANIMS
        .iter()
        .map(|name| format!("[{name}]\nEnd=10\n"))
        .collect();
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(&art_text));
    for name in ANIMS {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.replace_art_registry_for_test(art);
    rules
}

struct Scene {
    rules: RuleSet,
    sim: Simulation,
    id: u64,
    owner: crate::sim::intern::InternedId,
}

fn scene_with(
    type_name: &str,
    eater_keys: &str,
    phobos: bool,
    resource: ResourceType,
    bales: u8,
) -> Scene {
    let rules = rules_with(eater_keys, phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object(type_name, "Americans", 10, 10, 0, &rules)
        .expect("eater spawns");
    let owner = sim.substrate.entities.get(id).unwrap().owner();
    if bales > 0 {
        place_tiberium_on_map(&mut sim, (10, 10), resource, bales);
    }
    Scene {
        rules,
        sim,
        id,
        owner,
    }
}

fn make_scene(eater_keys: &str, resource: ResourceType, bales: u8) -> Scene {
    scene_with("EATER", eater_keys, true, resource, bales)
}

fn credits(scene: &Scene) -> i32 {
    scene.sim.houses[&scene.owner].economy().credits()
}

fn run_capture(scene: &mut Scene) -> Vec<BountyText> {
    let mut texts = Vec::new();
    {
        let mut sink = |_world: crate::sim::world::ClientWorld<'_>,
                        _rules: &RuleSet,
                        text: BountyText| texts.push(text);
        let mut effects = FrameEffects::empty().with_bounty_text(&mut sink);
        scene
            .sim
            .phobos_update_tiberium_eater(scene.id, &scene.rules, &mut effects);
    }
    texts
}

fn run(scene: &mut Scene) {
    let mut effects = FrameEffects::empty();
    scene
        .sim
        .phobos_update_tiberium_eater(scene.id, &scene.rules, &mut effects);
}

fn spawned_anim_names(scene: &Scene) -> Vec<String> {
    scene
        .sim
        .anims()
        .filter(|(_, anim)| anim.owner_entity() == Some(scene.id))
        .map(|(_, anim)| scene.sim.interner.resolve(anim.type_id()).to_owned())
        .collect()
}

/// One eat consumes `AmountPerCell` (or all contained bales when unset),
/// credits `round(amount * tiberiumValue * CashMultiplier)` (one half away
/// from zero) and leaves the other cell bales.
#[test]
fn eating_reduces_the_cell_and_credits_value_with_multiplier() {
    let mut scene = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=3\n\
         TiberiumEater.CashMultiplier=1.5\nTiberiumEater.Display=no\n",
        ResourceType::Ore,
        6,
    );
    let before = credits(&scene);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 3);
    assert_eq!(credits(&scene) - before, 113, "3 * 25 * 1.5 = 112.5 -> 113");
    assert_eq!(
        scene
            .sim
            .substrate
            .entities
            .get(scene.id)
            .unwrap()
            .tiberium_eater_timer(),
        Default::default(),
        "TransDelay=0 never starts the countdown"
    );

    // AmountPerCell unset eats the whole cell: contained value is
    // Value * (density + 1) = 25 * 7 and ReduceTiberium clears density 6.
    let mut whole = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.Display=no\n",
        ResourceType::Gem,
        6,
    );
    let before = credits(&whole);
    run(&mut whole);
    assert_eq!(bales_at(&whole.sim, 10, 10), 0);
    assert_eq!(credits(&whole) - before, 7 * 50);
}

/// `Display=true` emits the money label at the canonical cell centre with
/// the configured house filter and pixel offset; `Display=no` and a zero
/// value emit nothing while still consuming the cell.
#[test]
fn display_emits_bounty_text_with_filter_offset_and_skips_zero_or_disabled() {
    let mut scene = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=3\n\
         TiberiumEater.Display=yes\nTiberiumEater.Display.Houses=owner,enemies\n\
         TiberiumEater.Display.Offset=7,-9\n",
        ResourceType::Ore,
        6,
    );
    let texts = run_capture(&mut scene);
    assert_eq!(texts.len(), 1);
    let text = texts[0];
    assert_eq!(text.entity_id, scene.id);
    assert_eq!(text.amount, 75);
    assert_eq!(
        text.display_to.unwrap().bits(),
        AffectedHouse::OWNER.bits() | AffectedHouse::ENEMIES.bits()
    );
    assert_eq!(text.display_owner, Some(scene.owner));
    assert_eq!(text.pixel_offset, [7, -9]);
    assert_eq!(
        (text.coord.x, text.coord.y),
        (10 * 256 + 128, 10 * 256 + 128)
    );
    assert!(text.coord.z >= 0);
    assert_eq!((text.z_offset, text.coord.z), (0, text.coord.z));

    let mut hidden = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=3\n\
         TiberiumEater.Display=no\n",
        ResourceType::Ore,
        6,
    );
    let before = credits(&hidden);
    let texts = run_capture(&mut hidden);
    assert!(texts.is_empty());
    assert_eq!(credits(&hidden) - before, 75);
    assert_eq!(bales_at(&hidden.sim, 10, 10), 3);

    // Zero credits still consume the cell and skip the label.
    let mut zero = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=3\n\
         TiberiumEater.CashMultiplier=0\n",
        ResourceType::Ore,
        6,
    );
    let before = credits(&zero);
    let texts = run_capture(&mut zero);
    assert!(texts.is_empty(), "AddMoneyString ignores amount 0");
    assert_eq!(credits(&zero), before);
    assert_eq!(bales_at(&zero.sim, 10, 10), 3);
}

/// Animation pick: a one-entry list takes the entry without an RNG draw, an
/// eight-entry list takes the cell facing sector without a draw, and any
/// other non-empty list draws one inclusive index from Scenario RNG.
#[test]
fn animations_pick_by_list_length_with_the_expected_rng_draws() {
    // Count 1.
    let mut single = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=1\n\
         TiberiumEater.Anims=ONLY\n",
        ResourceType::Ore,
        6,
    );
    let rng_before = single.sim.scenario_rng.logical_state();
    run(&mut single);
    assert_eq!(single.sim.scenario_rng.logical_state(), rng_before);
    assert_eq!(spawned_anim_names(&single), ["ONLY"]);
    assert_eq!(
        single
            .sim
            .substrate
            .entities
            .get(single.id)
            .unwrap()
            .tiberium_eater_timer(),
        Default::default()
    );

    // Count 8: `(GetFacing<8>() + 1) & 7` selects the entry, no draw.
    let list8 = "A0,A1,A2,A3,A4,A5,A6,A7";
    let mut eight = make_scene(
        &format!(
            "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=1\n\
             TiberiumEater.Anims={list8}\n"
        ),
        ResourceType::Ore,
        6,
    );
    let rng_before = eight.sim.scenario_rng.logical_state();
    run(&mut eight);
    assert_eq!(eight.sim.scenario_rng.logical_state(), rng_before);
    let frame = eight.sim.session.binary_frame();
    let raw = eight
        .sim
        .substrate
        .entities
        .body_facing_dir(eight.id, frame)
        .expect("spawned facing");
    let sector = if raw >= 7 { 0 } else { raw + 1 };
    assert_eq!(spawned_anim_names(&eight), [format!("A{sector}")]);

    // Count 3: one Scenario RNG draw picks the index.
    let mut random = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=1\n\
         TiberiumEater.Anims=A0,A1,A2\n",
        ResourceType::Ore,
        6,
    );
    let mut expected_rng = random.sim.scenario_rng.clone();
    let pick = expected_rng.next_range_i32_inclusive(0, 2) as usize;
    let rng_before = random.sim.scenario_rng.logical_state();
    run(&mut random);
    assert_ne!(random.sim.scenario_rng.logical_state(), rng_before);
    assert_eq!(
        random.sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
    assert_eq!(spawned_anim_names(&random), [format!("A{pick}")]);
}

/// Per-tiberium nullable lists override the global list only for their
/// index; `<default>` falls back to global and `none` is a present empty
/// override that spawns no animation.
#[test]
fn tiberium_specific_anim_lists_override_and_default_falls_back() {
    let keys = "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=1\n\
                TiberiumEater.Anims=GLOBAL\n\
                TiberiumEater.Anims.Tiberium0=<default>\n\
                TiberiumEater.Anims.Tiberium1=GEMANIM\n";
    let mut ore = make_scene(keys, ResourceType::Ore, 6);
    run(&mut ore);
    assert_eq!(spawned_anim_names(&ore), ["GLOBAL"], "<default> falls back");

    let mut gem = make_scene(keys, ResourceType::Gem, 6);
    run(&mut gem);
    assert_eq!(spawned_anim_names(&gem), ["GEMANIM"]);

    let mut none = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=1\n\
         TiberiumEater.Anims=GLOBAL\n\
         TiberiumEater.Anims.Tiberium0=none\n",
        ResourceType::Ore,
        6,
    );
    let before = credits(&none);
    run(&mut none);
    assert_eq!(credits(&none) - before, 25, "the eat still pays");
    assert!(spawned_anim_names(&none).is_empty());

    // AnimMove=no leaves OwnerObject unset even though the anim is owned.
    let mut detached = make_scene(
        "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=1\n\
         TiberiumEater.Anims=ONLY\nTiberiumEater.AnimMove=no\n",
        ResourceType::Ore,
        6,
    );
    run(&mut detached);
    let spawned: Vec<_> = detached.sim.anims().collect();
    assert_eq!(spawned.len(), 1);
    assert_eq!(
        detached.sim.interner.resolve(spawned[0].1.type_id()),
        "ONLY"
    );
    assert!(
        spawned[0].1.owner_entity().is_none(),
        "AnimMove=no leaves OwnerObject unset even though the anim is owned"
    );
}

/// TransDelay starts after an active eat, blocks the next eat while the
/// countdown is in progress, and lets the eat through at expiration; an eat
/// with no cell leaves the old countdown untouched.
#[test]
fn trans_delay_gates_eats_and_starts_only_after_an_active_eat() {
    let mut scene = make_scene(
        "TiberiumEater.TransDelay=5\nTiberiumEater.AmountPerCell=1\nTiberiumEater.Display=no\n",
        ResourceType::Ore,
        6,
    );
    scene.sim.session.set_binary_frame_for_test(0);
    let before = credits(&scene);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);
    assert_eq!(credits(&scene) - before, 25);
    assert_eq!(
        scene
            .sim
            .substrate
            .entities
            .get(scene.id)
            .unwrap()
            .tiberium_eater_timer(),
        crate::sim::timer::CdTimer::started(0, 5)
    );

    // Same frame, then frame 4: still in progress, return before eating.
    let before = credits(&scene);
    run(&mut scene);
    scene.sim.session.set_binary_frame_for_test(4);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);
    assert_eq!(credits(&scene), before);

    // Frame 5 expires the countdown; the next eat succeeds and re-anchors.
    scene.sim.session.set_binary_frame_for_test(5);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 4);
    assert_eq!(credits(&scene) - before, 25);
    assert_eq!(
        scene
            .sim
            .substrate
            .entities
            .get(scene.id)
            .unwrap()
            .tiberium_eater_timer(),
        crate::sim::timer::CdTimer::started(5, 5)
    );

    // No ore left: no active eat, so the expired timer is not restarted.
    let mut after = make_scene(
        "TiberiumEater.TransDelay=5\nTiberiumEater.AmountPerCell=1\nTiberiumEater.Display=no\n",
        ResourceType::Ore,
        1,
    );
    after.sim.session.set_binary_frame_for_test(0);
    run(&mut after);
    assert_eq!(bales_at(&after.sim, 10, 10), 0);
    let started = after
        .sim
        .substrate
        .entities
        .get(after.id)
        .unwrap()
        .tiberium_eater_timer();
    assert_eq!(started, crate::sim::timer::CdTimer::started(0, 5));
    // A density-0 overlay is still a tiberium cell (nominal value 25), so
    // clear it to make the cell truly empty.
    after
        .sim
        .map
        .overlay_grid
        .as_mut()
        .unwrap()
        .clear_overlay(10, 10);
    after.sim.session.set_binary_frame_for_test(5);
    run(&mut after);
    assert_eq!(
        after
            .sim
            .substrate
            .entities
            .get(after.id)
            .unwrap()
            .tiberium_eater_timer(),
        started,
        "an empty cell does not restart the countdown"
    );
}

/// Limbo, deactivation and (without `UnderEMP`) EMP freeze the object:
/// an in-progress countdown delays one frame and no cell is consumed.
#[test]
fn limbo_offline_and_emp_freeze_eats_and_delay_the_timer() {
    let keys = "TiberiumEater.TransDelay=5\nTiberiumEater.AmountPerCell=1\n\
                TiberiumEater.Display=no\n";
    let mut scene = make_scene(keys, ResourceType::Ore, 6);
    scene.sim.session.set_binary_frame_for_test(0);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);

    // Frame 2: in progress. Limbo moves the anchor from 0 to 1.
    scene.sim.session.set_binary_frame_for_test(2);
    scene
        .sim
        .entities_mut_for_test()
        .status_mut(scene.id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    let before = credits(&scene);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);
    assert_eq!(credits(&scene), before);
    let timer = scene
        .sim
        .substrate
        .entities
        .get(scene.id)
        .unwrap()
        .tiberium_eater_timer();
    assert_eq!((timer.start_frame(), timer.remaining(2)), (1, 4));

    // Offline delays again.
    scene
        .sim
        .entities_mut_for_test()
        .status_mut(scene.id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    scene
        .sim
        .entities_mut_for_test()
        .status_mut(scene.id)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(true);
    run(&mut scene);
    let timer = scene
        .sim
        .substrate
        .entities
        .get(scene.id)
        .unwrap()
        .tiberium_eater_timer();
    assert_eq!(timer.start_frame(), 2);

    // EMP delays too while UnderEMP is false.
    scene
        .sim
        .entities_mut_for_test()
        .status_mut(scene.id)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(false);
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.id)
        .unwrap()
        .set_emp_remaining_for_test(10);
    run(&mut scene);
    let timer = scene
        .sim
        .substrate
        .entities
        .get(scene.id)
        .unwrap()
        .tiberium_eater_timer();
    assert_eq!(timer.start_frame(), 3);

    // Once the countdown expires, EMP still freezes the eat.
    scene.sim.session.set_binary_frame_for_test(10);
    let before = credits(&scene);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);
    assert_eq!(credits(&scene), before);

    // Deactivation alone does the same.
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.id)
        .unwrap()
        .set_emp_remaining_for_test(0);
    scene
        .sim
        .entities_mut_for_test()
        .status_mut(scene.id)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(true);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);
}

/// `TiberiumEater.UnderEMP=yes` skips the EMP branch: an expired countdown
/// eats while the object is under EMP.
#[test]
fn under_emp_ignores_the_emp_freeze() {
    let keys = "TiberiumEater.TransDelay=2\nTiberiumEater.AmountPerCell=1\n\
                TiberiumEater.Display=no\nTiberiumEater.UnderEMP=yes\n";
    let mut scene = make_scene(keys, ResourceType::Ore, 6);
    scene.sim.session.set_binary_frame_for_test(0);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);

    scene.sim.session.set_binary_frame_for_test(2);
    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.id)
        .unwrap()
        .set_emp_remaining_for_test(10);
    let before = credits(&scene);
    run(&mut scene);
    assert_eq!(bales_at(&scene.sim, 10, 10), 4);
    assert_eq!(credits(&scene) - before, 25);
}

/// `House+0x538C`'s completed OrePurifier count scales the eat's cash by
/// `1 + count * [General] PurifierBonus`; a purifier still under
/// construction or owned by the rival house does not.
#[test]
fn completed_owned_purifiers_scale_the_cash_multiplier() {
    let keys = "TiberiumEater.TransDelay=0\nTiberiumEater.AmountPerCell=3\n\
                TiberiumEater.Display=no\n";
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos=yes\nPurifierBonus=0.5\n{}\
             [InfantryTypes]\n0=EATER\n\
             [BuildingTypes]\n0=PUR\n\
             [EATER]\nStrength=100\nSpeed=4\n{keys}\
             [PUR]\nStrength=500\nCost=100\nOrePurifier=yes\n",
        crate::sim::tiberium::test_support::tiberium_rules_text()
    )))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("EATER", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let owner = sim.substrate.entities.get(id).unwrap().owner();
    place_tiberium_on_map(&mut sim, (10, 10), ResourceType::Ore, 6);
    let purifier = sim
        .spawn_object("PUR", "Americans", 12, 12, 0, &rules)
        .expect("purifier spawns");
    {
        let entity = sim.substrate.entities.get_mut(purifier).unwrap();
        entity.building_art.set_actually_placed_for_test(false);
    }
    let mut scene = Scene {
        rules,
        sim,
        id,
        owner,
    };
    let before_building = credits(&scene);
    run(&mut scene);
    assert_eq!(credits(&scene) - before_building, 75, "unfinished purifier");

    // Completing it adds one purifier: 75 * (1 + 0.5) = 112.5 -> 113.
    scene
        .sim
        .substrate
        .entities
        .get_mut(purifier)
        .unwrap()
        .building_art
        .set_actually_placed_for_test(true);
    let before_completed = credits(&scene);
    run(&mut scene);
    assert_eq!(credits(&scene) - before_completed, 113);
}

/// Missing configuration, master switch off, plain types and empty cells
/// perform no eat, no credit and no animation.
#[test]
fn missing_config_master_off_and_empty_cells_do_nothing() {
    // No TiberiumEater.TransDelay: no type object.
    let mut none = make_scene("", ResourceType::Ore, 6);
    let before = credits(&none);
    assert_eq!(
        none.rules.object("EATER").unwrap().phobos_tiberium_eater,
        None
    );
    run(&mut none);
    assert_eq!(credits(&none), before);
    assert_eq!(bales_at(&none.sim, 10, 10), 6);
    assert!(spawned_anim_names(&none).is_empty());

    // Phobos master off clears the projected type object.
    let mut off = scene_with(
        "EATER",
        "TiberiumEater.TransDelay=0\nTiberiumEater.Display=no\n",
        false,
        ResourceType::Ore,
        6,
    );
    let before = credits(&off);
    assert_eq!(
        off.rules.object("EATER").unwrap().phobos_tiberium_eater,
        None
    );
    run(&mut off);
    assert_eq!(credits(&off), before);
    assert_eq!(bales_at(&off.sim, 10, 10), 6);

    // A type without the extension is ignored even on ore.
    let mut plain = scene_with(
        "PLAIN",
        "TiberiumEater.TransDelay=0\nTiberiumEater.Display=no\n",
        true,
        ResourceType::Ore,
        6,
    );
    let before = credits(&plain);
    run(&mut plain);
    assert_eq!(credits(&plain), before);
    assert_eq!(bales_at(&plain.sim, 10, 10), 6);

    // Configured eater on an empty cell: no eat and no timer start.
    let mut empty = make_scene(
        "TiberiumEater.TransDelay=5\nTiberiumEater.Display=no\n",
        ResourceType::Ore,
        0,
    );
    let before = credits(&empty);
    let texts = run_capture(&mut empty);
    assert!(texts.is_empty());
    assert_eq!(credits(&empty), before);
    assert_eq!(
        empty
            .sim
            .substrate
            .entities
            .get(empty.id)
            .unwrap()
            .tiberium_eater_timer(),
        Default::default()
    );
}

/// The production `FootClass_AI` tail hook runs through
/// `object_ai_visit_one`, before the follower count ages.
#[test]
fn object_ai_visit_runs_the_tiberium_eater_hook() {
    let mut scene = make_scene(
        "TiberiumEater.TransDelay=5\nTiberiumEater.AmountPerCell=1\n\
         TiberiumEater.Display=yes\n",
        ResourceType::Ore,
        6,
    );
    let before = credits(&scene);
    let mut texts = Vec::new();
    {
        let mut sink = |_world: crate::sim::world::ClientWorld<'_>,
                        _rules: &RuleSet,
                        text: BountyText| texts.push(text);
        let mut ctx = ObjectAiCtx {
            effects: FrameEffects::empty().with_bounty_text(&mut sink),
            overlay_registry: None,
        };
        scene
            .sim
            .object_ai_visit_one(scene.id, Some(&scene.rules), &mut ctx);
    }
    assert_eq!(bales_at(&scene.sim, 10, 10), 5);
    assert_eq!(credits(&scene) - before, 25);
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].amount, 25);
    assert_eq!(
        scene
            .sim
            .substrate
            .entities
            .get(scene.id)
            .unwrap()
            .tiberium_eater_timer(),
        crate::sim::timer::CdTimer::started(0, 5)
    );
}
