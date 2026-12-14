//! The commander's answers to enemy aircraft and to its own lost
//! aircraft: the anti-aircraft defense it wants (`AirDefense=`) and the
//! aircraft its airfields stop building (`AirLessons=`).
use super::*;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::vera_commander::view::Remembered;

/// A construction yard and an airfield; a flak cannon and a dearer missile
/// site that hit aircraft, a cheaper pillbox that does not; a jet that
/// reloads at the airfield; the enemy's Kirov-like bomber.
const RULES: &str = "\
[Countries]
0=Americans
1=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[BuildingTypes]
0=NACNST
1=AIRF
2=NAFLAK
3=NASAM
4=PILL
[AircraftTypes]
0=JET
1=ZEP
[Warheads]
0=AP
1=FlakWH
[NACNST]
Strength=1000
Cost=2500
Owner=Americans,Russians
ConstructionYard=yes
Factory=BuildingType
TechLevel=1
[AIRF]
Strength=1000
Cost=1000
Owner=Americans,Russians
Prerequisite=NACNST
Factory=AircraftType
NumberOfDocks=4
AIBuildThis=yes
TechLevel=1
[NAFLAK]
Strength=900
Cost=1000
Owner=Americans,Russians
Prerequisite=NACNST
IsBaseDefense=yes
Primary=FlakGun
TechLevel=1
[NASAM]
Strength=900
Cost=1500
Owner=Americans,Russians
Prerequisite=NACNST
IsBaseDefense=yes
Primary=FlakGun
TechLevel=1
[PILL]
Strength=900
Cost=500
Owner=Americans,Russians
Prerequisite=NACNST
IsBaseDefense=yes
Primary=Gun
TechLevel=1
[JET]
Strength=150
Cost=1200
Speed=14
Ammo=1
AirportBound=yes
Owner=Americans,Russians
Prerequisite=AIRF
Primary=Gun
TechLevel=1
[ZEP]
Strength=2000
Armor=heavy
Cost=2000
Speed=2
Owner=Americans,Russians
Primary=Gun
TechLevel=1
[FlakGun]
Damage=50
ROF=20
Range=8
Projectile=FlakProj
Warhead=FlakWH
[Gun]
Damage=90
ROF=65
Range=6
Projectile=Cannon
Warhead=AP
[Cannon]
AG=yes
[FlakProj]
AA=yes
AG=no
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[FlakWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

struct Base {
    sim: Simulation,
    rules: RuleSet,
    profiles: model::Profiles,
    owner: InternedId,
}

/// The Russians' construction yard and airfield; the Americans are the
/// enemy.
fn base() -> Base {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let mut sim = rival_arena(&rules, 23);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(5_000);
    }
    sim.spawn_object("NACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("AIRF", "Russians", 10, 6, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    Base {
        sim,
        rules,
        profiles,
        owner,
    }
}

impl Base {
    fn index(&self, name: &str) -> i32 {
        self.rules.object(name).unwrap().base_plan_type_index
    }

    /// A commander state that remembers an enemy Kirov over its base.
    fn raided(&self) -> CommanderState {
        let mut state = CommanderState::default();
        state.memory.objects.insert(
            900,
            Remembered {
                owner: self.sim.interner().get("Americans").unwrap(),
                type_id: self.sim.interner().get("ZEP").unwrap(),
                cell: (9, 9),
                hp: 2000,
                seen: 0,
                building: false,
                lost: true,
                cargo: Vec::new(),
            },
        );
        state
    }

    fn think(&self, tuning: &BrainTuning, state: &mut CommanderState) {
        think(
            &self.sim,
            &self.rules,
            &self.profiles,
            tuning,
            self.owner,
            state,
            Dice::new(1),
            true,
        );
    }

    fn view(&self) -> view::View {
        view::View::read(
            &self.sim,
            &self.rules,
            &self.profiles,
            self.owner,
            false,
            false,
        )
        .unwrap()
    }
}

fn tuning(air_defense: bool, air_lessons: bool) -> BrainTuning {
    BrainTuning {
        smart_macro: false,
        air_defense,
        air_lessons,
        ..BrainTuning::default()
    }
}

/// The exact choice: the cheapest base defense that hits aircraft, not a
/// cheaper one that does not; and what the standing ones cost.
#[test]
fn the_wanted_anti_aircraft_defense_is_the_cheapest_that_hits_aircraft() {
    let mut base = base();
    let view = base.view();
    assert_eq!(
        anti_air_defense(&base.sim, &base.rules, &view, &base.profiles),
        Some(base.index("NAFLAK"))
    );
    assert_eq!(anti_air_defenses(&view, &base.profiles), 0);
    base.sim
        .spawn_object("NAFLAK", "Russians", 14, 6, 0, &base.rules)
        .unwrap();
    base.sim
        .spawn_object("PILL", "Russians", 14, 10, 0, &base.rules)
        .unwrap();
    assert_eq!(anti_air_defenses(&base.view(), &base.profiles), 1000);
}

/// Through a commander think: a Kirov remembered over its base makes it
/// want a flak cannon, until its flak outweighs the Kirov; without the key,
/// it never does.
#[test]
fn a_remembered_kirov_over_the_base_wants_a_flak_cannon() {
    let mut base = base();
    let flak = base.index("NAFLAK");
    let mut state = base.raided();
    base.think(&tuning(true, false), &mut state);
    assert_eq!(state.wanted_building, Some(flak));

    let mut off = base.raided();
    base.think(&tuning(false, false), &mut off);
    assert_ne!(off.wanted_building, Some(flak));

    let mut quiet = CommanderState::default();
    base.think(&tuning(true, false), &mut quiet);
    assert_ne!(quiet.wanted_building, Some(flak));

    // One flak cannon ($1,000) is still short of a Kirov ($2,000); two are
    // not.
    base.sim
        .spawn_object("NAFLAK", "Russians", 14, 6, 0, &base.rules)
        .unwrap();
    let mut state = base.raided();
    base.think(&tuning(true, false), &mut state);
    assert_eq!(state.wanted_building, Some(flak));
    base.sim
        .spawn_object("NAFLAK", "Russians", 14, 10, 0, &base.rules)
        .unwrap();
    let mut state = base.raided();
    base.think(&tuning(true, false), &mut state);
    assert_ne!(state.wanted_building, Some(flak));
}

/// Through a commander think: with two places its fliers were lost lately,
/// its airfield builds no new jets; one place, an old loss, or the key off
/// leave the jets on its list.
#[test]
fn two_lost_strikes_lately_stop_new_jets() {
    let base = base();
    let jet = base
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Aircraft, "JET")
        .unwrap();
    let frame = base.sim.session().binary_frame();
    let jets = |air_lessons: bool, marks: &[((u16, u16), u32)]| {
        let mut state = CommanderState::default();
        state.army.drop_fails = marks.to_vec();
        base.think(&tuning(false, air_lessons), &mut state);
        state.plan.aircraft.contains(&jet)
    };
    let two = [((40, 40), frame), ((50, 50), frame)];
    assert!(jets(false, &[]));
    assert!(jets(true, &[]));
    assert!(jets(true, &two[..1]));
    assert!(!jets(true, &two));
    assert!(jets(false, &two));
}
