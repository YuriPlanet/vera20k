//! Ares3.0 custom-armor records through the existing production consumers.
//! Hook identities and executed cases: rules::armor and its native corpus.
//! These are Rust routing regressions, not a whole-match parity claim.

use super::{EntityDamageEvent, world_fire};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

fn rules(primary: &str, secondary: &str, flags: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[ArmorTypes]\npaper=steel\n\
         [Clear]\nTrack=100%\nBuildable=yes\n\
         [VehicleTypes]\n0=SCORER\n1=TARGET\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [SCORER]\nStrength=300\nArmor=paper\nSpeed=6\nSight=8\n\
         Primary=PRIMARY\nSecondary=SECONDARY\nCanRetaliate=yes\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [TARGET]\nStrength=300\nArmor=paper\nSpeed=6\nSight=8\n\
         Primary=PRIMARY\nSecondary=SECONDARY\nCanRetaliate=yes\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [PRIMARY]\nDamage=101\nROF=30\nRange=6\nProjectile=SHOT\nWarhead=PWH\nOmniFire=yes\n\
         [SECONDARY]\nDamage=101\nROF=30\nRange=6\nProjectile=SHOT\nWarhead=SWH\nOmniFire=yes\n\
         [SHOT]\nInviso=yes\nAG=yes\nAA=no\n\
         [PWH]\nCellSpread=0\nVersus.paper={primary}\n{flags}\n\
         [SWH]\nCellSpread=0\nVersus.paper={secondary}\n{flags}\n"
    )))
    .expect("ordinary custom armor rules")
}

fn scene(rules: &RuleSet) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let scorer = sim
        .spawn_object("SCORER", "Russians", 10, 10, 0, rules)
        .unwrap();
    let target = sim
        .spawn_object("TARGET", "Americans", 12, 10, 0, rules)
        .unwrap();
    assert!(rules.object("TARGET").unwrap().armor_id().index() >= 11);
    (sim, scorer, target)
}

#[test]
fn custom_armor_positive_receive_and_estimate_share_the_effective_record() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("25%", "25%", "");
    let (mut sim, scorer, target) = scene(&rules);
    let weapon = rules.weapon("PRIMARY").unwrap();
    // Complete native GetTotalDamage control:101 * custom25% produces25.
    assert_eq!(
        world_fire::estimated_damage_on(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            scorer,
            target,
            weapon
        ),
        25
    );
    // A real damage emitter interns the selected warhead when building its
    // event; intern_rule_type_ids does not seed warhead identities.
    let warhead_ref = sim.interner.intern(weapon.warhead.as_deref().unwrap());
    let event = EntityDamageEvent::area(
        target,
        101,
        0,
        scorer,
        Some(sim.substrate.entities.get(scorer).unwrap().owner()),
        warhead_ref,
    );
    let resolved = super::receiver_call::resolve_receive_damage(
        &event,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
        &sim.houses,
        &sim.house_alliances,
        false,
        0,
        sim.map.resolved_terrain.as_ref(),
        None,
    )
    .unwrap();
    assert_eq!(resolved.outcome.hp_delta, 25);
}
