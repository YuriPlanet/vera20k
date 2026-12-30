//! Tests for the Temporal owner. `native_update_corpus` compares against
//! `tools/spatial_oracle/temporal_update.json`, produced by running the
//! original `TemporalClass::Update` under Unicorn; the rest are Rust
//! regression tests of the chain, the releases and the production paths.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::SimSoundEvent;
use crate::sim::world::retain_process_state_for_load;

/// Experience awards an erase gives a Trainable head: the Update's
/// (`0x0071A917`) and Record_The_Kill's; Ares 1004BBC0 replaces the first.
fn erase_awards(rules: &RuleSet) -> usize {
    if rules.ares_form() || rules.pays_temporal_erase_once() {
        1
    } else {
        2
    }
}

const RULES: &str = "\
[General]
WarpAway=WARPAWAY
ChronoSparkle1=CHRONOSK
[CombatDamage]
OpenToppedWarpDistance=7
C4Warhead=Super
[InfantryTypes]
0=CLEG
1=CLEGU
2=CLEG1
3=E1
[VehicleTypes]
0=HTNK
1=BFRT
2=FV
[AircraftTypes]
[BuildingTypes]
0=GAPOWR
1=GACNST
2=YAPOWR
3=GAWEAP
4=NATBNK
[Warheads]
0=ChronoBeam
1=Super
2=AP
[CLEG]
Strength=125
Cost=1500
Speed=4
Sight=6
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=NeutronRifle
ElitePrimary=NeutronRifleE
IFVMode=10
[CLEGU]
Strength=125
Cost=1500
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=CRNeutronRifle
Trainable=no
[CLEG1]
Strength=125
Cost=1500
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=Beam1
[E1]
Strength=125
Cost=200
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=M60
[HTNK]
Strength=400
Cost=900
Speed=4
ROT=5
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Gun
[BFRT]
Strength=300
Speed=4
Passengers=5
SizeLimit=2
OpenTopped=yes
[FV]
Strength=200
Speed=4
Passengers=1
SizeLimit=1
Gunner=yes
[GAPOWR]
Strength=750
Cost=900
Power=100
[GACNST]
Strength=1000
Power=-50
[GAWEAP]
Strength=1000
WeaponsFactory=yes
Factory=UnitType
[NATBNK]
Strength=1000
Bunker=yes
[YAPOWR]
Strength=1000
Power=150
InfantryAbsorb=yes
Passengers=5
SizeLimit=15
[NeutronRifle]
Damage=8
ROF=120
Range=5
Projectile=InvisibleMedium
Warhead=ChronoBeam
[NeutronRifleE]
Damage=16
ROF=120
Range=5
Projectile=InvisibleMedium
Warhead=ChronoBeam
[CRNeutronRifle]
Damage=5
ROF=120
Range=6
Projectile=InvisibleLow
Warhead=ChronoBeam
[Beam1]
Damage=1
ROF=120
Range=5
Projectile=InvisibleMedium
Warhead=ChronoBeam
[M60]
Damage=15
ROF=20
Range=4
Projectile=InvisibleLow
Warhead=AP
[Gun]
Damage=90
ROF=65
Range=5.75
Projectile=InvisibleLow
Warhead=AP
[InvisibleMedium]
Inviso=yes
[InvisibleLow]
Inviso=yes
[ChronoBeam]
Temporal=yes
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

const ART: &str = "\
[GAPOWR]
Foundation=2x2
[GACNST]
Foundation=4x4
[GAWEAP]
Foundation=3x3
[YAPOWR]
Foundation=3x3
[WARPAWAY]
Rate=300
[CHRONOSK]
Rate=150
LoopStart=0
LoopEnd=2
LoopCount=1
";

fn rules() -> RuleSet {
    rules_from(RULES, ART)
}

/// The fixture's rules over an edited copy of [`RULES`].
fn rules_from(text: &str, art_text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(text),
        &IniFile::from_str(art_text),
    )
    .expect("temporal rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(art_text));
    art.bind_anim_frame_count_for_test("WARPAWAY", 20);
    art.bind_anim_frame_count_for_test("CHRONOSK", 3);
    rules.replace_art_registry_for_test(art);
    rules
}

/// Americans (human), Russians and Allies2 (computer).
fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    for (name, side, human) in [
        ("Americans", 0, true),
        ("Russians", 1, false),
        ("Allies2", 0, false),
    ] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.substrate.entities.get(id).expect("entity")
}

fn link(sim: &Simulation, id: u64) -> TemporalLink {
    entity(sim, id)
        .temporal()
        .link()
        .cloned()
        .expect("a Temporal firer")
}

fn head_of(sim: &Simulation, id: u64) -> Option<u64> {
    entity(sim, id).temporal().chain_head()
}

fn erased(sim: &Simulation, id: u64) -> bool {
    !sim.substrate.entities.is_object_alive(id)
}

/// Link the attackers onto `target` in chain order (the first is the head),
/// as the oracle fixture does.
fn chain(
    sim: &mut Simulation,
    rules: &RuleSet,
    target: u64,
    attackers: &[u64],
    warp_remaining: i32,
) {
    for (n, &attacker) in attackers.iter().enumerate() {
        let link = TemporalLink::for_test(
            Some(target),
            n.checked_sub(1).map(|prev| attackers[prev]),
            attackers.get(n + 1).copied(),
            if n == 0 { warp_remaining } else { 0 },
        );
        sim.substrate
            .entities
            .get_mut(attacker)
            .unwrap()
            .temporal_mut()
            .install_link(Box::new(link));
    }
    let (victim, victim_status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(target)
        .unwrap();
    victim
        .temporal_mut()
        .set_head_for_test(attackers.first().copied());
    victim_status.set_warped_out_for_test(!attackers.is_empty());
    sim.substrate
        .set_building_online_for_temporal(target, attackers.is_empty(), rules.ares_form());
}

/// Where [`place`] puts the oracle's origin, so its negative coordinates fit
/// VERA's unsigned cells.
const PLACE_ORIGIN: i32 = 16 * 256;

/// Place an object at an exact lepton coordinate, shifted by [`PLACE_ORIGIN`].
fn place(sim: &mut Simulation, id: u64, coord: [i32; 3]) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    let (x, y) = (coord[0] + PLACE_ORIGIN, coord[1] + PLACE_ORIGIN);
    entity.position.set_rx_for_test((x / 256) as u16);
    entity.position.set_ry_for_test((y / 256) as u16);
    entity
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(x % 256));
    entity
        .position
        .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(y % 256));
    entity.position.set_exact_z_leptons_for_test(Some(coord[2]));
}

fn set_elite(sim: &mut Simulation, id: u64) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity
        .veterancy
        .set_raw_for_test(crate::util::native_x87::NativeF32Bits::from_bits(
            2.0f32.to_bits(),
        ));
}

fn veterancy(sim: &Simulation, id: u64) -> f32 {
    f32::from_bits(entity(sim, id).veterancy.raw().bits())
}

fn put_on_attack(sim: &mut Simulation, id: u64) {
    let now = sim.session.binary_frame();
    let _ = sim
        .substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Attack), now);
}

fn warp_away_anims(sim: &Simulation) -> Vec<AnimWorldCoord> {
    sim.substrate
        .anims
        .iter()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "WARPAWAY")
        .map(|(&id, anim)| {
            assert_eq!(anim.draw_flags(), TEMPORAL_ANIM_DRAW_FLAGS);
            anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.map.resolved_terrain.as_ref(),
                id,
            )
            .unwrap()
        })
        .collect()
}

fn unit_lost_events(sim: &Simulation) -> usize {
    sim.sound_events
        .iter()
        .filter(|event| matches!(event, SimSoundEvent::UnitLost { .. }))
        .count()
}

fn house_stats(sim: &Simulation, house: &str) -> crate::sim::house_state::MatchStatistics {
    let id = sim.interner.get(house).unwrap();
    *sim.houses.get(&id).unwrap().stats()
}

#[derive(serde::Deserialize)]
struct NativeCase {
    input: NativeInput,
    attackers: Vec<NativeNode>,
    events: Vec<serde_json::Value>,
    target_head: String,
    target_warped: u8,
}

#[derive(serde::Deserialize)]
struct NativeInput {
    name: String,
    attackers: Vec<NativeAttacker>,
    warp_remaining: i32,
    target: NativeTarget,
    #[serde(default)]
    corrupt_head: bool,
    #[serde(default)]
    detached: bool,
}

#[derive(serde::Deserialize)]
struct NativeAttacker {
    damage: i32,
    #[serde(default = "trainable_default")]
    trainable: u8,
    #[serde(default)]
    open_topped: u8,
    coords: Option<[i32; 3]>,
}

fn trainable_default() -> u8 {
    1
}

#[derive(serde::Deserialize)]
struct NativeTarget {
    coords: [i32; 3],
    rtti: u8,
}

#[derive(serde::Deserialize)]
struct NativeNode {
    target: String,
    prev: String,
    next: String,
    warp_remaining: i32,
}

/// The oracle's names for a node's pointer fields, over this fixture's ids.
fn native_name(value: Option<u64>, target: u64, attackers: &[u64]) -> String {
    match value {
        None => "0x0".to_string(),
        Some(id) if id == target => "target".to_string(),
        Some(id) => {
            let n = attackers
                .iter()
                .position(|&a| a == id)
                .expect("an attacker");
            format!("temporal{n}")
        }
    }
}

/// `TemporalClass::Update @ 0x0071A760` against the original, case by case:
/// the step (the head's weapon plus SumChainDamage to depth 0x32), the erase
/// at `<= 0` and its callees (the WarpAway coordinate and constructor flags,
/// VeterancyStruct::Add's two costs, the Enter_Idle_Mode calls in order), the
/// no-target erase, the corrupt-head release, and the open-topped release
/// boundary through `Sqrt_Approx` and `ftol` (`distance_3d_leptons`).
///
/// The oracle stubs UnInit, so its chained attackers keep their links after
/// an erase and its `idle` events are the Update's own; VERA's UnInit runs
/// the pointer-expiry forward (`0x0071AB60`, read, not executed), which
/// clears every chained link and idles its owner once before the Update's
/// own idles. Record_The_Kill is stubbed too; VERA's award adds the same
/// `Add(owner cost, target cost)` a second time (the "experience twice").
/// `kill_occupants` (the building erase's `0x004585C0`) and `mark`
/// (presentation) are module residuals.
#[test]
fn native_update_corpus() {
    let cases: Vec<NativeCase> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/temporal_update.json",
    ))
    .unwrap();
    assert_eq!(cases.len(), 29);
    let rules = rules();
    for case in cases {
        let name = case.input.name.as_str();
        let mut sim = sim(7);
        let target_kind = match case.input.target.rtti {
            1 => "HTNK",
            6 => "GAPOWR",
            other => panic!("rtti {other}"),
        };
        let target = spawn(&mut sim, &rules, target_kind, "Americans", 20, 20);
        if case.input.target.rtti == 1 {
            place(&mut sim, target, case.input.target.coords);
        }
        let transport = spawn(&mut sim, &rules, "BFRT", "Russians", 4, 4);
        let mut attackers = Vec::new();
        for (n, attacker) in case.input.attackers.iter().enumerate() {
            let kind = match (attacker.damage, attacker.trainable) {
                (8 | 16, 1) => "CLEG",
                (5, _) => "CLEGU",
                (1, 1) => "CLEG1",
                other => panic!("{name}: no fixture type for {other:?}"),
            };
            let id = spawn(&mut sim, &rules, kind, "Russians", 2 + n as u16 % 20, 2);
            if attacker.damage == 16 {
                set_elite(&mut sim, id);
            }
            if attacker.open_topped == 1 {
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .set_passenger_role_for_test(
                        crate::sim::passenger::PassengerRole::inside_for_test(transport, true),
                    );
            }
            if let Some(coords) = attacker.coords {
                place(&mut sim, id, coords);
            }
            put_on_attack(&mut sim, id);
            attackers.push(id);
        }
        chain(
            &mut sim,
            &rules,
            target,
            &attackers,
            case.input.warp_remaining,
        );
        if case.input.corrupt_head {
            let last = *attackers.last().unwrap();
            let before_last = attackers[attackers.len() - 2];
            let head = attackers[0];
            let set = |sim: &mut Simulation, id: u64, f: &dyn Fn(&mut TemporalLink)| {
                f(sim
                    .substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .temporal_mut()
                    .link_mut()
                    .unwrap());
            };
            set(&mut sim, head, &|link| link.relink_prev(Some(last)));
            set(&mut sim, last, &|link| {
                link.relink_next(Some(head));
                link.relink_prev(None);
            });
            set(&mut sim, before_last, &|link| link.relink_next(None));
        }
        if case.input.detached {
            sim.substrate
                .entities
                .get_mut(attackers[0])
                .unwrap()
                .temporal_mut()
                .link_mut()
                .unwrap()
                .drop_target();
        }
        let kills_before = house_stats(&sim, "Russians");
        let lost_before = unit_lost_events(&sim);
        let head_before = entity(&sim, attackers[0]).clone();
        let _ = take_idle_trace();

        sim.temporal_update_head(
            attackers[0],
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let idle_trace = take_idle_trace();

        let events: Vec<&str> = case
            .events
            .iter()
            .map(|event| event[0].as_str().unwrap())
            .collect();
        let native_erase = events.contains(&"uninit");
        assert_eq!(erased(&sim, target), native_erase, "{name}: erase");
        assert_eq!(
            native_name(head_of(&sim, target), target, &attackers),
            case.target_head,
            "{name}: the target's head"
        );
        assert_eq!(
            entity(&sim, target).temporal().is_warped(),
            case.target_warped == 1,
            "{name}: +0x270"
        );
        for (n, (&attacker, native)) in attackers.iter().zip(&case.attackers).enumerate() {
            let link = link(&sim, attacker);
            assert_eq!(
                link.warp_remaining(),
                native.warp_remaining,
                "{name}: temporal{n} WarpRemaining"
            );
            if native_erase && n > 0 {
                // The UnInit's pointer-expiry forward cleared the chain.
                assert_eq!(
                    (link.target(), link.prev(), link.next()),
                    (None, None, None)
                );
                continue;
            }
            assert_eq!(
                (
                    native_name(link.target(), target, &attackers),
                    native_name(link.prev(), target, &attackers),
                    native_name(link.next(), target, &attackers),
                ),
                (
                    native.target.clone(),
                    native.prev.clone(),
                    native.next.clone()
                ),
                "{name}: temporal{n} links"
            );
        }
        // The erase's callees, in the corpus's terms.
        let anims = warp_away_anims(&sim);
        let native_anim = case.events.iter().find(|event| event[0] == "anim");
        assert_eq!(
            anims.len(),
            usize::from(native_anim.is_some()),
            "{name}: WarpAway"
        );
        if let Some(native_anim) = native_anim {
            // AnimClass(WarpAway, Location, 0, 1, 0x600, 0, 0).
            assert_eq!(
                native_anim[5], TEMPORAL_ANIM_DRAW_FLAGS,
                "{name}: anim flags"
            );
            if case.input.target.rtti == 1 {
                let native_at: [i32; 3] = serde_json::from_value(native_anim[2].clone()).unwrap();
                let at = anims[0];
                assert_eq!(
                    [at.x - PLACE_ORIGIN, at.y - PLACE_ORIGIN, at.z],
                    native_at,
                    "{name}: WarpAway at the target's Location"
                );
            }
        }
        // Update's Enter_Idle_Mode calls, in order. An erase's UnInit first
        // idles every chained attacker through the forward.
        let native_idles: Vec<u64> = case
            .events
            .iter()
            .filter(|event| event[0] == "idle")
            .map(|event| {
                let owner = event[1].as_str().unwrap();
                attackers[owner["owner".len()..].parse::<usize>().unwrap()]
            })
            .collect();
        let own_idles = if native_erase {
            let (forward, own) = idle_trace.split_at(idle_trace.len() - native_idles.len());
            let mut forward = forward.to_vec();
            forward.sort_unstable();
            let mut chained = attackers.clone();
            chained.sort_unstable();
            assert_eq!(forward, chained, "{name}: the forward idles each link once");
            own.to_vec()
        } else {
            idle_trace
        };
        assert_eq!(own_idles, native_idles, "{name}: Enter_Idle_Mode calls");
        if native_erase {
            // VeterancyStruct::Add(owner cost, target cost) in the Update,
            // then Record_The_Kill's own award of the same pair.
            let mut expected = head_before;
            if let Some(add) = case.events.iter().find(|event| event[0] == "veterancy_add") {
                let (owner_cost, target_cost) = (
                    add[2].as_i64().unwrap() as i32,
                    add[3].as_i64().unwrap() as i32,
                );
                for _ in 0..erase_awards(&rules) {
                    expected.veterancy.award_kill(
                        owner_cost,
                        target_cost,
                        true,
                        rules.general.veteran_ratio,
                        rules.general.veteran_cap,
                    );
                }
            }
            assert_eq!(
                veterancy(&sim, attackers[0]),
                f32::from_bits(expected.veterancy.raw().bits()),
                "{name}: VeterancyStruct::Add"
            );
            let kills = house_stats(&sim, "Russians");
            let (unit_kills, building_kills) = (
                kills.units_killed() - kills_before.units_killed(),
                kills.buildings_killed() - kills_before.buildings_killed(),
            );
            assert_eq!(
                (unit_kills, building_kills),
                if target_kind == "HTNK" {
                    (1, 0)
                } else {
                    (0, 1)
                },
                "{name}: Record_The_Kill"
            );
            // Death_Announcement for the human unit owner; a building's
            // +0x3B8 only records a camera cell.
            assert_eq!(
                unit_lost_events(&sim) - lost_before,
                usize::from(target_kind == "HTNK"),
                "{name}: unit lost"
            );
        }
        // Enter_Idle_Mode(0, 1) on an Attack-mission Foot queues Guard.
        for &id in &own_idles {
            assert_eq!(
                sim.substrate.entities.mission(id).unwrap().queued().known(),
                Some(MissionType::Guard),
                "{name}: idle"
            );
        }
    }
}

/// The corpus's open-topped cases through the distance helper alone: native
/// holds at 1793 leptons (`Sqrt_Approx(1793^2)` truncates to 1792) and lets
/// go from 1794.
#[test]
fn native_open_topped_boundary_is_distance_3d() {
    let cases: Vec<NativeCase> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/temporal_update.json",
    ))
    .unwrap();
    let limit = 7 * 256;
    let mut checked = 0;
    for case in cases
        .iter()
        .filter(|case| case.input.name.starts_with("open_topped_"))
    {
        let owner = case.input.attackers[0].coords.unwrap();
        let distance =
            crate::util::native_x87::distance_3d_leptons(case.input.target.coords, owner);
        let released = case.target_head != "temporal0";
        assert_eq!(distance > limit, released, "{}", case.input.name);
        checked += 1;
    }
    assert_eq!(checked, 16);
}

/// The erase's two experience awards price their costs by different Houses:
/// the Update's `Add` takes each type's Cost_Of for its own object's House
/// (`0x0071A952`, `0x0071A968`), Record_The_Kill's takes both for the
/// victim's House (`0x00702D61`), which also prices the kill's score.
#[test]
fn erase_awards_price_each_cost_by_its_house() {
    erase_awards_scene(false);
}

/// NPATCH's single award (issue #2942) under Fix Original Gameplay Bugs
/// without NPatch: the Update's `Add` (`0x0071A917`, no alliance test) is
/// skipped, and Record_The_Kill's award, priced by the victim's House, is
/// the whole payment.
#[test]
fn fix_original_bugs_pays_a_temporal_erase_once() {
    erase_awards_scene(true);
}

fn erase_awards_scene(fix: bool) {
    let mut rules = rules_from(
        &format!(
            "{RULES}[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nCostUnitsMult=.5\n[Russians]\nCostInfantryMult=.5\n"
        ),
        ART,
    );
    rules.general.fix_original_bugs = fix;
    let mut sim = sim(9);
    for house in sim.houses.values_mut() {
        house.project_country_mults(&rules, &sim.interner);
    }
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    chain(&mut sim, &rules, tank, &[cleg], 1);
    let mut expected = entity(&sim, cleg).clone();
    // (legionnaire cost, tank cost): Russian and American Houses, then both
    // American. Ares 1004BBC0 drops the first (the Update's), and its
    // RegisterDestruction AddExperience (1004EE30) prices the recipient by
    // its own House, so the remaining award is again Russian and American.
    let awards = if rules.ares_form() {
        &[(750, 450)][..]
    } else if fix {
        &[(1500, 450)][..]
    } else {
        &[(750, 450), (1500, 450)][..]
    };
    assert_eq!(awards.len(), erase_awards(&rules));
    for &(owner_cost, target_cost) in awards {
        expected.veterancy.award_kill(
            owner_cost,
            target_cost,
            true,
            rules.general.veteran_ratio,
            rules.general.veteran_cap,
        );
    }
    sim.temporal_update_head(
        cleg,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(erased(&sim, tank));
    assert_eq!(
        veterancy(&sim, cleg),
        f32::from_bits(expected.veterancy.raw().bits())
    );
    let russians = sim.interner.get("Russians").unwrap();
    assert_eq!(sim.houses[&russians].economy().score(), 450);
}

/// LetGo: a departing head hands the chain and its progress to the next
/// attacker; a middle attacker unlinks; a lone head frees the target.
#[test]
fn let_go_hands_over_progress_or_frees_the_target() {
    let rules = rules();
    let mut sim = sim(5);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let a = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let b = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 11);
    let c = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    chain(&mut sim, &rules, tank, &[a, b, c], 1234);

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        b,
        rules.ares_form(),
    );
    assert_eq!(
        (link(&sim, a).next(), link(&sim, c).prev()),
        (Some(c), Some(a))
    );
    assert_eq!(link(&sim, b), TemporalLink::default().with_remaining(0));

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        a,
        rules.ares_form(),
    );
    assert_eq!(head_of(&sim, tank), Some(c));
    assert_eq!(link(&sim, c).warp_remaining(), 1234, "progress inherited");
    assert_eq!(link(&sim, c).prev(), None);

    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        c,
        rules.ares_form(),
    );
    assert_eq!(head_of(&sim, tank), None);
    assert!(!sim.substrate.entities.is_warped_out(tank));
}

/// The pointer-expiry forward: an attacker's own death lets go (the chain
/// passes to the next attacker); a target's removal clears every link.
#[test]
fn pointer_expiry_passes_the_chain_on() {
    let rules = rules();
    let mut sim = sim(6);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let a = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let b = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 11);
    chain(&mut sim, &rules, tank, &[a, b], 777);

    sim.uninit_with_rules(a, &rules);
    assert_eq!(head_of(&sim, tank), Some(b));
    assert_eq!(link(&sim, b).warp_remaining(), 777);

    put_on_attack(&mut sim, b);
    sim.uninit_with_rules(tank, &rules);
    assert_eq!(link(&sim, b).target(), None);
    assert_eq!(
        sim.substrate.entities.mission(b).unwrap().queued().known(),
        Some(MissionType::Guard),
        "the target arm idles its attacker"
    );
}

/// Phobos P124 (`TemporalClass_Release_SlaveTargetFix`, `0x0071ADE4`):
/// ClearLinkedList (`0x0071ADE0`) writes through its link's target at
/// `0x0071ADE9`, so a release that walks onto a chain link whose target is
/// already gone (as a slave's can be when it is freed mid-warp) crashes
/// gamemd. Phobos returns from the call there (`0x0071AE47`), so the links
/// past it keep pointing at the released target. VERA's ClearLinkedList
/// skips that link's target write and idle, walks on and clears it.
/// Each chain here is released both ways a release walks it: the house
/// blow-up release (`0x0071AD40`) of a head with the chain after it, through
/// Next, and the Update release (`0x0071A76B`) of a head with the chain
/// before it (a predecessor), through Prev. The target-less links sit at the
/// end, in the middle, and twice in a longer chain. No release panics, the
/// victim is let go, no link outlives the release on any side, and only the
/// links that held the target are idled, in the order the walk unwinds.
/// With the old stop restored (return on a link without a target) the middle
/// chain keeps a link on the victim and fails.
#[test]
fn a_chain_release_walks_past_links_whose_target_is_gone() {
    let rules = rules();
    // The links from the head outward; false marks a link without a target.
    let shapes: [&[bool]; 3] = [
        &[true, false],
        &[true, false, true],
        &[true, false, true, false, true],
    ];
    for shape in shapes {
        for through_prev in [true, false] {
            let case = format!("shape={shape:?} through_prev={through_prev}");
            let mut sim = sim(0x124);
            let victim = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
            let outward: Vec<u64> = (0..shape.len())
                .map(|n| spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10 + n as u16))
                .collect();
            let head = outward[0];
            // Through Next the head is the first link; through Prev (a head
            // with a predecessor) it is the last, its chain behind it.
            let mut order = outward.clone();
            if through_prev {
                order.reverse();
            }
            chain(&mut sim, &rules, victim, &order, 500);
            sim.substrate
                .entities
                .get_mut(victim)
                .unwrap()
                .temporal_mut()
                .warp_under(head);
            for (&attacker, &has_target) in outward.iter().zip(shape) {
                if !has_target {
                    sim.substrate
                        .temporal_link_mut(attacker)
                        .unwrap()
                        .drop_target();
                }
            }
            let targeted = |id: u64| shape[outward.iter().position(|&o| o == id).unwrap()];
            assert!(sim.substrate.entities.is_warped_out(victim), "{case}");
            let _ = take_idle_trace();

            let mut effects = FrameEffects::default();
            if through_prev {
                sim.temporal_update_head(head, &rules, None, &mut effects);
            } else {
                temporal_release_chain_no_idle(&mut sim.substrate, head, &rules, &mut effects);
                sim.apply_call_follow_ups(&rules, &mut effects);
            }

            assert!(!sim.substrate.entities.is_warped_out(victim), "{case}");
            assert_eq!(head_of(&sim, victim), None, "{case}");
            for &attacker in &order {
                assert_eq!(
                    entity(&sim, attacker).temporal().references().next(),
                    None,
                    "{case}: no link of {attacker} outlives the release"
                );
            }
            // The walk idles from the far end back to the head; the house
            // blow-up release never idles its own head.
            let expected: Vec<u64> = outward
                .iter()
                .rev()
                .copied()
                .filter(|&id| targeted(id) && (through_prev || id != head))
                .collect();
            assert_eq!(take_idle_trace(), expected, "{case}");
        }
    }
}

#[test]
fn long_temporal_cycle_releases_on_a_small_stack_in_unwind_order() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut sim = Simulation::with_seed(5);
            let count = 8192;
            let target = count + 1;
            for id in 1..=target {
                sim.substrate.entities.insert(GameEntity::test_default(
                    id,
                    "FIRER",
                    "Americans",
                    3,
                    4,
                ));
            }
            let attackers: Vec<_> = (1..=count).collect();
            let rules = RuleSet::empty_for_test();
            chain(&mut sim, rules, target, &attackers, 10);
            sim.substrate
                .temporal_link_mut(count)
                .unwrap()
                .relink_next(Some(1));
            sim.substrate
                .temporal_link_mut(1)
                .unwrap()
                .relink_prev(Some(count));
            sim.substrate.temporal_link_mut(2).unwrap().drop_target();

            temporal_clear_linked_list(&mut sim.substrate, 1, rules, &mut FrameEffects::default());

            assert_eq!(head_of(&sim, target), None);
            assert!(!sim.substrate.entities.is_warped_out(target));
            for &id in &attackers {
                assert!(entity(&sim, id).temporal().references().next().is_none());
            }
            assert!(
                take_idle_trace()
                    .into_iter()
                    .eq((1..=count).rev().filter(|&id| id != 2))
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn trigger_online_is_independent_of_temporal_and_corrupt_chain_clear_does_not_restore_it() {
    let rules = rules();
    let mut sim = sim(0x6162);
    let building = spawn(&mut sim, &rules, "GACNST", "Americans", 12, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let other = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 12);
    let mut effects = FrameEffects::default();
    assert!(sim.go_building_offline(building, &rules, &mut effects));
    assert!(!sim.substrate.entities.is_warped_out(building));
    sim.temporal_initiate_warp(cleg, Some(building), &rules, None, &mut effects);
    assert!(!entity(&sim, building).building_online());
    assert!(sim.go_building_online(building, &rules, &mut effects));
    assert!(entity(&sim, building).building_online());
    assert!(
        sim.substrate.entities.is_warped_out(building),
        "452260 has no Temporal gate"
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Independent online", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    loaded.resolve_type_handles(&rules);
    assert!(entity(&loaded, building).building_online());
    assert!(loaded.substrate.entities.is_warped_out(building));
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    assert!(
        entity(&sim, building).building_online(),
        "71AC3D forces on without normal callbacks"
    );
    sim.temporal_initiate_warp(cleg, Some(building), &rules, None, &mut effects);
    //71A76B's exceptional head-with-predecessor branch calls71ADE0, which
    //clears278/270 but never calls452210 or writes House dirty flags.
    sim.substrate
        .temporal_link_mut(other)
        .unwrap()
        .warp(building);
    sim.substrate
        .temporal_link_mut(cleg)
        .unwrap()
        .relink_prev(Some(other));
    sim.temporal_update_head(cleg, &rules, None, &mut effects);
    assert!(!sim.substrate.entities.is_warped_out(building));
    assert!(!entity(&sim, building).building_online());
}

/// Issue #2231. `TemporalClass::Update`'s erase clears a bunkered target's
/// bunker: `0x0071AA90` calls `BuildingClass::ClearBunker` (`0x00459470`)
/// when the erased object's bunker link (`+0x2E4`) names a building, before
/// FreeSlaves (`0x0071AA95`). A stock warp never holds an installed unit —
/// the Temporal arm of the detonation (`0x0046946B..0x004694A5`) retargets
/// the firer at its bunker — so the chain is admitted by fixture ([`chain`]);
/// the erase itself is the production head update. After it the walls are
/// down (one walls-down anim and sound), both links clear and the bunker
/// runtime idles; without the call the UnInit safety net clears the links
/// but leaves the walls up.
#[test]
fn erasing_a_bunkered_tank_clears_its_bunker() {
    use crate::sim::docking::bunker_install::{BunkerRuntime, BunkerState};

    let rules = rules();
    let (mut sim, _grid) = arena(11, &rules);
    let bunker = spawn(&mut sim, &rules, "NATBNK", "Americans", 10, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 12, 10);
    if let Some(building) = sim.substrate.entities.get_mut(bunker) {
        building.building.bunker_runtime = Some(BunkerRuntime::idle());
    }
    // Occupied walls, as UpdateBunker's install leaves them.
    crate::sim::docking::bunker_link::install_bunker_link(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.lifecycle_outputs,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        bunker,
        tank,
        &rules,
    );
    crate::sim::docking::bunker_link::emit_bunker_wall_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.bunker_wall_events,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        bunker,
        true,
        &rules,
    );
    assert_eq!(entity(&sim, bunker).bunker.occupant(), Some(tank));
    assert_eq!(
        entity(&sim, tank).bunker.link(),
        crate::sim::docking::bunker_link::BunkerLink::Installed(bunker)
    );
    sim.sound_events.clear_for_test();

    // One step of Damage 8 erases (Strength is not consulted; the chain's
    // remaining warp is the fixture's).
    chain(&mut sim, &rules, tank, &[cleg], 8);
    sim.temporal_update_head(cleg, &rules, None, &mut FrameEffects::default());

    assert!(erased(&sim, tank), "the bunkered tank is erased");
    let building = entity(&sim, bunker);
    assert_eq!(building.bunker.occupant(), None);
    assert_eq!(
        building
            .building
            .bunker_runtime
            .map(|runtime| runtime.state()),
        Some(BunkerState::Idle)
    );
    assert_eq!(
        sim.bunker_wall_events
            .iter()
            .filter(|event| !event.up && event.building_id == bunker)
            .count(),
        1,
        "one walls-down anim on the erase"
    );
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::BunkerWallsDown { .. }))
            .count(),
        1,
        "ClearBunker plays the walls-down sound once"
    );
}

/// GetFireError `0x006FC5D5`: only Temporal shots may hit a warped target.
/// A GI ordered onto the warped tank fires nothing and loses the target; the
/// tank takes no damage.
#[test]
fn only_temporal_fire_reaches_a_warped_target() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(14, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 10);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Russians", 13, 13);
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    // Use the registered human sender for this synthetic cross-House order;
    // keep the actor House AI-controlled and preserve the frame-tail timing.
    let owner = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: gi,
            target_id: tank,
        },
    ));
    for _ in 0..40 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    }
    assert_eq!(head_of(&sim, tank), Some(cleg), "still warped");
    assert_eq!(sim.substrate.entities.health(tank).unwrap().current(), 400);
    assert!(
        sim.substrate
            .entities
            .attack_target_of(gi)
            .is_none_or(|attack| attack != crate::sim::combat::TargetKind::Entity(tank)),
        "the illegal target is dropped"
    );
}

/// A snapshot taken mid-warp restores the chain and the head.
#[test]
fn a_warp_in_progress_survives_a_snapshot() {
    let rules = rules();
    let mut sim = sim(13);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let a = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 10);
    let b = spawn(&mut sim, &rules, "CLEG", "Russians", 10, 11);
    sim.temporal_initiate_warp(
        a,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_initiate_warp(
        b,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.temporal_update_head(
        a,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    // This fixture now supplies native navigation. Load retains its base rows
    // but reconstructs the hierarchy only at the map-authority restore seam.
    // Provide the empty overlay owner that the production seam requires.
    let terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(
        terrain.width(),
        terrain.height(),
    ));
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::empty();
    sim.restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .expect("publish fixture map authority");
    // A load restarts the Scenario stream from Seed0; put the source there too.
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let saved_hash = sim.state_hash();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "temporal", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored
        .restore_after_snapshot_load()
        .expect("temporal links resolve");
    restored.rebuild_caches_after_load(
        terrain,
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .expect("restore fixture map authority and navigation");
    let hash = restored.state_hash();
    assert_eq!(
        hash,
        saved_hash,
        "the admitted load restores the hash; saved owners {:?}; restored owners {:?}",
        sim.hash_owner_diagnostics_for_test(),
        restored.hash_owner_diagnostics_for_test(),
    );
    assert_eq!(
        restored.substrate.entities.get(tank).unwrap().temporal(),
        entity(&sim, tank).temporal()
    );
    assert_eq!(
        restored.substrate.entities.get(a).unwrap().temporal(),
        entity(&sim, a).temporal()
    );
    assert_ne!(
        {
            let mut other = restored;
            crate::sim::world::Simulation::temporal_let_go(
                &mut other.substrate,
                &mut other.houses,
                &mut other.power_states,
                b,
                rules.ares_form(),
            );
            other.state_hash()
        },
        hash,
        "the chain is hashed"
    );
}

/// The freeze's `Set_Destination(0, 1)` ends the Foot's path
/// (`UnitClass::Set_Destination @ 0x00741970` resets the path head), so a
/// tank warped mid-drive and released does not resume its order.
#[test]
fn a_released_mover_does_not_resume_its_order() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(24, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 4, 16);
    let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 4, 26);
    let owner = sim.interner.intern("Americans");
    let step = |sim: &mut Simulation| {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    };
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: tank,
            target_rx: 28,
            target_ry: 16,
        },
    ));
    for _ in 0..40 {
        step(&mut sim);
    }
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(entity(&sim, tank)),
        Some(true),
        "under way"
    );
    sim.temporal_initiate_warp(
        cleg,
        Some(tank),
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    for _ in 0..10 {
        step(&mut sim);
    }
    assert_eq!(
        entity(&sim, tank).navigation.nav_com(),
        None,
        "the order ends"
    );
    let frozen_at = entity(&sim, tank).position.rx();
    crate::sim::world::Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        cleg,
        rules.ares_form(),
    );
    for _ in 0..150 {
        step(&mut sim);
    }
    let tank_entity = entity(&sim, tank);
    assert!(
        crate::sim::movement::motion_query::is_moving(&tank_entity) != Some(true),
        "no order resumed"
    );
    assert!(
        tank_entity.position.rx() <= frozen_at + 1,
        "it finishes at most its current track: {} from {frozen_at}",
        tank_entity.position.rx()
    );
}

#[derive(serde::Deserialize)]
struct NativeWarpCase {
    input: serde_json::Value,
    attackers: Vec<NativeNode>,
    events: Vec<serde_json::Value>,
    target_head: String,
    target_warped: u8,
    other_head: Option<String>,
    other_warped: Option<u8>,
}

/// `TemporalClass::InitiateWarp @ 0x0071AF20` against the original, case by
/// case (`tools/spatial_oracle/temporal_initiate_warp.json`, which also
/// executes CanWarpTarget, LetGo and Contact_With_Whom): `Strength * 10` with
/// its 32-bit wrap, the head and insert-after-head branches, CanWarpTarget's
/// refusals (radio contact slot 0 only, the war factory in the unit's own
/// cell), the warped-attacker refusal, the release of the firer's previous
/// victim even when the new warp is refused or has no Techno, the victim's
/// own release, the harvester and building notices and the building going
/// offline. VERA emits the harvester notice for every house and the app keeps
/// the local owner's; each case runs with its own current House, so Deselect
/// is compared with and without one; the gattling case's
/// UpdateGattlingStage(1) on the victim is compared through its effect (one
/// RateDown step and the loop's release). The spawn kill and FreeAll (read:
/// both run before CanWarpTarget) and Mark are not compared.
#[test]
fn native_initiate_warp_corpus() {
    let cases: Vec<NativeWarpCase> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/temporal_initiate_warp.json",
    ))
    .unwrap();
    assert_eq!(cases.len(), 30);
    for case in cases {
        let input = &case.input;
        let name = input["name"].as_str().unwrap();
        let target_in = &input["target"];
        let flag = |key: &str| {
            target_in.get(key).is_some_and(|value| {
                value.as_bool() == Some(true) || value.as_u64().is_some_and(|n| n != 0)
            })
        };
        let rtti = target_in["rtti"].as_u64().unwrap_or(1);
        let (kind, section) = match rtti {
            1 => ("HTNK", "[HTNK]\n"),
            2 => ("E1", "[E1]\n"),
            6 => ("GAPOWR", "[GAPOWR]\n"),
            other => panic!("{name}: rtti {other}"),
        };
        // Duplicate keys are first-wins, so the case's keys go first.
        let mut keys = format!(
            "Strength={}\n",
            target_in["strength"].as_i64().unwrap_or(400)
        );
        if target_in["warpable"].as_u64() == Some(0) {
            keys.push_str("Warpable=no\n");
        }
        if flag("insignificant") {
            keys.push_str("Insignificant=yes\n");
        }
        if flag("harvester") {
            keys.push_str("Harvester=yes\n");
        }
        if flag("precheck") {
            keys.push_str("UndeploysInto=HTNK\n");
        }
        if flag("gattling") {
            keys.push_str("IsGattling=yes\nRateDown=50\n");
        }
        let mut text = RULES.to_string();
        let at = text.find(section).unwrap() + section.len();
        text.insert_str(at, &keys);
        let art_text = if flag("precheck") && rtti == 6 {
            ART.replace("[GAPOWR]\nFoundation=2x2", "[GAPOWR]\nFoundation=1x1")
        } else {
            ART.to_owned()
        };
        let rules = rules_from(&text, &art_text);

        let mut sim = sim(27);
        // The case's player (`0x00A83D4C`): the local Americans, or none.
        let player = (input["player"].as_bool() != Some(false))
            .then(|| sim.interner.get("Americans").unwrap());
        sim.session.set_current_house_for_test(player);
        let owner = if flag("local") {
            "Americans"
        } else {
            "Allies2"
        };
        let target = spawn(&mut sim, &rules, kind, owner, 20, 20);
        if let Some(factory) = target_in.get("factory") {
            let weapons = factory["weapons_factory"].as_u64().unwrap_or(1) != 0;
            let factory_id = spawn(
                &mut sim,
                &rules,
                if weapons { "GAWEAP" } else { "GAPOWR" },
                "Allies2",
                26,
                26,
            );
            if factory["in_cell"].as_bool().unwrap_or(true) {
                // Supplied native caller input: factory over the target's cell.
                // Relocation must migrate its actual Mark lists as well as pose.
                assert!(sim.unmark_entity_remove(
                    factory_id,
                    crate::sim::world::UninitContext::new(&rules)
                ));
                let building = sim.substrate.entities.get_mut(factory_id).unwrap();
                building.position.set_rx_for_test(19);
                building.position.set_ry_for_test(19);
                assert!(
                    sim.mark_entity_put(factory_id, crate::sim::world::UninitContext::new(&rules))
                );
            }
            let contacts = &mut sim
                .substrate
                .entities
                .get_mut(target)
                .unwrap()
                .seldom
                .radio_contacts;
            contacts.set_capacity(2);
            let slot = factory["slot"].as_u64().unwrap_or(0) as usize;
            for _ in 0..slot {
                contacts.insert(u64::MAX);
            }
            contacts.insert(factory_id);
            contacts.remove(u64::MAX);
            assert_eq!(contacts.slot(slot), Some(factory_id));
        }
        if flag("iron_curtain") {
            let frame = sim.session.binary_frame();
            crate::sim::superweapon::invulnerability::apply_invulnerability(
                sim.substrate.entities.get_mut(target).unwrap(),
                frame,
                100,
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
            );
        }
        let attacker_count = input["attackers"].as_array().map_or(1, Vec::len);
        let attackers: Vec<u64> = (0..attacker_count)
            .map(|n| spawn(&mut sim, &rules, "CLEG", "Russians", 2 + n as u16, 2))
            .collect();
        if input["attackers"][0]["warped"].as_bool() == Some(true) {
            let (attacker, attacker_status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(attackers[0])
                .unwrap();
            attacker.temporal_mut().warp_under(u64::MAX);
            attacker_status.set_warped_out_for_test(true);
        }
        if let Some(order) = input["chain"].as_array() {
            let order: Vec<u64> = order
                .iter()
                .map(|n| attackers[n.as_u64().unwrap() as usize])
                .collect();
            chain(&mut sim, &rules, target, &order, 777);
        }
        let other = spawn(&mut sim, &rules, "HTNK", "Allies2", 26, 20);
        if input["previous_victim"].as_bool() == Some(true) {
            chain(&mut sim, &rules, other, &[attackers[0]], 1234);
        }
        if input["victim_warping"].as_bool() == Some(true) {
            sim.substrate
                .entities
                .get_mut(target)
                .unwrap()
                .temporal_mut()
                .install_link(Box::default());
            chain(&mut sim, &rules, other, &[target], 555);
        }
        sim.substrate.entities.set_selected_for_test(target, true);
        if flag("gattling") {
            // Spun up with its loop playing, so one decay tick shows.
            let spun_up = crate::sim::combat::gattling::GattlingState::from_fields(0, 100, true);
            sim.substrate.entities.set_gattling(target, spun_up);
        }
        let notices_before = sim.sound_events.len();

        let shot = (input["null_target"].as_bool() != Some(true)).then_some(target);
        sim.temporal_initiate_warp(
            attackers[0],
            shot,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );

        let label = |value: Option<u64>| native_name(value, target, &attackers);
        assert_eq!(
            label(head_of(&sim, target)),
            case.target_head,
            "{name}: head"
        );
        assert_eq!(
            entity(&sim, target).temporal().is_warped(),
            case.target_warped == 1,
            "{name}: +0x270"
        );
        for (n, native) in case.attackers.iter().enumerate() {
            let link = link(&sim, attackers[n]);
            assert_eq!(
                (label(link.target()), label(link.prev()), label(link.next())),
                (
                    native.target.clone(),
                    native.prev.clone(),
                    native.next.clone()
                ),
                "{name}: temporal{n} links"
            );
            // Ares TemporalClass_Fire_HealthFactor (10053C20) gives a new
            // head at least 1; the native 0 is the zero-Strength target's.
            let expected = if rules.ares_form()
                && n == 0
                && link.target() == Some(target)
                && head_of(&sim, target) == Some(attackers[0])
                && native.warp_remaining < 1
            {
                1
            } else {
                native.warp_remaining
            };
            assert_eq!(
                link.warp_remaining(),
                expected,
                "{name}: temporal{n} WarpRemaining"
            );
        }
        if let (Some(head), Some(warped)) = (&case.other_head, case.other_warped) {
            assert_eq!(
                head == "0x0",
                head_of(&sim, other).is_none(),
                "{name}: other head"
            );
            assert_eq!(
                entity(&sim, other).temporal().is_warped(),
                warped == 1,
                "{name}"
            );
        }
        let native = |kind: &str| case.events.iter().any(|event| event[0] == kind);
        // `0x0071B10B`: UpdateGattlingStage(1) on the victim, the original's
        // only tick count here: RateDown 50 takes the spin from 100 to 50 and
        // releases the loop.
        let gattling = *sim.substrate.entities.gattling(target);
        let released = sim.sound_events[notices_before..].iter().any(|event| {
            matches!(event, SimSoundEvent::GattlingLoopRelease { owner }
                if *owner == crate::sim::combat::gattling::gattling_sound_owner(target))
        });
        assert_eq!(
            (gattling.value() == 50, released),
            (native("gattling"), native("gattling")),
            "{name}: UpdateGattlingStage(1)"
        );
        assert!(
            case.events
                .iter()
                .filter(|event| event[0] == "gattling")
                .all(|event| event[1] == "target" && event[2] == 1),
            "{name}: the original decays the victim by one tick"
        );
        assert_eq!(
            !sim.substrate.entities.hot_of(target).unwrap().is_selected(),
            native("deselect"),
            "{name}: Deselect"
        );
        if rtti == 6 {
            assert_eq!(
                !entity(&sim, target).building_online(),
                native("building_offline"),
                "{name}: the online latch"
            );
        }
        let notices: Vec<bool> = sim.sound_events[notices_before..]
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::UnderAttack { miner, .. } => Some(*miner),
                _ => None,
            })
            .collect();
        assert_eq!(
            notices.contains(&false),
            native("notify_under_attack"),
            "{name}: NotifyUnderAttack"
        );
        assert_eq!(
            notices.contains(&true) && flag("local"),
            native("radar_event"),
            "{name}: the harvester alert"
        );
    }
}

/// Original71AF20 -> House4F93E0 -> LetGo71ABC0, including the deployed
/// miner subtype that the old InitiateWarp corpus's Notify sink cannot see.
/// The native input packet supplies type fields and a settled component
/// boundary; the app regression separately fires the stock weapon through
/// ordinary frames. Compare client radar requests here, including a rejected
/// request, rather than implementing another radar/EVA admission algorithm.
/// Native Mark/Deselect sinks and animation-empty pause/resume do not prove
/// rendering, and native's unused Temporal+2C timer has no Rust counterpart.
#[test]
fn native_first_head_building_warning_and_release_corpus() {
    use crate::sim::power_system::PowerState;
    use crate::sim::radar::RadarEventRequest;
    use crate::sim::rng::SimRng;
    use serde_json::json;

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/temporal_house_notice.json",
    ))
    .unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 11);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let stock = retail.rules.object("YAREFN").unwrap();
    let stock_native = &corpus["retail"]["yarefn"];
    assert_eq!(
        stock.strength,
        stock_native["strength"].as_i64().unwrap() as i32
    );
    assert_eq!(
        stock.undeploys_into.as_deref(),
        stock_native["undeploys_into"].as_str()
    );
    assert_eq!(
        stock.resource_gatherer,
        stock_native["resource_gatherer"].as_bool().unwrap()
    );
    assert_eq!(
        stock.insignificant,
        stock_native["insignificant"].as_bool().unwrap()
    );
    assert_eq!(stock.warpable, stock_native["warpable"].as_bool().unwrap());
    assert_eq!(
        stock.foundation,
        stock_native["foundation"].as_str().unwrap()
    );

    let mut phase_count = 0;
    for case in cases {
        let input = &case["input"];
        let name = input["name"].as_str().unwrap();
        let fields = &input["target_type"];
        let yes = |key: &str| {
            if fields[key].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            }
        };
        let mut keys = format!(
            "Strength={}\nResourceGatherer={}\nInsignificant={}\nWarpable={}\n",
            fields["strength"].as_i64().unwrap(),
            yes("resource_gatherer"),
            yes("insignificant"),
            yes("warpable"),
        );
        if let Some(undeployer) = fields["undeploys_into"].as_str() {
            keys.push_str(&format!("UndeploysInto={undeployer}\n"));
        }
        let mut text = RULES.replace("2=FV\n", "2=FV\n3=SMIN\n");
        let at = text.find("[GAPOWR]\n").unwrap() + "[GAPOWR]\n".len();
        text.insert_str(at, &keys);
        let art = ART.replace(
            "[GAPOWR]\nFoundation=2x2",
            &format!(
                "[GAPOWR]\nFoundation={}",
                fields["foundation"].as_str().unwrap()
            ),
        );
        let rules = rules_from(&text, &art);
        let mut sim = sim(input["rng_seed"].as_u64().unwrap());
        let local = sim.intern("Americans");
        let remote = sim.intern("Allies2");
        let owner = if input["target"]["local"].as_bool().unwrap() {
            local
        } else {
            remote
        };
        sim.session.set_current_house_for_test(Some(local));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["game_mode"].as_i64().unwrap() != 0,
            ),
        );
        if input["allied"].as_bool() == Some(true) {
            sim.house_alliances_mut_for_test()
                .entry("ALLIES2".into())
                .or_default()
                .insert("AMERICANS".into());
        }
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_multiplay_passive_for_test(input["passive"].as_bool() == Some(true));
        let owner_name = sim.interner.resolve(owner).to_owned();
        // Native Location5248,5248 is cell20's centre; a 2x2 Building's
        // original GetCoords adds its centre and requests radar at21,21.
        let target = spawn(&mut sim, &rules, "GAPOWR", &owner_name, 20, 20);
        let attackers: Vec<_> = (0..input["attackers"].as_array().map_or(1, Vec::len))
            .map(|n| spawn(&mut sim, &rules, "CLEG", "Russians", 2 + n as u16, 2))
            .collect();
        if let Some(order) = input["chain"].as_array() {
            let order: Vec<_> = order
                .iter()
                .map(|n| attackers[n.as_u64().unwrap() as usize])
                .collect();
            chain(&mut sim, &rules, target, &order, 777);
        }
        for house in [local, remote] {
            sim.houses.get_mut(&house).unwrap().take_tech_recheck();
            sim.power_states
                .map_mut_for_test()
                .insert(house, PowerState::settled_for_test());
        }
        let timer = &input["timer_priors"];
        for id in [target, attackers[0]] {
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .write_dispatch_epilogue(
                    timer[0].as_i64().unwrap() as i32,
                    timer[2].as_i64().unwrap() as i32,
                );
        }
        // Match native's declared post-construction seed boundary once;
        // never reset the streams between start and either release.
        let seed = input["rng_seed"].as_u64().unwrap();
        sim.scenario_rng = SimRng::new(seed);
        sim.main_rng = SimRng::new(seed);
        sim.mapgen_rng = SimRng::new(seed);
        sim.session
            .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
        sim.sound_events.clear_for_test();

        for phase in case["phases"].as_array().unwrap() {
            let phase_name = phase["name"].as_str().unwrap();
            match phase_name {
                "before" => {}
                "start" => sim.temporal_initiate_warp(
                    attackers[0],
                    Some(target),
                    &rules,
                    None,
                    &mut FrameEffects::default(),
                ),
                "release_firer" => crate::sim::world::Simulation::temporal_let_go(
                    &mut sim.substrate,
                    &mut sim.houses,
                    &mut sim.power_states,
                    attackers[0],
                    rules.ares_form(),
                ),
                "release_original_head" => crate::sim::world::Simulation::temporal_let_go(
                    &mut sim.substrate,
                    &mut sim.houses,
                    &mut sim.power_states,
                    attackers[1],
                    rules.ares_form(),
                ),
                other => panic!("{name}: unknown native phase {other}"),
            }
            let state = &phase["state"];
            let (victim, victim_status) = sim.substrate.entities.get_with_status(target).unwrap();
            assert_eq!(
                native_name(head_of(&sim, target), target, &attackers),
                state["target_head"].as_str().unwrap(),
                "{name}/{phase_name}: head"
            );
            assert_eq!(
                victim_status.is_warped_out(),
                state["target_warped"].as_i64().unwrap() != 0,
                "{name}/{phase_name}: warped"
            );
            assert_eq!(
                victim.building_online(),
                state["target_online"].as_i64().unwrap() != 0,
                "{name}/{phase_name}: online"
            );
            for (n, node) in state["attackers"].as_array().unwrap().iter().enumerate() {
                let link = link(&sim, attackers[n]);
                for (key, value) in [
                    ("target", link.target()),
                    ("prev", link.prev()),
                    ("next", link.next()),
                ] {
                    assert_eq!(
                        native_name(value, target, &attackers),
                        node[key].as_str().unwrap(),
                        "{name}/{phase_name}/temporal{n}: {key}"
                    );
                }
                assert_eq!(
                    link.warp_remaining(),
                    node["warp_remaining"].as_i64().unwrap() as i32,
                    "{name}/{phase_name}/temporal{n}: remaining"
                );
            }
            for (alias, house) in [("local_house", local), ("target_house", remote)] {
                assert_eq!(
                    json!({
                        "power_recheck": u8::from(sim.power_states[&house].power_recheck_for_test()),
                        "tech_recheck": u8::from(sim.houses[&house].tech_recheck_pending()),
                    }),
                    state["houses"][alias],
                    "{name}/{phase_name}: {alias}"
                );
            }
            for (alias, id) in [
                ("target_dispatch", target),
                ("firer_dispatch", attackers[0]),
            ] {
                let timer = sim.substrate.entities.mission(id).unwrap().dispatch_timer();
                assert_eq!(
                    json!([timer.start_frame(), 0, timer.delay()]),
                    state["timers"][alias],
                    "{name}/{phase_name}: {alias}"
                );
            }
            assert!(phase["timer_writes"].as_array().unwrap().is_empty());
            for (alias, actual) in [
                ("scenario", sim.scenario_rng.native_state_hex()),
                ("main", sim.main_rng.native_state_hex()),
                ("mapgen", sim.mapgen_rng.native_state_hex()),
            ] {
                assert_eq!(
                    actual,
                    state["rng"][alias].as_str().unwrap(),
                    "{name}/{phase_name}: full {alias} RNG"
                );
            }
            let events = phase["events"].as_array().unwrap();
            assert_eq!(
                sim.sound_events
                    .iter()
                    .any(|event| matches!(event, SimSoundEvent::UnderAttack { .. })),
                events.iter().any(|event| event[0] == "notify_under_attack"),
                "{name}/{phase_name}: notify admission"
            );
            let requests: Vec<RadarEventRequest> = sim
                .sound_events
                .take_for_test()
                .into_iter()
                .filter_map(|event| match event {
                    SimSoundEvent::UnderAttack { owner, radar, .. }
                    | SimSoundEvent::AllyUnderAttack { owner, radar }
                        if owner == local =>
                    {
                        Some(radar)
                    }
                    _ => None,
                })
                .collect();
            let actual: Vec<_> = requests
                .iter()
                .map(|request| {
                    json!([
                        "radar_event",
                        request.event_type as u8,
                        request.rx,
                        request.ry
                    ])
                })
                .collect();
            let expected: Vec<_> = events
                .iter()
                .filter(|event| event[0] == "radar_event")
                .cloned()
                .collect();
            assert_eq!(
                actual, expected,
                "{name}/{phase_name}: local client requests"
            );
            phase_count += 1;
        }
    }
    assert_eq!(phase_count, 34);
}

fn phobos_temporal_rules(general: &str, global: &str, warhead: &str) -> RuleSet {
    let mut text = RULES.replace("[General]\n", &format!("[General]\n{general}\n"));
    text = text.replace("[CombatDamage]\n", &format!("[CombatDamage]\n{global}\n"));
    text = text.replace(
        "[ChronoBeam]\nTemporal=yes\n",
        &format!("[ChronoBeam]\nTemporal=yes\n{warhead}\n"),
    );
    text = text.replace("[HTNK]\nStrength=400", "[HTNK]\nArmor=heavy\nStrength=400");
    text = text.replace(
        "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%\n[Super]",
        "Verses=100%,100%,100%,100%,100%,50%,100%,100%,100%,100%,0%\n[Super]",
    );
    rules_from(&text, ART)
}

/// The per-step damage an attacker chain deals to a target: the head's own
/// raw weapon damage plus the helper chain returned by `0x71AB10`.
fn temporal_chain_step(
    rules: &RuleSet,
    target_kind: &str,
    firepower: f64,
    armor: f64,
    prone: bool,
    deployed: bool,
) -> i32 {
    let mut sim = sim(0x7E3);
    let target = spawn(&mut sim, rules, target_kind, "Americans", 20, 20);
    let head = spawn(&mut sim, rules, "CLEG", "Russians", 2, 2);
    let helper_id = spawn(&mut sim, rules, "CLEGU", "Allies2", 3, 2);
    let helper = sim.substrate.entities.get_mut(helper_id).unwrap();
    helper
        .seldom
        .crate_multipliers
        .set_firepower_multiplier_for_test(crate::util::native_x87::NativeF64Bits::from_bits(
            firepower.to_bits(),
        ));
    let target_entity = sim.substrate.entities.get_mut(target).unwrap();
    target_entity
        .seldom
        .crate_multipliers
        .set_armor_multiplier_for_test(crate::util::native_x87::NativeF64Bits::from_bits(
            armor.to_bits(),
        ));
    if prone {
        target_entity
            .infantry
            .as_mut()
            .unwrap()
            .set_is_prone_for_test(true);
    }
    if deployed {
        target_entity
            .mission_leaf
            .set_infantry_doing_verified(28)
            .unwrap();
    }
    chain(&mut sim, rules, target, &[head, helper_id], 1000);
    sim.temporal_update_head(
        head,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let remaining = link(&sim, head).warp_remaining();
    1000 - remaining
}

#[test]
fn phobos_temporal_chain_applies_versus_and_multiplier_to_helpers_only() {
    let stock = phobos_temporal_rules("", "", "");
    assert!(!stock.phobos());
    assert_eq!(
        temporal_chain_step(&stock, "HTNK", 3.0, 4.0, false, false),
        13,
        "stock Temporal uses raw head + helper damage"
    );

    let flags = [
        ("Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no", 13),
        ("Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=no", 10),
        ("Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=yes", 11),
        ("Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes", 9),
    ];
    for (global, expected) in flags {
        let rules = phobos_temporal_rules("Phobos=yes", global, "");
        assert!(rules.phobos());
        assert_eq!(
            temporal_chain_step(&rules, "HTNK", 3.0, 4.0, false, false),
            expected,
            "{global}"
        );
    }

    let per_warhead_off = phobos_temporal_rules(
        "Phobos=yes",
        "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes",
        "Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no",
    );
    assert_eq!(
        temporal_chain_step(&per_warhead_off, "HTNK", 3.0, 4.0, false, false),
        13,
        "warhead overrides suppress both global flags"
    );
    let per_warhead_on = phobos_temporal_rules(
        "Phobos=yes",
        "Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no",
        "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes",
    );
    assert_eq!(
        temporal_chain_step(&per_warhead_on, "HTNK", 3.0, 4.0, false, false),
        9,
        "warhead overrides enable both flags"
    );
}

#[test]
fn phobos_temporal_chain_applies_prone_and_deployed_warhead_damage() {
    let prone = phobos_temporal_rules(
        "Phobos=yes",
        "Temporal.ApplyVersus=no",
        "Temporal.ApplyVersus=yes\nProneDamage=50%",
    );
    assert_eq!(
        temporal_chain_step(&prone, "E1", 1.0, 1.0, true, false),
        10,
        "ProneDamage scales a prone infantry helper hit: 8 + 5 * 50%"
    );
    let deployed = phobos_temporal_rules(
        "Phobos=yes",
        "Temporal.ApplyVersus=no",
        "Temporal.ApplyVersus=yes\nDamage.Deployed=200%",
    );
    assert_eq!(
        temporal_chain_step(&deployed, "E1", 1.0, 1.0, false, true),
        18,
        "Damage.Deployed scales a deployed infantry helper hit: 8 + 5 * 200%"
    );
}

fn temporal_chain_with_helpers(rules: &RuleSet, helpers: usize) -> i32 {
    let mut sim = sim(0x7E3);
    let target = spawn(&mut sim, rules, "HTNK", "Americans", 20, 20);
    let head = spawn(&mut sim, rules, "CLEG", "Russians", 2, 2);
    let mut attackers = vec![head];
    for index in 0..helpers {
        let rx = 3 + (index % 16) as u16;
        let ry = 2 + (index / 16) as u16;
        attackers.push(spawn(&mut sim, rules, "CLEGU", "Allies2", rx, ry));
    }
    chain(&mut sim, rules, target, &attackers, 1000);
    sim.temporal_update_head(
        head,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    1000 - link(&sim, head).warp_remaining()
}

#[test]
fn phobos_temporal_chain_stops_after_fifty_helpers() {
    let stock = phobos_temporal_rules("", "", "");
    let phobos = phobos_temporal_rules(
        "Phobos=yes",
        "Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no",
        "",
    );
    assert_eq!(temporal_chain_with_helpers(&stock, 0), 8);
    assert_eq!(temporal_chain_with_helpers(&stock, 1), 13);
    assert_eq!(temporal_chain_with_helpers(&stock, 50), 8 + 50 * 5);
    assert_eq!(temporal_chain_with_helpers(&phobos, 50), 8 + 50 * 5);
    assert_eq!(
        temporal_chain_with_helpers(&stock, 51),
        8 + 51 * 5,
        "stock SumChainDamage recurses through 51 helper links"
    );
    assert_eq!(
        temporal_chain_with_helpers(&phobos, 51),
        8 + 50 * 5,
        "the Phobos hook handles at most 50 helper links"
    );
}

fn temporal_restricted_armor_rules() -> RuleSet {
    let mut text = RULES.replace("[General]\n", "[General]\nPhobos=yes\n");
    text = text.replace(
        "[CombatDamage]\n",
        "[CombatDamage]\nTemporal.ApplyMultiplier=yes\n",
    );
    text = text.replace(
        "[HTNK]\nStrength=400",
        "[HTNK]\nArmor=heavy\nAttachEffect.AttachTypes=AE_ARMOR\nStrength=400",
    );
    text.push_str(
        "[AttachEffectTypes]\n0=AE_ARMOR\n\
         [AE_ARMOR]\nDuration=-1\nArmorMultiplier=0.5\n\
         ArmorMultiplier.Chance=100%\nArmorMultiplier.Delay=10\n\
         ArmorMultiplier.HitAnim=WARPAWAY\n",
    );
    rules_from(&text, ART)
}

#[test]
fn phobos_temporal_armor_read_skips_real_hit_effects() {
    let rules = temporal_restricted_armor_rules();
    assert!(rules.phobos());
    let mut sim = sim(0x7E3);
    let target = spawn(&mut sim, &rules, "HTNK", "Americans", 20, 20);
    sim.update_phobos_attach_effects(target, &rules);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .crate_multipliers
        .set_armor_multiplier_for_test(crate::util::native_x87::NativeF64Bits::from_bits(
            4.0_f64.to_bits(),
        ));
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .phobos_attach_effects()
            .instances()
            .len(),
        1
    );
    let anims_before = sim.substrate.anims.local_ids().len();
    let head = spawn(&mut sim, &rules, "CLEG", "Russians", 2, 2);
    let helper = spawn(&mut sim, &rules, "CLEGU", "Allies2", 3, 2);
    chain(&mut sim, &rules, target, &[head, helper], 1000);
    sim.temporal_update_head(
        head,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        1000 - link(&sim, head).warp_remaining(),
        10,
        "restricted armor multiplier halves the 5-damage helper hit: 8 + 5 / (4 * 0.5)"
    );
    sim.substrate
        .entities
        .get_mut(head)
        .unwrap()
        .temporal_mut()
        .link_mut()
        .unwrap()
        .run_warp(1000);
    sim.temporal_update_head(
        head,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        1000 - link(&sim, head).warp_remaining(),
        10,
        "realHit=false does not start ArmorMultiplier.Delay, so the next read still applies it"
    );
    assert_eq!(
        sim.substrate.anims.local_ids().len(),
        anims_before,
        "realHit=false does not spawn ArmorMultiplier.HitAnim"
    );
}

/// A flat 32x32 clear map with its playfield, zones and path grid.
fn arena(seed: u64, rules: &RuleSet) -> (Simulation, crate::sim::pathfinding::PathGrid) {
    let mut sim = sim(seed);
    // Native Houses construct all stock Supers before object placement; these
    // synthetic arenas do not run the production scenario bootstrap.
    for owner in sim.houses.order().to_vec() {
        for name in &rules.super_weapon_order {
            let id = sim.interner.intern(name);
            sim.super_weapons
                .map_mut_for_test()
                .entry(owner)
                .or_default()
                .insert(
                    id,
                    crate::sim::superweapon::SuperWeaponInstance::new(
                        id,
                        owner,
                        sim.session.binary_frame() as i32,
                    ),
                );
        }
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

/// A Chrono Legionnaire inside a Battle Fortress, warping `kind`.
fn rider_warping(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    at: [(u16, u16); 2],
) -> [u64; 3] {
    let target = spawn(sim, rules, kind, "Americans", at[0].0, at[0].1);
    let transport = spawn(sim, rules, "BFRT", "Russians", at[1].0, at[1].1);
    let rider = spawn(sim, rules, "CLEG", "Russians", at[1].0, at[1].1 + 1);
    let entity = sim.substrate.entities.get_mut(rider).unwrap();
    entity.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
        transport, true,
    ));
    [target, transport, rider]
}

/// `0x0071A7BC`: how far from its target a rider's beam holds. `offset` runs
/// from the target's centre; a Construction Yard's is 1.5 cells from its cell.
#[test]
fn a_riders_beam_reaches_from_a_buildings_edge_with_phobos() {
    for (kind, offset, original, phobos) in [
        ("GACNST", [1792, 0, 0], true, true),
        ("GACNST", [1794, 0, 0], false, true),
        ("GACNST", [2304, 0, 0], false, true),
        ("GACNST", [2306, 0, 0], false, false),
        ("HTNK", [1792, 0, 0], true, true),
        ("HTNK", [1794, 0, 0], false, false),
        // Height does not count.
        ("HTNK", [1700, 0, 1000], false, true),
    ] {
        for (on, held) in [(false, original), (true, phobos)] {
            let rules = phobos_temporal_rules(&format!("Phobos={on}"), "", "");
            assert_eq!(rules.phobos(), on);
            let mut sim = sim(17);
            let [target, transport, rider] =
                rider_warping(&mut sim, &rules, kind, [(16, 16), (4, 4)]);
            let corner = if kind == "GACNST" { -384 } else { 0 };
            place(&mut sim, target, [corner, corner, 0]);
            place(&mut sim, transport, offset);
            place(&mut sim, rider, offset);
            chain(&mut sim, &rules, target, &[rider], 1000);

            sim.temporal_update_head(rider, &rules, None, &mut Default::default());

            let what = format!("{kind} {offset:?}, Phobos {on}");
            assert_eq!(head_of(&sim, target), held.then_some(rider), "{what}");
            if held {
                assert_eq!(link(&sim, rider).warp_remaining(), 992, "{what}");
            }
        }
    }
}

/// From a Battle Fortress seven and a half cells from the middle of a
/// Construction Yard its Chrono Legionnaire can fire at the yard, but the
/// original beam lets go at once. With Phobos it holds.
#[test]
fn a_battle_fortress_rider_warps_a_construction_yard_from_its_edge_with_phobos() {
    for on in [false, true] {
        let rules = phobos_temporal_rules(&format!("Phobos={on}"), "", "");
        let (mut sim, grid) = arena(21, &rules);
        // Its middle is the corner between (17, 9) and (18, 10).
        let [yard, _, rider] = rider_warping(&mut sim, &rules, "GACNST", [(16, 8), (10, 9)]);
        assert!(crate::sim::combat::install_entity_attack_target_for_test(
            &mut sim.substrate.entities,
            rider,
            yard,
        ));
        let (mut fired, mut longest, mut held) = (false, 0, 0);
        for _ in 0..200 {
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
            held = if head_of(&sim, yard) == Some(rider) {
                held + 1
            } else {
                0
            };
            fired |= held > 0
                || sim
                    .fire_events
                    .iter()
                    .any(|event| event.attacker_id == rider);
            longest = longest.max(held);
        }
        assert!(fired, "Phobos {on}: the rider fires");
        if on {
            assert!(longest > 150, "the beam holds: {longest}");
        } else {
            assert!(longest <= 1, "the original beam lets go: {longest}");
        }
    }
}

/// A building that a chrono weapon erases ends its animations at once in a
/// recording, unlike another one removed in good health.
#[test]
fn a_recorded_erase_takes_the_buildings_anims_along() {
    use crate::sim::world::{FrameEffects, UninitContext};
    for (recorded, erase, kept) in [
        (false, true, 2),
        (true, true, 0),
        (true, false, 2),
        (false, false, 2),
    ] {
        let mut rules = rules_from(
            RULES,
            &ART.replace(
                "[GAPOWR]\n",
                "[GAPOWR]\nActiveAnim=CHRONOSK\nProductionAnim=CHRONOSK\n",
            ),
        );
        rules.set_phobos_for_test(true);
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let (mut sim, _) = arena(3, &rules);
        let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 10, 10);
        let cleg = spawn(&mut sim, &rules, "CLEG", "Russians", 13, 10);
        for slot in [3, 8] {
            sim.set_building_anim_slot(plant, slot, false, false, 0, &rules)
                .unwrap();
        }
        let anims = entity(&sim, plant).building_art.anim_slots();
        let made: Vec<_> = anims.iter().flatten().copied().collect();
        assert_eq!(made.len(), 2);
        if erase {
            chain(&mut sim, &rules, plant, &[cleg], 0);
            sim.temporal_update_head(cleg, &rules, None, &mut FrameEffects::default());
        } else {
            sim.uninit_with_context(plant, UninitContext::new(&rules));
        }
        assert!(erased(&sim, plant));
        let left = entity(&sim, plant).building_art.anim_slots();
        assert_eq!(left.iter().flatten().count(), kept, "{recorded} {erase}");
        let ended = made
            .iter()
            .filter(|&&anim| sim.substrate.pending_delete.contains_object(&anim));
        assert_eq!(ended.count(), 2 - kept, "{recorded} {erase}");
    }
}
