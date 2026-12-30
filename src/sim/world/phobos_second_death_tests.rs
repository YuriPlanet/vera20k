//! Phobos `ObjectClass_ReceiveDamage_DyingFix` and
//! `FootClass_ReceiveDamage_DyingFix`: what a hit does to a unit that is
//! already lost but still falling, with the Phobos switch off and on.

use super::{FrameEffects, Simulation};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};

fn rules(phobos: bool) -> RuleSet {
    let phobos = if phobos { "yes" } else { "no" };
    let mut rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nPhobos={phobos}\n\
         [InfantryTypes]\n0=ROCK\n[VehicleTypes]\n0=BALLOON\n[AircraftTypes]\n0=JET\n\
         [BALLOON]\nStrength=150\nArmor=light\nSpeed=4\nPrimary=Gun\nExplodes=yes\n\
         Crashable=yes\nBalloonHover=yes\nExplosion=BOOM\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         [ROCK]\nStrength=150\nArmor=light\nSpeed=9\nPrimary=Gun\nExplodes=yes\n\
         Crashable=yes\nJumpJet=yes\nBalloonHover=yes\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         [JET]\nStrength=150\nArmor=light\nSpeed=8\nPrimary=Gun\nExplodes=yes\n\
         Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\n\
         [Gun]\nDamage=1\nRange=6\nProjectile=Invisible\nWarhead=Blast\n\
         [Invisible]\nInviso=yes\n\
         [Warheads]\n0=Blast\n1=Hit\n\
         [Blast]\nAnimList=BLAST\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .unwrap();
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[BLAST]\nEnd=10\nRate=100\n[BOOM]\nEnd=10\nRate=100\n",
    )));
    rules.bind_anim_frame_count_for_test("BLAST", 10);
    rules.bind_anim_frame_count_for_test("BOOM", 10);
    rules
}

fn hit(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let warhead = sim.interner.intern("Hit");
    let event = EntityDamageEvent::direct_receiver(
        id,
        500,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: true,
        },
    );
    sim.commit_direct_damage_receiver(rules, None, event, &mut FrameEffects::default());
}

/// The explosions on the map once a flyer 750 leptons up is shot down, and
/// after two more hits on the falling wreck.
fn explosions(phobos: bool, kind: &str) -> [usize; 2] {
    let rules = rules(phobos);
    assert_eq!(rules.phobos(), phobos);
    let mut sim = rival_arena(&rules, 31);
    let id = sim
        .spawn_object(kind, "Russians", 10, 16, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(750));
    hit(&mut sim, &rules, id);
    assert!(
        sim.substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.crash.is_crashing()),
        "{kind} falls"
    );
    let first = sim.anims().count();
    hit(&mut sim, &rules, id);
    hit(&mut sim, &rules, id);
    assert!(sim.substrate.entities.is_active(id), "{kind} still falls");
    [first, sim.anims().count()]
}

#[test]
fn a_falling_wreck_explodes_once_only_with_phobos_on() {
    for kind in ["BALLOON", "ROCK", "JET"] {
        let [first, after] = explosions(false, kind);
        assert!(first > 0, "{kind} fires its death weapon");
        assert!(
            after >= first + 2,
            "the original explodes {kind} on every hit: {first} then {after}"
        );
        assert_eq!(explosions(true, kind), [first, first], "Phobos, {kind}");
    }
}
