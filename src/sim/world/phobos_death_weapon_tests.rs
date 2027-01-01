//! Phobos `TechnoClass_FireDeathWeapon_ProjectileFix`: which explosion a wreck
//! shows where it hits the water, with the Phobos switch off and on.

use super::FrameEffects;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};

/// The animations of the death weapon `kind` fires as it hits the ground.
fn impact(phobos: bool, kind: &str, water: bool) -> Vec<String> {
    let switch = if phobos { "yes" } else { "no" };
    let mut rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nPhobos={switch}\n\
         [Water]\nBuildable=no\nFoot=0%\nTrack=0%\nFloat=100%\nHover=100%\n\
         [VehicleTypes]\n0=BALLOON\n[AircraftTypes]\n0=JET\n\
         [BALLOON]\nStrength=150\nArmor=light\nSpeed=4\nPrimary=Gun\n\
         Crashable=yes\nBalloonHover=yes\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         [JET]\nStrength=150\nArmor=light\nSpeed=8\nPrimary=Gun\n\
         Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\n\
         [Gun]\nDamage=60\nRange=6\nProjectile=Shell\nWarhead=Blast\n\
         [Shell]\nInviso=no\n\
         [CombatDamage]\nSplashList=SPLASH\n[Animations]\n0=LANDEXP\n1=SPLASH\n\
         [Warheads]\n0=Blast\n\
         [Blast]\nConventional=yes\nAnimList=LANDEXP\n\
         Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n"
    )))
    .unwrap();
    assert_eq!(rules.phobos(), phobos);
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[LANDEXP]\nEnd=10\nRate=100\n[SPLASH]\nEnd=10\nRate=100\n",
    )));
    rules.bind_anim_frame_count_for_test("LANDEXP", 10);
    rules.bind_anim_frame_count_for_test("SPLASH", 10);
    let mut sim = rival_arena_with_size(&rules, 7, 20);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object(kind, "Russians", 10, 10, 0, &rules)
        .unwrap();
    if water {
        flood(&mut sim, &rules, 20, [(10, 10)]);
    }
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(0);
    let effects = &mut FrameEffects::default();
    if kind == "JET" {
        sim.fly_crash_impact(id, &rules, None, effects);
    } else {
        sim.jumpjet_crash_impact(id, &rules, None, effects);
    }
    sim.anims()
        .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
        .collect()
}

#[test]
fn a_wreck_splashes_into_water_only_with_phobos_on() {
    for kind in ["JET", "BALLOON"] {
        assert_eq!(impact(false, kind, true), ["LANDEXP"], "original, {kind}");
        assert_eq!(impact(true, kind, true), ["SPLASH"], "Phobos, {kind}");
        for phobos in [false, true] {
            assert_eq!(
                impact(phobos, kind, false),
                ["LANDEXP"],
                "on land, Phobos {phobos}, {kind}"
            );
        }
    }
}
