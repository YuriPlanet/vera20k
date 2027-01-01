use super::super::{CommanderState, Dice, model, think, view};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::world::Simulation;

fn rules() -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=GDI\n[Americans]\nSide=Nod\n\
         [SuperWeaponTypes]\n0=AmericanParaDropSpecial\n\
         [AmericanParaDropSpecial]\nType=AmerParaDrop\nRechargeTime=1\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=80\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [Flak]\nDamage=50\nROF=20\nRange=8\nWarhead=AP\nProjectile=FLAKP\n\
         [FLAKP]\nAA=yes\nAG=no\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=400\nCost=900\nSpeed=6\nPrimary=Gun\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nPrimary=Gun\n\
         [BuildingTypes]\n0=GACNST\n1=NAREFN\n2=NAFLAK\n3=ARMED\n4=LONGAA\n5=FORT\n6=DOCK\n\
         [GACNST]\nStrength=1000\nCost=2500\nConstructionYard=yes\n\
         [NAREFN]\nStrength=900\nCost=2000\nRefinery=yes\nSight=6\n\
         [ARMED]\nStrength=500\nPower=100\nPrimary=Gun\n\
         [LONGAA]\nStrength=600\nCost=1000\nIsBaseDefense=yes\nPrimary=LongFlak\n\
         [LongFlak]\nDamage=50\nROF=20\nRange=14\nWarhead=AP\nProjectile=FLAKP\n\
         [FORT]\nStrength=600\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=4\n\
         [DOCK]\nStrength=900\nCost=9000\nFactory=UnitType\nNaval=yes\n\
         [NAFLAK]\nStrength=600\nCost=1000\nIsBaseDefense=yes\nPrimary=Flak\n",
    ))
    .unwrap()
}

/// A Brutal VERA house (Russians, yard at 10,10) with a ready paradrop, and
/// its enemy (Americans).
fn arena(rules: &RuleSet) -> (Simulation, InternedId, InternedId, InternedId) {
    let mut sim = rival_arena_with_size(rules, 8, 48);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(48, 48);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.set_base_center_for_test(Some((10, 10)));
    }
    let sw = sim.interner().get("AmericanParaDropSpecial").unwrap();
    let mut drop = SuperWeaponInstance::new(sw, owner, 0);
    drop.set_is_active_for_test(true);
    drop.set_is_ready_for_test(true);
    crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, sw, drop);
    sim.spawn_object("GACNST", "Russians", 10, 10, 0, rules)
        .unwrap();
    (sim, owner, enemy, sw)
}

fn remember(
    state: &mut CommanderState,
    sim: &Simulation,
    id: u64,
    owner: InternedId,
    ty: &str,
    cell: (u16, u16),
    building: bool,
) {
    state.memory.objects.insert(
        id,
        view::Remembered {
            owner,
            type_id: sim.interner().get(ty).unwrap(),
            cell,
            hp: 600,
            seen: 0,
            building,
            lost: false,
            cargo: Vec::new(),
        },
    );
}

/// Where one think drops the paradrop `sw`, if it does.
fn dropped(
    sim: &Simulation,
    rules: &RuleSet,
    tuning: &BrainTuning,
    owner: InternedId,
    sw: InternedId,
    state: &mut CommanderState,
) -> Option<(u16, u16)> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    think(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        state,
        Dice::new(1),
        true,
    )
    .iter()
    .flatten()
    .find_map(|env| match env.payload {
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx,
            target_ry,
        } if sw_type_id == sw => Some((target_rx, target_ry)),
        _ => None,
    })
}

fn tuning() -> BrainTuning {
    BrainTuning {
        multi_tactics: true,
        para_drops: true,
        ..BrainTuning::default()
    }
}

#[test]
fn a_ready_paradrop_drops_at_once_where_the_army_gathers() {
    let rules = rules();
    let (sim, owner, _, sw) = arena(&rules);
    let mut state = CommanderState::default();
    let cell = dropped(&sim, &rules, &tuning(), owner, sw, &mut state);
    assert_eq!(
        cell,
        Some(state.army.rally),
        "no chance on the enemy and no raid: by its rally point"
    );
}

#[test]
fn a_paradrop_goes_for_an_enemy_refinery_without_anti_aircraft() {
    let rules = rules();
    let (mut sim, owner, _, sw) = arena(&rules);
    let mut state = CommanderState::default();
    sim.spawn_object("NAREFN", "Americans", 36, 36, 0, &rules)
        .unwrap();
    let cell = dropped(&sim, &rules, &tuning(), owner, sw, &mut state);
    assert_eq!(cell, Some((36, 36)));
}

#[test]
fn anti_aircraft_by_the_refinery_keeps_the_paradrop_home() {
    let rules = rules();
    let (mut sim, owner, _, sw) = arena(&rules);
    let mut state = CommanderState::default();
    sim.spawn_object("NAREFN", "Americans", 36, 36, 0, &rules)
        .unwrap();
    sim.spawn_object("NAFLAK", "Americans", 40, 36, 0, &rules)
        .unwrap();
    let cell = dropped(&sim, &rules, &tuning(), owner, sw, &mut state);
    assert_eq!(cell, Some(state.army.rally));
}

#[test]
fn a_raid_on_the_base_draws_the_paradrop_to_it() {
    let rules = rules();
    let (mut sim, owner, _, sw) = arena(&rules);
    // A raider by its far refinery, away from where the army gathers.
    sim.spawn_object("NAREFN", "Russians", 30, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("MTNK", "Americans", 32, 12, 0, &rules)
        .unwrap();
    let mut state = CommanderState::default();
    let cell = dropped(&sim, &rules, &tuning(), owner, sw, &mut state);
    assert_ne!(state.army.rally, (30, 10));
    assert_eq!(cell, Some((30, 10)), "by its building nearest the raider");
}

#[test]
fn without_para_drops_the_commander_leaves_the_paradrop() {
    let rules = rules();
    let (sim, owner, _, sw) = arena(&rules);
    let mut state = CommanderState::default();
    let tuning = BrainTuning {
        para_drops: false,
        ..tuning()
    };
    assert_eq!(dropped(&sim, &rules, &tuning, owner, sw, &mut state), None);
}

/// Lands `id` as a computer house's paratrooper does: hunting
/// (`InfantryClass::SpawnParachuted`).
fn hunting(sim: &mut Simulation, id: u64) {
    use crate::sim::mission::{MissionId, MissionType};
    sim.entities_mut_for_test()
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Hunt), 0);
}

/// One think's raiders after `state`.
fn think_once(
    sim: &Simulation,
    rules: &RuleSet,
    tuning: &BrainTuning,
    owner: InternedId,
    state: &mut CommanderState,
) {
    let profiles = model::Profiles::new(sim.interner(), rules);
    think(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        state,
        Dice::new(2),
        true,
    );
}

#[test]
fn landed_paratroopers_by_an_enemy_building_join_the_raiders() {
    let rules = rules();
    let (mut sim, owner, _, _) = arena(&rules);
    let mut state = CommanderState::default();
    let refinery = sim
        .spawn_object("NAREFN", "Americans", 36, 36, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("GACNST", "Americans", 40, 40, 0, &rules)
        .unwrap();
    let near = sim
        .spawn_object("E1", "Russians", 34, 36, 0, &rules)
        .unwrap();
    hunting(&mut sim, near);
    // By the yard rather than the refinery.
    let by_yard = sim
        .spawn_object("E1", "Russians", 40, 38, 0, &rules)
        .unwrap();
    hunting(&mut sim, by_yard);
    // Hunting, but at home: no enemy building near.
    let home = sim
        .spawn_object("E1", "Russians", 12, 12, 0, &rules)
        .unwrap();
    hunting(&mut sim, home);
    // Infantry the army already sent is no paratrooper.
    let sent = sim
        .spawn_object("E1", "Russians", 35, 37, 0, &rules)
        .unwrap();
    hunting(&mut sim, sent);
    state.army.orders.insert(
        sent,
        super::super::army::LastOrder {
            kind: 0,
            target: 0,
            frame: 0,
        },
    );
    // Nor is infantry by the refinery that does not hunt.
    let idle = sim
        .spawn_object("E1", "Russians", 37, 35, 0, &rules)
        .unwrap();
    think_once(&sim, &rules, &tuning(), owner, &mut state);
    assert_eq!(
        state.army.raiders.get(&near),
        Some(&refinery),
        "the paratrooper by the refinery raids it"
    );
    assert_eq!(state.army.raiders.get(&by_yard), Some(&yard));
    assert!(!state.army.raiders.contains_key(&home));
    assert!(!state.army.raiders.contains_key(&sent));
    assert!(!state.army.raiders.contains_key(&idle));
}

#[test]
fn without_raiders_or_para_drops_landed_paratroopers_stay_with_the_army() {
    let rules = rules();
    for tuning in [
        BrainTuning {
            para_drops: false,
            ..tuning()
        },
        BrainTuning {
            multi_tactics: false,
            ..tuning()
        },
    ] {
        let (mut sim, owner, _, _) = arena(&rules);
        let mut state = CommanderState::default();
        sim.spawn_object("NAREFN", "Americans", 36, 36, 0, &rules)
            .unwrap();
        let near = sim
            .spawn_object("E1", "Russians", 34, 36, 0, &rules)
            .unwrap();
        hunting(&mut sim, near);
        think_once(&sim, &rules, &tuning, owner, &mut state);
        assert!(!state.army.raiders.contains_key(&near));
    }
}

/// Where `drop` alone (after the army's think) sends the paradrop `sw` for
/// this army state.
fn drop_with_army(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw: InternedId,
    state: &mut CommanderState,
) -> Option<(u16, u16)> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let tuning = tuning();
    let view = view::View::read(sim, rules, &profiles, owner, false, true).unwrap();
    let mut orders = super::super::army::Orders::new(owner, 0, view.frame);
    let mut log = Vec::new();
    let ready = super::ready_drop(
        sim.interner(),
        sim.houses(),
        sim.ext_modules(),
        sim.super_weapons(),
        rules,
        &tuning,
        owner,
    )?;
    assert_eq!(ready, sw);
    super::drop(
        sim.interner(),
        rules,
        &view,
        &state.memory,
        &profiles,
        &tuning,
        &state.army,
        sw,
        &mut orders,
        &mut log,
    );
    orders
        .groups()
        .iter()
        .flatten()
        .find_map(|env| match env.payload {
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } if sw_type_id == sw => Some((target_rx, target_ry)),
            _ => None,
        })
}

#[test]
fn an_attack_under_way_takes_the_paradrop_to_its_target() {
    let rules = rules();
    let (mut sim, owner, enemy, sw) = arena(&rules);
    // Its wave's tank 12 cells from the target, a building that is not a
    // refinery: only the attack draws the drop there.
    let tank = sim
        .spawn_object("MTNK", "Russians", 28, 28, 0, &rules)
        .unwrap();
    let mut state = CommanderState::default();
    remember(&mut state, &sim, 9003, enemy, "GACNST", (40, 40), true);
    state.army.mode = super::super::army::Mode::Advance;
    state.army.target = Some(9003);
    state.army.wave = vec![tank];
    assert_eq!(
        drop_with_army(&sim, &rules, owner, sw, &mut state),
        Some((40, 40))
    );
    // A wave still far from it (more than 20 cells): at home.
    let mut far = CommanderState::default();
    remember(&mut far, &sim, 9003, enemy, "GACNST", (46, 46), true);
    far.army.mode = super::super::army::Mode::Advance;
    far.army.target = Some(9003);
    far.army.wave = vec![tank];
    assert_eq!(
        drop_with_army(&sim, &rules, owner, sw, &mut far),
        Some(far.army.rally)
    );
    // Anti-aircraft by the target: at home.
    let mut guarded = CommanderState::default();
    remember(&mut guarded, &sim, 9003, enemy, "GACNST", (40, 40), true);
    remember(&mut guarded, &sim, 9004, enemy, "NAFLAK", (42, 40), true);
    guarded.army.mode = super::super::army::Mode::Advance;
    guarded.army.target = Some(9003);
    guarded.army.wave = vec![tank];
    assert_eq!(
        drop_with_army(&sim, &rules, owner, sw, &mut guarded),
        Some(guarded.army.rally)
    );
}

#[test]
fn guards_worth_1000_by_the_refinery_keep_the_paradrop_home() {
    let rules = rules();
    let (sim, owner, enemy, sw) = arena(&rules);
    let mut state = CommanderState::default();
    remember(&mut state, &sim, 9001, enemy, "NAREFN", (36, 36), true);
    // One tank (900): still a chance.
    remember(&mut state, &sim, 9005, enemy, "MTNK", (38, 36), false);
    assert_eq!(
        drop_with_army(&sim, &rules, owner, sw, &mut state.clone()),
        Some((36, 36))
    );
    // Two (1800): guarded.
    remember(&mut state, &sim, 9006, enemy, "MTNK", (36, 38), false);
    assert_eq!(
        drop_with_army(&sim, &rules, owner, sw, &mut state),
        Some(state.army.rally)
    );
}

#[test]
fn the_house_ai_leaves_a_commanders_paradrop_but_not_a_medium_houses() {
    let rules = rules();
    let arms = [HouseDifficulty::Hard, HouseDifficulty::Normal].map(|difficulty| {
        let (mut sim, owner, _, sw) = arena(&rules);
        {
            let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
            house.set_difficulty_for_test(difficulty);
            house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        }
        crate::sim::commander_bridge::fixtures::house_ai_tail_arms(&mut sim, &rules, owner, sw)
    });
    assert_eq!(
        arms,
        [0, 1],
        "VERA AI: the commander drops it; Medium: the House AI"
    );
}

/// The historical commanders (`ParaDrops=no` in `vera_ai.ini`) leave their
/// paradrop to the House AI, as their replays recorded.
#[test]
fn a_historical_commander_leaves_its_paradrop_to_the_house_ai() {
    let rules = rules();
    let (mut sim, owner, _, sw) = arena(&rules);
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    assert_eq!(
        crate::sim::commander_bridge::fixtures::house_ai_tail_arms(&mut sim, &rules, owner, sw),
        1
    );
}


#[test]
fn an_open_rear_yard_beats_a_near_refinery_until_it_gets_air_cover() {
    let rules = rules();
    let (sim, owner, enemy, _) = arena(&rules);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    let mut state = CommanderState::default();
    remember(&mut state, &sim, 60, enemy, "NAREFN", (20, 20), true);
    remember(&mut state, &sim, 61, enemy, "GACNST", (40, 40), true);
    let pick = |s: &CommanderState, openings| super::enemy_target(
        sim.interner(), &rules, &view, &s.memory, &profiles, &s.army, openings,
    ).map(|(cell, _)| cell);
    assert_eq!(pick(&state, false), Some((20, 20)));
    assert_eq!(pick(&state, true), Some((40, 40)));
    state.army.mode = super::Mode::Advance;
    state.army.wave.push(view.own[0].id);
    state.army.target = Some(60);
    remember(&mut state, &sim, 63, enemy, "ARMED", (21, 20), true);
    assert_eq!(pick(&state, true), Some((40, 40)));
    state.memory.objects.remove(&63);
    state.army.wave.clear();
    remember(&mut state, &sim, 62, enemy, "NAFLAK", (38, 40), true);
    assert_eq!(pick(&state, true), Some((20, 20)));
}

#[test]
fn next_gen_drops_avoid_long_range_flak_and_occupied_garrisons() {
    let rules = rules();
    let (sim, owner, enemy, _) = arena(&rules);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    let mut state = CommanderState::default();
    let yard = (20, 20);
    remember(&mut state, &sim, 60, enemy, "GACNST", yard, true);
    // The shipyard costs more than the yard but is never a landing site.
    remember(&mut state, &sim, 61, enemy, "DOCK", (40, 40), true);
    let pick = |s: &CommanderState, next_gen| {
        super::enemy_target(
            sim.interner(),
            &rules,
            &view,
            &s.memory,
            &profiles,
            &s.army,
            next_gen,
        )
        .map(|(cell, _)| cell)
    };
    assert_eq!(pick(&state, true), Some(yard));
    remember(&mut state, &sim, 62, enemy, "LONGAA", (34, 20), true);
    assert_eq!(pick(&state, true), None, "in range beyond ten cells");
    state.memory.objects.get_mut(&62).unwrap().cell = (35, 20);
    assert_eq!(pick(&state, true), Some(yard), "outside the gun's range");
    remember(&mut state, &sim, 63, enemy, "FORT", (20, 30), true);
    assert_eq!(pick(&state, true), Some(yard), "empty garrison");
    state
        .memory
        .objects
        .get_mut(&63)
        .unwrap()
        .cargo
        .push(sim.interner().get("E1").unwrap());
    assert_eq!(pick(&state, true), None, "occupied garrison");
    state.army.mode = super::Mode::Advance;
    state.army.wave.push(view.own[0].id);
    state.army.target = Some(60);
    assert_eq!(
        pick(&state, true),
        None,
        "the garrison also rules out support"
    );
    assert_eq!(pick(&state, false), Some(yard), "previous support rules");
}
