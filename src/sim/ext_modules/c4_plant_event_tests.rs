//! Real C4 plant and expiry paths emit the own-seat errand `ModuleEvent`s.
//!
//! This lives in `vera20k-sim-ext` because installing the recording trigger and
//! inspecting delivery use the extension host; `vera20k-sim-runtime` owns only
//! the raw event seams the production path calls.

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::ext_modules::{ExtModulesSlotExt, SimExtModulesExt, cell_ref};
use crate::sim::ext_state::{ModuleSource, house_ref};
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};
use crate::skirmish_launch::BotSeatPolicy;
use vera20k_wasm_ext::triggers::{
    ACTION_MODULE, ActionDef, ActionTarget, EVENT_C4_EXPLODED, EVENT_C4_PLANTED, EventDef, Repeat,
};
use vera20k_wasm_ext::{ActionParams, SimHost, Status, TriggerDef};

/// Retail's demolition flags and weapons: Tanya's `Secondary=Sapper`, a
/// `CanC4=no` building, and `[CombatDamage] C4Delay=.03`.
const RULES: &str = "\
[InfantryTypes]
0=TANY
1=GHOST
2=E1
[BuildingTypes]
0=GAPILE
1=CAMISC01
[Attack]
Rate=.016
[Hunt]
Rate=.016
[Sabotage]
Rate=.016
[CombatDamage]
C4Warhead=SA
C4Delay=.03
[TANY]
Strength=125
Speed=4
C4=yes
Primary=Pistols
Secondary=Sapper
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[GHOST]
Strength=125
Speed=4
C4=yes
Primary=Pistols
Secondary=Sapper
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[E1]
Strength=125
Speed=4
Primary=Pistols
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[GAPILE]
Strength=500
Armor=wood
[CAMISC01]
Strength=600
CanC4=no
[Pistols]
Damage=10
ROF=20
Range=5
Warhead=SA
[Sapper]
Damage=2500
ROF=100
Range=1.5
Warhead=SA
[SA]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
InfDeath=1
";

const ART: &str = "\
[GAPILE]
Foundation=2x2
[CAMISC01]
Foundation=1x1
";

fn rules() -> RuleSet {
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .expect("C4 plant rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x51A4BF);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test().set_binary_frame_for_test(1);
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

#[test]
fn c4_plant_and_expiry_emit_exact_own_seat_errand_events() {
    let rules = rules();
    let mut sim = arena(&rules);
    let building = spawn(&mut sim, &rules, "GAPILE", "Americans", 16, 10);
    let tanya = spawn(&mut sim, &rules, "TANY", "Russians", 15, 10);
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(16, 10), (17, 10), (16, 11), (17, 11)] {
        sim.fog_mut_for_test()
            .mark_visible_for_owner(russians, x, y);
    }
    assert!(
        sim.ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_with_policy_for_test(0, 0, BotSeatPolicy::StandardPlayer)
    );
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    let recording = |kind, key| TriggerDef {
        house: house_ref(0),
        repeat: Repeat::Repeating,
        difficulty: 7,
        flags: 0,
        decide_key: -1,
        events: vec![EventDef {
            kind,
            op: 0,
            interval: 0,
            id: 0,
            value: 0,
            clauses: Vec::new(),
        }],
        actions: vec![ActionDef {
            kind: ACTION_MODULE,
            target: ActionTarget::Subject,
            params: ActionParams {
                id: key,
                ..ActionParams::default()
            },
            text: String::new(),
        }],
    };
    sim.with_module_host(&rules, source, |host| {
        for (kind, key) in [(EVENT_C4_PLANTED, 981), (EVENT_C4_EXPLODED, 982)] {
            assert_eq!(
                host.trigger_create(&recording(kind, key)).unwrap().1,
                Status::Ok
            );
        }
    });
    sim.c4_stand_in_for_test(tanya, building);
    let planted = sim
        .infantry_per_cell_c4_for_test(tanya, &rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(planted);
    let count = sim.module_triggers_mut().prepare_delivery(source);
    let records = sim.module_triggers_mut().take(source, count);
    let planted = records
        .iter()
        .find(|r| r.kind == EVENT_C4_PLANTED)
        .expect("C4Planted record");
    assert_eq!(
        (
            planted.subject,
            planted.other,
            planted.house,
            planted.cell,
            planted.value,
            planted.value2
        ),
        (
            tanya as i64,
            building as i64,
            house_ref(0),
            cell_ref(16, 10),
            0,
            0
        )
    );
    assert!(planted.id >= 0);
    let delay = rules.c4_delay_frames();
    let frame = sim.session().binary_frame();
    sim.session_mut_for_test()
        .set_binary_frame_for_test(frame.wrapping_add(delay as u32 + 1));
    let mut effects = FrameEffects::empty();
    sim.tick_pending_building_detonation_for_test(building, &rules, None, &mut effects);
    let count = sim.module_triggers_mut().prepare_delivery(source);
    let records = sim.module_triggers_mut().take(source, count);
    let exploded = records
        .iter()
        .find(|r| r.kind == EVENT_C4_EXPLODED)
        .expect("C4Exploded record");
    assert_eq!(
        (
            exploded.subject,
            exploded.other,
            exploded.house,
            exploded.cell,
            exploded.value,
            exploded.value2
        ),
        (
            tanya as i64,
            building as i64,
            house_ref(0),
            cell_ref(16, 10),
            0,
            0
        )
    );
    assert_eq!(exploded.id, planted.id);
}
