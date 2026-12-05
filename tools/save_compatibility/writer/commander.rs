//! Staged inside the historical production module by the fixture writer.

use crate::rules::{ini_parser::IniFile, object_type::ObjectCategory, ruleset::RuleSet};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::production::{FactoryHolder, PRODUCTION_STEPS, ProductionCategory};
use crate::sim::world::{FrameEffects, Simulation};

pub const INI: &str = "[Map]\nTheater=TEMPERATE\n[Basic]\nName=Compatibility\n\
    [General]\nBuildSpeed=1\n[Countries]\n0=Americans\n1=AIHouse\n[AIHouse]\nSide=Nod\n\
    [BuildingTypes]\n0=WEAP\n[WEAP]\nStrength=1000\nFactory=UnitType\nWeaponsFactory=yes\nOwner=AIHouse\nTechLevel=1\n\
    [APC]\nOwner=AIHouse\nTechLevel=1\nCost=900\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n";

pub fn populate(sim: &mut Simulation, rules: &RuleSet, _: &IniFile) {
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.intern("AIHouse");
    let mut house = HouseState::new(owner, 0, None, false, 1_000, 10);
    house.enable_ai_deploy_latches();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, rules, 1, 0);
    house.ai_unit_choices_mut().set(
        UnitChoiceKind::Unit,
        rules
            .type_array_index(ObjectCategory::Vehicle, "APC")
            .unwrap(),
    );
    sim.register_house(house);
    let factory = sim
        .spawn_object("WEAP", "AIHouse", 1, 1, 0, rules)
        .expect("place the commander's war factory on clear ground");
    let saved_frame = sim.session.binary_frame();
    sim.session.set_binary_frame_for_test(1);
    super::factory_ai(sim, rules, factory, None, &mut FrameEffects::default());
    for frame in 2..=saved_frame {
        sim.production
            .edit_factories()
            .step_all(&mut sim.houses, frame);
    }
    sim.session.set_binary_frame_for_test(saved_frame);
    verify(sim, false);
}

pub fn verify(sim: &Simulation, _: bool) {
    let owner = sim.interner.get("AIHouse").unwrap();
    let order = sim
        .production
        .factories()
        .factory(FactoryHolder::House(owner, ProductionCategory::Vehicle))
        .unwrap();
    let product = order.object().unwrap();
    assert!(product.commander_order && product.entity_id.is_some());
    assert_eq!(sim.interner.resolve(product.type_id), "APC");
    assert!((1..PRODUCTION_STEPS).contains(&order.progress()));
    assert!((1..900).contains(&order.balance()));
}
