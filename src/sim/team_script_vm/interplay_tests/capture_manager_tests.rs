//! Team-script tests moved from `sim/capture_manager_tests.rs`.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

const RULES: &str = "\
[General]
AICaptureNormal=75,5,5,15
AICaptureWounded=15,40,40,5
AICaptureLowPower=15,5,75,5
AICaptureLowMoney=15,75,5,5
AICaptureLowMoneyMark=2000
AICaptureWoundedMark=.25
[CombatDamage]
OverloadCount=3,6,10,50
OverloadDamage=0,50,100,500
OverloadFrames=30,60,60,60
ControlledAnimationType=MINDANIM
C4Warhead=Super
[AudioVisual]
YuriMindControlSound=YuriMindControl
MindClearedSound=MindCleared
MasterMindOverloadDeathSound=MasterMindOverloadVoice
[InfantryTypes]
0=YURI
1=E1
2=DOG
[VehicleTypes]
0=MIND
1=HTNK
2=AMCV
3=TRNS
[AircraftTypes]
[BuildingTypes]
0=YAPSYT
1=GAPOWR
2=GACNST
3=BIOR
[Warheads]
0=Controller
1=Super
2=KILLWH
[YURI]
Strength=100
Speed=4
Sight=6
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=MindControl
ImmuneToPsionics=yes
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[DOG]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
ImmuneToPsionics=yes
[MIND]
Strength=500
Speed=4
ROT=5
Sight=6
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=MultipleMindControlTank
ImmuneToPsionics=yes
[HTNK]
Strength=400
Speed=4
[YAPSYT]
Strength=1000
Primary=MultipleMindControlTower
ImmuneToPsionics=yes
[GAPOWR]
Strength=750
ImmuneToPsionics=no
[AMCV]
Strength=1000
Speed=4
DeploysInto=GACNST
[GACNST]
Strength=1000
ConstructionYard=yes
UndeploysInto=AMCV
ImmuneToPsionics=no
[BIOR]
Strength=900
Passengers=5
[TRNS]
Strength=300
Speed=4
Passengers=5
SizeLimit=2
[MindControl]
Damage=1
ROF=200
Range=7
Speed=100
Projectile=PsychicControl
Warhead=Controller
[MultipleMindControlTank]
Damage=3
ROF=10
Range=6
Speed=100
InfiniteMindControl=yes
Projectile=PsychicControl
Warhead=Controller
[MultipleMindControlTower]
Damage=3
ROF=100
Range=7
Projectile=PsychicControl
Warhead=Controller
[PsychicControl]
Inviso=yes
[Controller]
MindControl=yes
Verses=100%,100%,100%,100%,100%,100%,0%,0%,0%,100%,100%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[KILLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Clear]
Buildable=yes
";

const ART: &str = "\
[YAPSYT]
Foundation=2x2
[GACNST]
Foundation=4x4
[BIOR]
Foundation=2x2
[MINDANIM]
LoopCount=-1
Rate=300
[GAPOWR]
Foundation=2x2
Height=3
";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(text),
        &IniFile::from_str(ART),
        &["YuriMindControl", "MindCleared", "MasterMindOverloadVoice"],
    )
    .expect("mind control rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(ART));
    art.bind_anim_frame_count_for_test("MINDANIM", 8);
    rules.replace_art_registry_for_test(art);
    rules
}

/// YuriCountry (computer, side 2), Americans (human, side 0) and Russians
/// (computer, side 1).
fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    for (name, side, human) in [
        ("YuriCountry", 2, false),
        ("Americans", 0, true),
        ("Russians", 1, false),
    ] {
        let id = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn owner(sim: &Simulation, id: u64) -> String {
    let entity = sim.entities().get(id).expect("entity");
    sim.interner().resolve(entity.owner()).to_string()
}

fn victims(sim: &Simulation, controller: u64) -> Vec<u64> {
    sim.entities()
        .get(controller)
        .and_then(|entity| entity.capture_manager())
        .map(|manager| manager.victims_for_test().collect())
        .unwrap_or_default()
}

fn queued_mission(sim: &Simulation, id: u64) -> Option<MissionType> {
    sim.entities().mission(id)?.queued().known()
}

/// A computer's unarmed vehicle in its House's team, captured by a
/// computer's Yuri: leaving the team (`0x004723DF`), it enters its idle
/// mode, whose unarmed arm queues Guard (`0x00738AEA..0x00738B09`), before
/// its fate (`0x004723E4..`), so the fate's Hunt (`0x004725E5`) is queued
/// over that Guard, not under it.
#[test]
fn a_captive_leaving_its_team_hunts_after_its_idle_entry() {
    let mut rules = rules();
    rules.mind_control.ai_capture = std::array::from_fn(|_| vec![0, 0, 0, 100]);
    let mut sim = sim(41);
    crate::sim::team_script_vm::attach(&mut sim);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    let russians = sim.interner_mut_for_test().intern("Russians");
    let script = sim.interner_mut_for_test().intern("RUSSIAN_SCRIPT");
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(russians, script, vec![tank], 0);

    assert!(sim.capture_unit_for_test(
        yuri,
        tank,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));

    assert_eq!(owner(&sim, tank), "YuriCountry");
    assert_eq!(sim.team_script_vm().team_of(tank), None);
    assert_eq!(queued_mission(&sim, tank), Some(MissionType::Hunt));
}

/// `tools/ra2_ai_oracle/mind_control.json`: game.exe's capture
/// (`0x00467FF0`) and release (`0x004681E0`) run natively, replayed in RA2
/// Mode with YuriCountry's Yuri as `H_ctl`, the Russians as `H_victim` and
/// the Americans as `H_prev`: no Scenario draw either way (no
/// DecideUnitFate, though the AICapture tables are set); the previous
/// victim goes home before the target is judged; a captive leaves its team
/// (`Enter_Idle_Mode`) and Guard is queued and commenced; the release only
/// gives the house back.
#[test]
fn ra2_capture_and_release_match_game_exe() {
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/ra2_ai_oracle/mind_control.json",
    ))
    .unwrap();
    let house = |name: &serde_json::Value| match name.as_str().unwrap() {
        "H_ctl" => "YuriCountry",
        "H_victim" => "Russians",
        "H_prev" => "Americans",
        other => panic!("{other}"),
    };
    for row in oracle.as_array().unwrap() {
        let case = row["case"].as_str().unwrap();
        let mut rules = rules();
        rules.set_ra2_for_test(true);
        let mut sim = sim(53);
        crate::sim::team_script_vm::attach(&mut sim);
        let effects = &mut crate::sim::world::FrameEffects::default();
        let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
        let (kind, victim_owner) = match case {
            "capture_fails_immune_but_previous_released" => ("DOG", "Russians"),
            "capture_fails_same_house" => ("HTNK", "YuriCountry"),
            _ => ("HTNK", "Russians"),
        };
        let victim = spawn(&mut sim, &rules, kind, victim_owner, 12, 10);
        if case == "capture_team_member" {
            let russians = sim.interner_mut_for_test().intern("Russians");
            let script = sim.interner_mut_for_test().intern("RUSSIAN_SCRIPT");
            sim.team_script_vm_mut()
                .vm_mut()
                .create_team(russians, script, vec![victim], 0);
        }
        if case == "capture_fails_already_controlled" {
            sim.entities_mut_for_test()
                .get_mut(victim)
                .unwrap()
                .seldom
                .mind_control
                .set_controller_for_test(Some(yuri));
        }
        let prev = (row["previous"] == true).then(|| {
            let prev = spawn(&mut sim, &rules, "E1", "Americans", 10, 12);
            assert!(sim.capture_unit_for_test(yuri, prev, &rules, None, effects));
            prev
        });
        let before = sim.rng_state();
        let captured = sim.capture_unit_for_test(yuri, victim, &rules, None, effects);
        assert_eq!(
            u8::from(captured),
            row["ret"].as_u64().unwrap() as u8,
            "{case}"
        );
        assert_eq!(row["draws"], 0);
        assert_eq!(sim.rng_state(), before, "{case}: no draw");
        if let Some(prev) = prev {
            assert_eq!(owner(&sim, prev), house(&row["previous_owner"]), "{case}");
        }
        assert_eq!(owner(&sim, victim), house(&row["victim_owner"]), "{case}");
        let held = row["held"].as_bool().unwrap();
        assert_eq!(
            victims(&sim, yuri),
            if held { vec![victim] } else { vec![] },
            "{case}"
        );
        let (entity, entity_hot) = sim.entities().get_with_hot(victim).unwrap();
        assert_eq!(
            entity.seldom.mind_control.controller() == Some(yuri),
            row["controlled"].as_bool().unwrap(),
            "{case}"
        );
        assert_eq!(
            sim.team_script_vm().team_of(victim).is_some(),
            row["in_team_after"] == true,
            "{case}"
        );
        if !row["queued_mission"].is_null() {
            // Mission 5 is Guard.
            assert_eq!(row["queued_mission"], 5);
            assert_eq!(
                entity_hot.mission().current().known(),
                Some(MissionType::Guard),
                "{case}"
            );
        }
        let mission = entity_hot.mission().current().known();

        let release = &row["release"];
        let before = sim.rng_state();
        sim.free_all_captures_for_test(yuri, &rules, None, effects);
        assert_eq!(release["draws"], 0);
        assert_eq!(sim.rng_state(), before, "{case}: release draws none");
        assert_eq!(
            owner(&sim, victim),
            house(&release["victim_owner"]),
            "{case}"
        );
        let (entity, entity_hot) = sim.entities().get_with_hot(victim).unwrap();
        assert_eq!(
            entity.seldom.mind_control.controller().is_some(),
            release["controlled"].as_bool().unwrap(),
            "{case}"
        );
        assert_eq!(entity_hot.mission().current().known(), mission, "{case}");
    }
}
