//! Ares firestorm walls through their production owners
//! (`docs/en/ares-firestorm.md`): the House firestorm's wall updates, the
//! passability and sale gates, the burns of Feet and bullets, and the line
//! building of a placed section.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::intern_rule_type_ids;

const RULES: &str = "[Countries]\n0=Americans\n1=Russians\n\
     [BuildingTypes]\n0=FSWALL\n1=TRENCHA\n2=TRENCHB\n\
     [FSWALL]\nStrength=500\nFirestorm.Wall=yes\nGuardRange=4\nTurret=no\nSight=0\n\
     [TRENCHA]\nStrength=300\nIsTrench=Sand\nGuardRange=4\nSight=0\n\
     [TRENCHB]\nStrength=300\nIsTrench=sand\nGuardRange=4\nSight=0\n\
     [InfantryTypes]\n0=E1\n1=CYBORG\n\
     [E1]\nStrength=125\nSight=0\n[CYBORG]\nStrength=125\nSight=0\nIgnoresFirestorm=yes\n\
     [Animations]\n0=FSACT\n1=FSBURN\n\
     [AudioVisual]\nFirestormActiveAnim=FSACT\nFirestormGroundAnim=FSBURN\n\
     [Warheads]\n0=C4WH\n[C4WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
     [CombatDamage]\nC4Warhead=C4WH\n\
     [Projectiles]\n0=SHOT\n[SHOT]\nInviso=yes\n";

fn arena() -> (Simulation, RuleSet) {
    let art = IniFile::from_str(
        "[FSWALL]\nFoundation=1x1\n[TRENCHA]\nFoundation=1x1\n[TRENCHB]\nFoundation=1x1\n\
         [FSACT]\nImage=FSACT\nRate=900\n\
         [FSBURN]\nImage=FSBURN\nRate=900\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    for anim in ["FSACT", "FSBURN"] {
        rules.bind_anim_frame_count_for_test(anim, 8);
    }
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x10013280);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    (sim, rules)
}

fn house(sim: &Simulation, name: &str) -> InternedId {
    sim.interner.get(name).unwrap()
}

/// buildLines (`100113D0`) links an `IsTrench` type to a trench of its own
/// kind (`sameTrench`): the kind names compare case-sensitively, and a
/// firestorm section is no trench.
#[test]
fn a_placed_trench_fills_the_gap_only_to_its_own_kind() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules) = arena();
    let owner = house(&sim, "Americans");
    let count = |sim: &Simulation| {
        sim.substrate
            .entities
            .values()
            .filter(|entity| sim.interner.resolve(entity.type_ref()) == "TRENCHA")
            .count()
    };
    sim.spawn_object("TRENCHA", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let placed = sim
        .spawn_object("TRENCHA", "Americans", 13, 10, 0, &rules)
        .unwrap();
    sim.ares_build_lines(
        placed,
        (13, 10),
        owner,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(count(&sim), 4);

    sim.spawn_object("TRENCHB", "Americans", 10, 20, 0, &rules)
        .unwrap();
    sim.spawn_object("FSWALL", "Americans", 16, 20, 0, &rules)
        .unwrap();
    let unlinked = sim
        .spawn_object("TRENCHA", "Americans", 13, 20, 0, &rules)
        .unwrap();
    sim.ares_build_lines(
        unlinked,
        (13, 20),
        owner,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(
        count(&sim),
        5,
        "another trench kind and a firestorm section"
    );
}

/// GetImageFrameIndex (`10011DB0`, under GetCurrentFrame's hook `0x43EFB3`):
/// an `IsTrench` building off Construction draws frame 0 at any health, not
/// the damaged frame the ordinary frames would give it.
#[test]
fn a_damaged_trench_draws_its_first_frame() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules) = arena();
    let trench = sim
        .spawn_object("TRENCHA", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let object = rules.object("TRENCHA").unwrap();
    let tech_level = sim.object_tech_level(object);
    let stage = sim
        .substrate
        .entities
        .construction_stage_value(trench)
        .unwrap();
    sim.substrate
        .entities
        .health_mut_for_test(trench)
        .unwrap()
        .set_for_test(1);
    let (entity, hot) = sim.substrate.entities.get_with_hot(trench).unwrap();
    assert_eq!(
        crate::sim::building_art::current_body_frame(
            entity,
            hot.health(),
            hot.mission(),
            stage,
            object,
            &rules,
            tech_level,
            sim.substrate.entities.passenger_role(trench).occupants().count(),
        ),
        0
    );
}
