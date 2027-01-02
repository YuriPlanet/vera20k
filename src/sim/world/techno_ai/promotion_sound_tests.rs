//! Ares promotion sound10046AF0 through the existing Rules/audio and AI owners.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
use std::sync::Arc;

const SOUNDS: &str = "[SoundList]\n0=GlobalVeteran\n1=GlobalElite\n2=HeroVeteran\n3=HeroElite\n";

// This extension fixture has the ordinary retail General section.
// Missing-General global cues have independent stock-reader coverage.
fn scene_rules(sounds: &str) -> (NativeRulesProcessOwner, RuleSet) {
    let root = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nVeteranCombat=1.0\n[Countries]\n0=Americans\n1=Russians\n\
         [AudioVisual]\nUpgradeVeteranSound=GlobalVeteran\nUpgradeEliteSound=GlobalElite\n\
         [InfantryTypes]\n0=HERO\n1=SILENT\n2=DEFAULT\n\
         [HERO]\nStrength=100\nSpeed=4\nPromote.VeteranSound=HeroVeteran\nPromote.EliteSound=HeroElite\n\
         [SILENT]\nStrength=100\nSpeed=4\nPromote.VeteranSound=HeroVeteran\n\
         [DEFAULT]\nStrength=100\nSpeed=4\n",
    );
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        Arc::new(SoundRegistry::from_ini(&IniFile::from_str(sounds))),
        Arc::new(EvaRegistry::from_ini(&IniFile::empty())),
    )
    .unwrap();
    let map = IniFile::from_str(
        "[HERO]\nPromote.VeteranSound=Unknown\nPromote.EliteSound=\n\
         [SILENT]\nPromote.VeteranSound=<none>\n",
    );
    let (rules, ..) = owner
        .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &map)
        .unwrap()
        .into_parts();
    (owner, rules)
}

#[test]
fn promotion_sound_overrides_retain_layers_silence_save_and_bound_catalog_identity() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (owner, rules) = scene_rules(SOUNDS);
    let hero = rules.object("HERO").unwrap();
    assert_eq!(
        hero.promotion_sound_override(false),
        Some(Some("HeroVeteran"))
    );
    assert_eq!(hero.promotion_sound_override(true), Some(Some("HeroElite")));
    assert_eq!(
        rules
            .object("SILENT")
            .unwrap()
            .promotion_sound_override(false),
        Some(None)
    );
    assert_eq!(
        rules
            .object("DEFAULT")
            .unwrap()
            .promotion_sound_override(false),
        None
    );
    let (_, other) = scene_rules(&SOUNDS.replace("3=HeroElite", "3=OtherCue"));
    assert_ne!(
        rules.simulation_config_hash(),
        other.simulation_config_hash(),
        "fixed catalog binding changes the effective override despite identical Rules text"
    );
    let saved = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    let saved = crate::util::save_codec::deserialize(&saved).unwrap();
    let restored = owner.project_saved_scenario_rules(&saved).unwrap();
    for id in ["HERO", "SILENT", "DEFAULT"] {
        for elite in [false, true] {
            assert_eq!(
                rules.object(id).unwrap().promotion_sound_override(elite),
                restored.object(id).unwrap().promotion_sound_override(elite)
            );
        }
    }
}

/// The EVA voice says only "Unit promoted". The promoted object's own interned
/// type is already on the entity at the emit point, so the accessibility row
/// can name it without a second lookup, a coordinate guess, or a translation.
#[test]
fn promotion_event_carries_the_promoted_objects_type() {
    let (_, rules) = scene_rules(SOUNDS);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    let ids: Vec<_> = [("HERO", 10), ("SILENT", 12), ("DEFAULT", 14)]
        .into_iter()
        .map(|(name, x)| {
            sim.spawn_object(name, "Americans", x, 10, 0, &rules)
                .unwrap()
        })
        .collect();
    sim.object_ai_stage(Some(&rules)); // first sampling caches silently
    let _ = sim.take_sound_events_for_test();
    for id in &ids {
        sim.substrate
            .entities
            .get_mut(*id)
            .unwrap()
            .veterancy
            .set_veteran();
    }
    sim.object_ai_stage(Some(&rules));
    let mut types: Vec<_> = sim
        .take_sound_events_for_test()
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::UnitPromoted { type_id, .. } => {
                Some(sim.interner.resolve(*type_id).to_owned())
            }
            _ => None,
        })
        .collect();
    types.sort();
    assert_eq!(types, ["DEFAULT", "HERO", "SILENT"]);
}

/// Phobos `Promote.VeteranAnimation=`/`Promote.EliteAnimation=`: the type
/// list replaces the `[AudioVisual]` fallback per tier; the first sample is
/// silent, a veteran crossing plays the veteran list and an elite crossing
/// plays the elite list, each attached to the promoted object.
#[test]
fn promote_animation_plays_on_rank_crossing_with_type_and_global_lists() {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nPhobos=yes\nVeteranCombat=1.0\n\
         [Countries]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Sides]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Americans]\nSide=Americans\n[Russians]\nSide=Russians\n\
         [Civilian]\nSide=Civilian\n\
         [AudioVisual]\nPromote.VeteranAnimation=GV\nPromote.EliteAnimation=GE\n\
         [InfantryTypes]\n0=GLOBAL\n1=TYPED\n\
         [GLOBAL]\nStrength=100\nSpeed=4\n\
         [TYPED]\nStrength=100\nSpeed=4\n\
         Promote.VeteranAnimation=TV\nPromote.EliteAnimation=TE\n\
         [Animations]\n0=GV\n1=GE\n2=TV\n3=TE\n\
         [GV]\nLoopCount=1\nRate=450\n\
         [GE]\nLoopCount=1\nRate=450\n\
         [TV]\nLoopCount=1\nRate=450\n\
         [TE]\nLoopCount=1\nRate=450\n",
    ))
    .expect("promote animation rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[GV]\nEnd=10\n[GE]\nEnd=10\n[TV]\nEnd=10\n[TE]\nEnd=10\n",
    ));
    for name in ["GV", "GE", "TV", "TE"] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.replace_art_registry_for_test(art);
    assert!(
        !rules.ares(),
        "promotion fixture stays on the stock/Phobos arm"
    );
    assert!(rules.phobos());
    assert_eq!(rules.phobos_promote_globals.veteran_animation, ["GV"]);
    assert_eq!(rules.phobos_promote_globals.elite_animation, ["GE"]);
    assert!(rules.has_anim_type("GV"));
    assert!(rules.has_anim_type("TV"));
    assert!(
        rules
            .object("GLOBAL")
            .unwrap()
            .phobos_promote_veteran_animation
            .is_empty()
    );
    let typed = rules.object("TYPED").unwrap();
    assert_eq!(typed.phobos_promote_veteran_animation, ["TV"]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x50_AA_01);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let global = sim
        .spawn_object("GLOBAL", "Americans", 10, 10, 0, &rules)
        .expect("global unit");
    let typed = sim
        .spawn_object("TYPED", "Americans", 12, 10, 0, &rules)
        .expect("typed unit");
    sim.object_ai_stage(Some(&rules));
    assert_eq!(sim.anims().count(), 0, "first sample stays silent");

    let spawned_for = |sim: &Simulation, owner: u64| -> Vec<String> {
        sim.anims()
            .filter(|(_, anim)| anim.owner_entity() == Some(owner))
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
            .collect()
    };

    for id in [global, typed] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .veterancy
            .set_veteran();
    }
    sim.object_ai_stage(Some(&rules));
    assert_eq!(spawned_for(&sim, global), ["GV"]);
    assert_eq!(spawned_for(&sim, typed), ["TV"]);
    for id in [global, typed] {
        assert!(
            sim.anims()
                .filter(|(_, anim)| anim.owner_entity() == Some(id))
                .all(|(_, anim)| anim.invoker() == Some(id)),
            "SetInvoker(pThis, pThis->Owner) makes the promoted object the anim invoker"
        );
    }

    for id in [global, typed] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .veterancy
            .set_elite();
    }
    sim.object_ai_stage(Some(&rules));
    assert_eq!(spawned_for(&sim, global), ["GV", "GE"]);
    assert_eq!(spawned_for(&sim, typed), ["TV", "TE"]);
}

/// Phobos hooks the Ares promotion call (`Hooks.Ares.cpp:75-80, 531, 667`),
/// so an Ares rank update plays the same tier animation on a sampled crossing.
#[test]
fn promote_animation_plays_on_ares_rank_crossing() {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nAres=yes\nPhobos=yes\nVeteranCombat=1.0\n\
         [Countries]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Sides]\n0=Americans\n1=Russians\n2=Civilian\n\
         [Americans]\nSide=Americans\n[Russians]\nSide=Russians\n\
         [Civilian]\nSide=Civilian\n\
         [AudioVisual]\nPromote.VeteranAnimation=GV\nPromote.EliteAnimation=GE\n\
         [InfantryTypes]\n0=HERO\n\
         [HERO]\nStrength=100\nSpeed=4\n\
         [Animations]\n0=GV\n1=GE\n\
         [GV]\nLoopCount=1\nRate=450\n\
         [GE]\nLoopCount=1\nRate=450\n",
    ))
    .expect("Ares promote animation rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[GV]\nEnd=10\n[GE]\nEnd=10\n",
    ));
    for name in ["GV", "GE"] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.replace_art_registry_for_test(art);
    assert!(rules.ares());
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x50_AB_01);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let hero = sim
        .spawn_object("HERO", "Americans", 10, 10, 0, &rules)
        .expect("hero unit");
    sim.object_ai_stage(Some(&rules));
    assert_eq!(sim.anims().count(), 0, "first sample stays silent");
    let spawned_for = |sim: &Simulation| -> Vec<String> {
        sim.anims()
            .filter(|(_, anim)| anim.owner_entity() == Some(hero))
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
            .collect()
    };
    sim.substrate
        .entities
        .get_mut(hero)
        .unwrap()
        .veterancy
        .set_veteran();
    sim.object_ai_stage(Some(&rules));
    assert_eq!(spawned_for(&sim), ["GV"]);
    sim.substrate
        .entities
        .get_mut(hero)
        .unwrap()
        .veterancy
        .set_elite();
    sim.object_ai_stage(Some(&rules));
    assert_eq!(spawned_for(&sim), ["GV", "GE"]);
}
