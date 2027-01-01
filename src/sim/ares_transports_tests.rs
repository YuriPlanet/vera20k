use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;

const RULES: &str = "\
[General]
ThreatPerOccupant=10
[InfantryTypes]
0=INIT
1=E1
2=E2
[VehicleTypes]
0=TRNS
1=OPENT
[BuildingTypes]
0=NABNKR
1=ARMORY
[Guard]
Rate=.030
[INIT]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E2]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[TRNS]
Strength=300
Speed=6
Passengers=3
InitialPayload.Types=E1,E2
InitialPayload.Nums=2
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[OPENT]
Strength=300
Speed=6
Passengers=1
OpenTopped=yes
InitialPayload.Types=E1
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[NABNKR]
Strength=500
TechLevel=1
CanBeOccupied=yes
MaxNumberOccupants=5
InitialPayload.Types=E1,TRNS
InitialPayload.Nums=4
[ARMORY]
Strength=500
Armory=yes
Passengers=5
";

const ART: &str = "[NABNKR]\nFoundation=2x2\n[ARMORY]\nFoundation=2x2\n";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str(ART),
    )
    .expect("transport rules")
}

/// The flat arena with the computer YuriCountry and the human Americans.
fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(0x43C10);
    for (name, side, human) in [("YuriCountry", 2, false), ("Americans", 0, true)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    let _ = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// CreateInitialPayload's Foot arm makes an `OpenTopped=` transport's
/// payload a rider through EnteredOpenTopped (Ares.dll 10043E65 ->
/// 10044880 -> 0x00710470), whose ResetOrdersToGuard (vt+0x3D0 at
/// 0x00710484) gives it Guard before it boards.
#[test]
fn an_open_topped_transport_payload_rides_on_guard() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let mut sim = arena(&rules);
    let transport = spawn(&mut sim, &rules, "OPENT", "Americans", 10, 10);
    let rider = sim
        .substrate
        .entities
        .get(transport)
        .unwrap()
        .passenger_role()
        .cargo()
        .unwrap()
        .passengers()[0];
    let mission = sim.substrate.entities.mission(rider).unwrap();
    assert_eq!(
        mission.current().known(),
        Some(crate::sim::mission::MissionType::Guard)
    );
}

#[test]
fn initial_bunker_garrison_contributes_once_for_early_and_late_openings() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    for visible in [true, false] {
        let mut sim = arena(&rules);
        let player = sim.interner.get("Americans").unwrap();
        let enemy = sim.interner.get("YuriCountry").unwrap();
        if visible {
            // Discovery during footprint placement opens the bunker before
            // its first threat publication. Otherwise the finished spawn
            // opens it after placement.
            sim.session.set_current_house_for_test(Some(player));
            sim.fog = crate::sim::vision::FogState::new(32, 32);
            sim.fog.mark_visible_for_owner(player, 10, 10);
        }
        let before = sim.houses[&enemy].spatial_threat_generation();
        let bunker = spawn(&mut sim, &rules, "NABNKR", "Americans", 10, 10);
        let entities = &sim.substrate.entities;
        assert_eq!(
            entities
                .get(bunker)
                .unwrap()
                .passenger_role()
                .occupants()
                .count(),
            4
        );
        assert_eq!(entities.cached_spatial_threat(bunker), Some(40));
        assert_eq!(
            sim.houses[&enemy]
                .spatial_threat_values_for_test()
                .iter()
                .max(),
            Some(&40),
            "visible during placement: {visible}"
        );
        if visible {
            assert_eq!(sim.houses[&enemy].spatial_threat_generation(), before + 1);
        }
    }
}
