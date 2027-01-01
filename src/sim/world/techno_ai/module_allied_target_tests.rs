//! A bot holding `Forces` may keep its own and allied targets. Other computer
//! houses follow the normal targeting rules, including those a mod controls.

use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_FORCES, Status};

use super::common_body::allied_target_drop_step;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::entity_store::HotRow;
use crate::sim::ext_modules::ModuleSource;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;

/// The attacker, its own house's second tank, the ally's tank and the
/// enemy's tank.
const ATTACKER: u64 = 1;
const OWN: u64 = 2;
const ALLIED: u64 = 3;
const ENEMY: u64 = 4;

fn rules(damage: i32) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=105mm\n\
         [WeaponTypes]\n0=105mm\n\
         [105mm]\nDamage={damage}\nROF=50\nRange=6\nWarhead=AP\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    )))
    .expect("allied-target test rules parse")
}

fn insert_unit(sim: &mut Simulation, id: u64, owner: &str) {
    let owner = sim.interner.intern(owner);
    let type_ref = sim.interner.intern("MTNK");
    let (mut entity, hot): (GameEntity, HotRow) = GameEntity::new_at_frame_zero_for_test(
        id,
        5,
        5,
        0,
        0,
        owner,
        Health::new(300),
        type_ref,
        EntityCategory::Unit,
        0,
        10,
        true,
    );
    entity.set_category_for_test(EntityCategory::Unit);
    sim.substrate.entities.insert_with_hot_for_test(entity, hot);
}

/// Who holds which of Soviet's domains.
#[derive(Debug, Clone, Copy)]
enum Claim {
    /// No module claims anything.
    None,
    /// The mod's module holds these bits (as a "mod AI" seat or a
    /// `ControlDomains` write does).
    Mod(u8),
    /// A bot plays Soviet and holds these bits of its four.
    Bot(u8),
}

/// A computer `Soviet` tank holding `target` (`Cuba` is Soviet's ally,
/// `Allies` its enemy) under `claim`: the target it holds after the
/// allied-target drop step.
fn target_after_drop_step(claim: Claim, human: bool, target: u64) -> Option<TargetKind> {
    step_with_rules(&rules(65), claim, human, target)
}

fn step_with_rules(rules: &RuleSet, claim: Claim, human: bool, target: u64) -> Option<TargetKind> {
    let mut sim = Simulation::new();
    for (id, owner) in [
        (ATTACKER, "Soviet"),
        (OWN, "Soviet"),
        (ALLIED, "Cuba"),
        (ENEMY, "Allies"),
    ] {
        insert_unit(&mut sim, id, owner);
    }
    for (name, human) in [("Soviet", human), ("Cuba", false), ("Allies", false)] {
        let house = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(house, 0, None, human, 0, 10));
    }
    sim.house_alliances_mut_for_test()
        .entry("SOVIET".into())
        .or_default()
        .insert("CUBA".into());
    match claim {
        Claim::None => {}
        Claim::Mod(bits) => {
            assert_eq!(sim.claim_for_test("Soviet", bits, rules), Status::Ok);
        }
        Claim::Bot(bits) => {
            let owner = sim.interner.get("Soviet").expect("Soviet");
            let index = sim.houses.index_of(owner).expect("Soviet's index") as u32;
            assert!(
                sim.ext_modules
                    .claims_mut_for_test()
                    .seat_bot_for_test(index, 0)
            );
            assert_eq!(
                sim.write_module_claim(owner, index, ModuleSource::Bot(0), bits, rules),
                Status::Ok
            );
            assert!(sim.ext_modules.claims().is_bot_house(index as usize));
        }
    }
    let (_, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(ATTACKER)
        .expect("the attacker exists");
    hot.attack_target_mut()
        .set_for_test(Some(TargetKind::Entity(target)));

    let bounds = sim.playfield_bounds();
    allied_target_drop_step(
        bounds,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.ext_modules,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        ATTACKER,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    sim.substrate.entities.attack_target_of(ATTACKER)
}

/// A bot seat's house keeps its own and its ally's objects as targets while
/// the bot holds `Forces`, whatever else it holds. The house drops them with
/// no claim, once the bot hands `Forces` back (every other domain kept), and
/// when the mod's module holds `Forces` or every domain.
#[test]
fn a_bot_holding_forces_keeps_own_and_allied_targets() {
    let others = DOMAIN_ALL as u8 & !(DOMAIN_FORCES as u8);
    let forces = DOMAIN_FORCES as u8;
    let all = DOMAIN_ALL as u8;
    for target in [OWN, ALLIED] {
        for claim in [
            Claim::None,
            Claim::Bot(others),
            Claim::Mod(forces),
            Claim::Mod(all),
        ] {
            assert_eq!(
                target_after_drop_step(claim, false, target),
                None,
                "{claim:?} drops target {target}"
            );
        }
        for claim in [Claim::Bot(forces), Claim::Bot(all)] {
            assert_eq!(
                target_after_drop_step(claim, false, target),
                Some(TargetKind::Entity(target)),
                "{claim:?} keeps target {target}"
            );
        }
    }
}

#[test]
fn an_ares_bot_healer_keeps_friendly_targets_and_drops_enemies() {
    let mut healer = rules(-10);
    healer.set_ares_for_test(true);
    let bot = Claim::Bot(DOMAIN_FORCES as u8);
    for target in [OWN, ALLIED] {
        assert_eq!(
            step_with_rules(&healer, bot, false, target),
            Some(TargetKind::Entity(target))
        );
    }
    assert_eq!(step_with_rules(&healer, bot, false, ENEMY), None);
}

/// The bot changes nothing else: an enemy stays a target for every
/// computer house, and a human house keeps own and allied targets.
#[test]
fn the_bot_leaves_enemy_and_human_targets_alone() {
    for claim in [Claim::None, Claim::Bot(DOMAIN_ALL as u8)] {
        assert_eq!(
            target_after_drop_step(claim, false, ENEMY),
            Some(TargetKind::Entity(ENEMY)),
            "{claim:?} keeps the enemy"
        );
    }
    for target in [OWN, ALLIED] {
        assert_eq!(
            target_after_drop_step(Claim::None, true, target),
            Some(TargetKind::Entity(target)),
            "a human house keeps target {target}"
        );
    }
}
