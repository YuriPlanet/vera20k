use super::Simulation;
use super::alpha_shape_draws;
use crate::rules::alpha_image_assets::AlphaImage;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

/// Phobos `NoAlphaImageOnBuildup`: a building whose mission is
/// `Construction` draws no AlphaImage; every other mission draws it, the
/// BuildingType key overrides the global and `[General] Phobos=no` keeps
/// the key out.
#[test]
fn no_alpha_image_hides_only_the_buildup_glow() {
    let construction =
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Construction);
    for (global, techno, general, phobos, hidden) in [
        ("NoAlphaImageOnBuildup=yes\n", "", "", true, true),
        (
            "NoAlphaImageOnBuildup=yes\n",
            "NoAlphaImageOnBuildup=no\n",
            "",
            true,
            false,
        ),
        ("", "NoAlphaImageOnBuildup=yes\n", "", true, true),
        (
            "NoAlphaImageOnBuildup=yes\n",
            "",
            "Phobos=no\n",
            false,
            false,
        ),
    ] {
        let (mut sim, rules, lamp) = lamp_glow(global, techno, general);
        assert_eq!(
            rules.phobos(),
            phobos,
            "global {global:?} techno {techno:?}"
        );
        if hidden {
            set_mission_for_test(&mut sim, lamp, construction);
            assert!(
                glows(&sim, &rules).is_empty(),
                "global {global:?} techno {techno:?}: no glow while Construction"
            );
        } else {
            set_mission_for_test(&mut sim, lamp, construction);
            assert_eq!(
                glows(&sim, &rules).len(),
                1,
                "global {global:?} techno {techno:?}: the glow stays drawn"
            );
        }
        set_mission_for_test(
            &mut sim,
            lamp,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        );
        assert_eq!(
            glows(&sim, &rules).len(),
            1,
            "global {global:?} techno {techno:?}: Guard draws the glow"
        );
    }
}

fn glows<'a>(sim: &'a Simulation, rules: &'a RuleSet) -> Vec<([i32; 2], &'a str)> {
    alpha_shape_draws(
        &sim.substrate.entities,
        &sim.interner,
        &sim.alpha_shapes,
        sim.session.binary_frame(),
        rules,
    )
    .map(|draw| (draw.origin, draw.image))
    .collect()
}

fn set_mission_for_test(sim: &mut Simulation, id: u64, mission: crate::sim::mission::MissionId) {
    let (_, mut hot) = sim
        .test_parts_mut()
        .substrate
        .entities
        .hot_slot_mut_for_test(id)
        .expect("lamp hot slot");
    hot.mission_mut().set_current_for_test(mission, 0);
}

/// One map-placed `LAMP` with `AlphaImage=GLOW` and the given
/// `[General]`/`[LAMP]` lines.
fn lamp_glow(global: &str, techno: &str, general: &str) -> (Simulation, RuleSet, u64) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nAres=yes\nRadarCombatFlashTime=21\n{general}[AudioVisual]\n{global}\
             [BuildingTypes]\n0=LAMP\n\
             [LAMP]\nAlphaImage=GLOW\nStrength=100\nFoundation=1x1\n{techno}"
    )))
    .expect("rules read");
    rules.supply_alpha_image_for_test(
        "GLOW",
        AlphaImage::for_test([61, 31], [0, 0, 1, 1], vec![254]),
    );
    let entities = crate::map::entities::parse_map_entities(
        &IniFile::from_str(
            "[Structures]\n\
                 0=Americans,LAMP,256,4,4,0,None,0,0,1,0,0,None,None,None,0,0\n",
        ),
        4,
    );
    let mut sim = Simulation::with_seed(5);
    sim.session.set_map_width_for_test(10);
    sim.session.set_map_height_for_test(10);
    sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 10,
        off_fc: 0,
        off_100: 0,
        off_104: 10,
        off_108: 10,
    });
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    assert_eq!(sim.spawn_from_map(&entities, Some(&rules)), 1);
    let lamp = sim
        .substrate
        .entities
        .values()
        .find(|entity| entity.position.rx() == 4)
        .expect("lamp")
        .stable_id();
    (sim, rules, lamp)
}
