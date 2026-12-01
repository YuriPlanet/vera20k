//! Prism forwarding against `tools/spatial_oracle/building_prism.json`
//! (retail gamemd.exe under Unicorn; fixture, hooks and row schema in the
//! oracle's docstring): Mission_Attack's PrismType arm, ProcessDelayedFire's
//! shot and support beam, the support bonus and the damage it scales, the
//! multi-tower cadence of BuildingClass::Update's mission pieces, and
//! ReadGeneral's Prism block through the production reader.
//!
//! Not compared: the rearm timer's middle dword (`+0x2F0`, which the support
//! beam fills from an uninitialised stack temporary and VERA's [`CdTimer`]
//! does not hold), the laser (not drawn; module doc) and the raw Scenario
//! draws of a Guard dispatch (see [`prism_cadence_matches_the_original`]).
//!
//! Native states VERA cannot hold, by row: a delayed-fire mode 0 with a
//! countdown (`delayed_fire_countdown`) is held as a delayed shot, since the
//! walk reads only the countdown; a mode 0 with a countdown or a mode other
//! than 1 or 2 at expiry (`mode_0`, `mode_3`) is skipped: every native writer
//! pairs the mode with its countdown and writes only 1 or 2.
//! `fire_at_returns_null` is FireAt's refusal, which VERA meets in its own
//! emission path, where [`ObjectSubstrate::take_support_bonus`](crate::sim::world::ObjectSubstrate::take_support_bonus) runs only for a
//! launched bullet.
//!
//! A game where Ares plays replaces the stock arm (`ares_prism_forwarding`):
//! its oracle rows run in a stock game only, and the `ares_prism_*` tests
//! below cover the replacement with the same fixture.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::PrismSupportRules;
use crate::sim::combat::TargetKind;
use crate::sim::combat::receiver_fixture::with_building_fire_stub;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::projectile::{ProjectileCoord, ProjectilePayload};
use crate::sim::timer::{CdTimer, PAUSED_START_FRAME};
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::util::fixed_math::SimFixed;

/// The oracle fixture's frame (`frame0`).
const FRAME: i32 = 200;
/// The first building's Location, leptons.
const ORIGIN: [i32; 3] = [3200, 3200, 0];
/// The target's distance east of the first building, in and out of the
/// shot's 2048-lepton range.
const IN_RANGE: i32 = 768;
const OUT_OF_RANGE: i32 = 4096;
/// The oracle's Prism tower `DelayedFireDelay=`.
const DELAY: i32 = 28;
/// The oracle's FireAt rearm (the row's `rof`, retail PrismShot's 45).
const ROF: i32 = 45;

fn golden() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_prism.json")
}

fn rows<'a>(golden: &'a Value, set: &str) -> &'a [Value] {
    golden[set].as_array().unwrap()
}

/// The oracle's tower type `TWR` (PrismType, Strength 600, `Powered=` like
/// the retail tower), its copy `OTHER`, and `SHED`, the target: Weapon[0]
/// `PrismShot` of 2048 leptons, Weapon[1] `PrismSupport` of `support_range`
/// (EliteWeapon[1] of `elite_range` when given), the SpecialAnim `GAPRIS_A`
/// and its Damaged `GAPRIS_AD`, `DelayedFireDelay=28` and MissionControl as
/// building_guard_attack's cadence (AARate .016). `tower_keys` extends
/// `[TWR]`.
fn rules(support_range: i32, elite_range: Option<i32>, tower_keys: &str) -> RuleSet {
    let cells = |leptons: i32| f64::from(leptons) / 256.0;
    let elite = elite_range.map_or(String::new(), |range| {
        format!(
            "[PrismSupportElite]\nDamage=200\nROF=45\nRange={}\nProjectile=Beam\nWarhead=Prism\n",
            cells(range)
        )
    });
    let elite_key = if elite_range.is_some() {
        "EliteSecondary=PrismSupportElite\n"
    } else {
        ""
    };
    let tower = format!(
        "Image=TWRART\nStrength=600\nArmor=steel\nFoundation=1x1\nPowered=yes\nPower=-75\n\
         Primary=PrismShot\nSecondary=PrismSupport\n{elite_key}"
    );
    let twr = format!("{tower}{tower_keys}");
    let rules_ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPrismType=TWR\nPrismSupportModifier=150%\nPrismSupportMax=8\n\
         PrismSupportDelay=45\n\
         [Guard]\nRate=.030\nAARate=.016\n\
         [Attack]\nRate=.016\nAARate=.016\n\
         [BuildingTypes]\n0=TWR\n1=OTHER\n2=SHED\n\
         [Animations]\n0=GAPRIS_A\n1=GAPRIS_AD\n\
         [TWR]\n{twr}\
         [OTHER]\n{tower}\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
         [PrismShot]\nDamage=120\nROF=45\nRange=8\nProjectile=Beam\nWarhead=Prism\n\
         [PrismSupport]\nDamage=200\nROF=45\nRange={}\nProjectile=Beam\nWarhead=Prism\n\
         {elite}\
         [Beam]\nAG=yes\nInviso=yes\n\
         [Prism]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        cells(support_range)
    ));
    let art_ini = IniFile::from_str(
        "[TWRART]\nSpecialAnim=GAPRIS_A\nSpecialAnimDamaged=GAPRIS_AD\n\
         IsAnimDelayedFire=yes\nDelayedFireDelay=28\n\
         [GAPRIS_A]\nStart=0\nEnd=9\nRate=300\n\
         [GAPRIS_AD]\nImage=GAPRIS_A\nStart=10\nEnd=19\nRate=300\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    for name in ["GAPRIS_A", "GAPRIS_AD"] {
        art.bind_anim_frame_count_for_test(name, 20);
    }
    rules.install_art_data(art);
    rules
}

fn mission_of(name: &str) -> MissionId {
    match name {
        "none" => MissionId::NONE,
        "attack" => MissionId::from_known(MissionType::Attack),
        "guard" => MissionId::from_known(MissionType::Guard),
        "selling" => MissionId::from_known(MissionType::Selling),
        other => panic!("unexpected mission {other}"),
    }
}

/// A delayed fire's mode (`+0x704`) and countdown (`+0x714`).
fn delayed_fire(entity: &crate::sim::game_entity::GameEntity) -> (i64, i32) {
    match entity.building.pending_building_fire.pending() {
        None => (0, 0),
        Some(pending) => match pending.fire() {
            DelayedFire::Weapon(_) => (1, pending.remaining_ticks()),
            DelayedFire::SupportBeam { .. } => (2, pending.remaining_ticks()),
        },
    }
}

/// The oracle's building fixture: the first building at [`ORIGIN`], the
/// row's towers at their offsets, `SHED` (the target) [`IN_RANGE`] east of it
/// and the owner House's building list, at the oracle's frame. Every building
/// guards with its dispatch due, `+0x6DD` set and its rearm run out.
struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    owner: crate::sim::intern::InternedId,
    buildings: BTreeMap<String, u64>,
    target: u64,
    /// Buildings holding a native mode VERA represents otherwise.
    mode_unheld: BTreeSet<u64>,
}

impl Fixture {
    fn new(input: &Value, first: &str) -> Self {
        let rules = rules(
            input["support_range"]
                .as_i64()
                .map_or(2048, |range| range as i32),
            input["elite_support_range"]
                .as_i64()
                .map(|range| range as i32),
            input["tower_keys"].as_str().unwrap_or(""),
        );
        let mut sim = Simulation::new();
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            test_flat_ground_grid(48),
        );
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "prism flat ground 48");
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, false, 0, 10,
            ));
        // The target's House: building spawns mark their owner's reservation.
        let target_owner = sim.interner.intern("Russians");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                target_owner,
                1,
                None,
                false,
                0,
                10,
            ));
        let mut buildings = BTreeMap::new();
        let mut spawned = Vec::new();
        let towers = input["towers"].as_array().cloned().unwrap_or_default();
        let named =
            std::iter::once((first.to_string(), "TWR", [0; 3])).chain(towers.iter().map(|tower| {
                let offset = tower["offset"].as_array().unwrap();
                let kind = if tower["type"] == "other" {
                    "OTHER"
                } else {
                    "TWR"
                };
                (
                    tower["name"].as_str().unwrap().to_string(),
                    kind,
                    [0, 1, 2].map(|axis| offset[axis].as_i64().unwrap() as i32),
                )
            }));
        for (index, (name, kind, offset)) in named.enumerate() {
            let rx = 2 + 2 * index as u16;
            let id = sim
                .spawn_object(kind, "Americans", rx, 40, 0, &rules)
                .unwrap_or_else(|| panic!("{name} spawns"));
            place(&mut sim, id, offset);
            buildings.insert(name, id);
            spawned.push(id);
        }
        // Unlimbo's House+68 appends, in spawn order.
        assert_eq!(sim.houses[&owner].base_projection().buildings(), spawned);
        let target = sim
            .spawn_object("SHED", "Russians", 15, 12, 0, &rules)
            .unwrap();
        // No power state: every tower is operational until `unpower`.
        sim.power_states.map_mut_for_test().clear();
        sim.session.set_binary_frame_for_test(FRAME as u32);
        for &id in &spawned {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            assert!(
                entity.building_art.anim_slots().iter().all(Option::is_none),
                "the oracle's anim slots start empty"
            );
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: mission_of("guard"),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: FRAME as u32,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(FRAME, 0),
            });
            entity.mission_leaf.set_building_ready_latch(1);
            entity
                .seldom
                .rearm_timer
                .set_for_test(CdTimer::started(FRAME - 100, 0));
        }
        let mut fixture = Self {
            sim,
            rules,
            owner,
            buildings,
            target,
            mode_unheld: BTreeSet::new(),
        };
        fixture.move_target(IN_RANGE);
        let vector = input["vector"].as_array().or(input["order"].as_array());
        if let Some(vector) = vector {
            let ids = vector
                .iter()
                .map(|name| name.as_str().map_or(u64::MAX, |name| fixture.id(name)))
                .collect();
            fixture
                .sim
                .houses
                .get_mut(&owner)
                .unwrap()
                .base_projection_mut()
                .replace_buildings_for_test(ids);
        }
        fixture
    }

    fn id(&self, name: &str) -> u64 {
        self.buildings[name]
    }

    fn name(&self, id: u64) -> &str {
        self.buildings
            .iter()
            .find_map(|(name, &building)| (building == id).then_some(name.as_str()))
            .unwrap()
    }

    /// The row's per-building input (`alive`, `health`, `mission`, `queued`,
    /// `target`, `rearm`, `drained`, `count`, `mode`, `countdown`, `payload`,
    /// `veterancy`) over the fixture's defaults.
    fn apply(&mut self, id: u64, state: &Value) {
        let target = self.target;
        let entity = self.sim.substrate.entities.get_mut(id).unwrap();
        if state["alive"] == false {
            entity.lifecycle.set_object_alive_for_test(false);
        }
        if let Some(health) = state["health"].as_u64() {
            entity.health.set_for_test(health as i32);
        }
        if state["mission"].is_string() || state["queued"].is_string() {
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: mission_of(state["mission"].as_str().unwrap_or("guard")),
                suspended: MissionId::NONE,
                queued: mission_of(state["queued"].as_str().unwrap_or("none")),
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: FRAME as u32,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(FRAME, 0),
            });
        }
        if let Some(aimed) = state["target"].as_bool() {
            entity
                .attack_target
                .set_for_test(aimed.then(|| TargetKind::Entity(target)));
        }
        if let Some(rearm) = state["rearm"].as_array() {
            let start = rearm[0]
                .as_i64()
                .map_or(PAUSED_START_FRAME, |relative| FRAME + relative as i32);
            entity
                .seldom
                .rearm_timer
                .set_for_test(CdTimer::started(start, rearm[1].as_i64().unwrap() as i32));
        }
        if state["drained"] == true {
            entity.drain.set_draining_me_for_test(Some(u64::MAX));
        }
        if let Some(count) = state["count"].as_i64() {
            entity
                .building
                .prism_support_count
                .set_for_test(count as i32);
        }
        if let Some(veterancy) = state["veterancy"].as_f64() {
            entity
                .veterancy
                .set_rank_for_test((veterancy * 100.0) as u16);
        }
        let countdown = state["countdown"].as_i64().unwrap_or(0) as i32;
        let payload = |axis: usize| state["payload"][axis].as_i64().unwrap_or(0) as i32;
        entity.building.pending_building_fire.set_for_test(
            match state["mode"].as_i64().unwrap_or(0) {
                0 if countdown == 0 => None,
                0 => {
                    self.mode_unheld.insert(id);
                    Some(PendingBuildingFire::new(
                        countdown,
                        DelayedFire::Weapon(WeaponSlot::Primary),
                    ))
                }
                1 => Some(PendingBuildingFire::new(
                    countdown,
                    DelayedFire::Weapon(if payload(0) == 1 {
                        WeaponSlot::Secondary
                    } else {
                        WeaponSlot::Primary
                    }),
                )),
                2 => Some(PendingBuildingFire::new(
                    countdown,
                    DelayedFire::SupportBeam {
                        to: ProjectileCoord::new(payload(0), payload(1), payload(2)),
                    },
                )),
                other => panic!("mode {other} has no VERA state"),
            },
        );
    }

    /// The target's Location `east` leptons east of [`ORIGIN`].
    fn move_target(&mut self, east: i32) {
        let target = self.target;
        place(&mut self.sim, target, [east, 0, 0]);
    }

    /// A House power outage: every `Powered=` tower of it stops being
    /// operational. The oracle answers Is_Operational per building; in the
    /// replayed rows only the building it names asks (Mission_Guard, the
    /// support beam and the Prism walk do not).
    fn unpower(&mut self) {
        let mut power_state = crate::sim::power_system::PowerState::default();
        power_state.set_total_output_for_test(0);
        power_state.set_total_drain_for_test(75);
        self.sim
            .power_states
            .map_mut_for_test()
            .insert(self.owner, power_state);
    }

    /// `state` after the call: count, delayed-fire mode and countdown, rearm
    /// [start, delay], mission (when the row records it), target and the
    /// turret counter (`+0x148`, when the row records it: the OK arm's tail
    /// advances it after the Prism arm, `0x0044B713`).
    fn assert_state(&self, id: u64, native: &Value, at: &str) {
        let entity = self.sim.substrate.entities.get(id).unwrap();
        let name = self.name(id);
        let (mode, countdown) = delayed_fire(entity);
        assert_eq!(
            i64::from(entity.building.prism_support_count.count()),
            native["count"].as_i64().unwrap(),
            "{at} {name} count"
        );
        if !self.mode_unheld.contains(&id) {
            assert_eq!(mode, native["mode"].as_i64().unwrap(), "{at} {name} mode");
        }
        assert_eq!(
            i64::from(countdown),
            native["countdown"].as_i64().unwrap(),
            "{at} {name} countdown"
        );
        let rearm = &native["rearm"];
        assert_eq!(
            [
                entity.seldom.rearm_timer.start_frame(),
                entity.seldom.rearm_timer.duration()
            ],
            [0, 1].map(|index| rearm[index].as_i64().unwrap() as i32),
            "{at} {name} rearm"
        );
        if let Some(mission) = native["mission"].as_str() {
            assert_eq!(
                entity.mission.current(),
                mission_of(mission),
                "{at} {name} mission"
            );
        }
        assert_eq!(
            entity.attack_target.target(),
            native["target"]
                .as_str()
                .map(|_| TargetKind::Entity(self.target)),
            "{at} {name} target"
        );
        if let Some(counter) = native["turret_counter"].as_i64() {
            assert_eq!(
                i64::from(entity.turret_anim_frame.frame()),
                counter,
                "{at} {name} +0x148"
            );
        }
    }

    fn scenario_state(&self) -> crate::sim::rng::SimRngLogicalState {
        self.sim.scenario_rng.logical_state()
    }
}

/// A building's Location: [`ORIGIN`] plus `offset`, leptons.
fn place(sim: &mut Simulation, id: u64, offset: [i32; 3]) {
    let [x, y, z] = [0, 1, 2].map(|axis| ORIGIN[axis] + offset[axis]);
    let position = &mut sim.substrate.entities.get_mut(id).unwrap().position;
    position.set_rx_for_test((x >> 8) as u16);
    position.set_ry_for_test((y >> 8) as u16);
    position.set_sub_x_for_test(SimFixed::from_num(x & 0xFF));
    position.set_sub_y_for_test(SimFixed::from_num(y & 0xFF));
    position.set_exact_z_leptons_for_test(Some(z));
}

fn location(sim: &Simulation, id: u64) -> [i32; 3] {
    let coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(id).unwrap().position,
    );
    [coord.x, coord.y, coord.z]
}

fn slot_anim(sim: &Simulation, id: u64, slot: usize) -> Option<String> {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .building_art
        .anim_slots()[slot]
        .map(|anim| {
            sim.interner
                .resolve(sim.anim(anim).unwrap().type_id())
                .to_string()
        })
}

/// Every `recruit` row: Mission_Attack's arm for a GetFireError answering OK
/// (the oracle answers SelectWeapon 0 and GetFireError 0, and `+0x6DD` is
/// already set). Its return; the recruit, or the master's own arm; the
/// recruit's stored point, natively the master's GetFLH call (weapon 0, base
/// {0, 0, 0}), which the oracle answers with a sentinel: the replay checks
/// the call and expects [`fire_coord::fire_coordinate`]'s building FLH, whose
/// values rest on its own evidence; every building's count, delayed fire,
/// rearm, mission and target; the one building whose Active slot empties and
/// whose SpecialAnim (or its Damaged variant) plays in slot 10; the distance
/// and weapon-1 range of every tower the walk measures (Sqrt_Approx and ftol,
/// elite range when elite); and no Scenario draw.
#[test]
// The stock PrismType support; an Ares game replaces it
// (`techno_ai::ares_prism_forwarding`).
fn prism_recruitment_matches_the_original() {
    let golden = golden();
    let recruit = rows(&golden, "recruit");
    assert_eq!(recruit.len(), 44);
    for row in recruit {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut fixture = Fixture::new(input, "master");
        let master = fixture.id("master");
        let mut master_input = serde_json::json!({"mission": "attack", "target": true});
        if let Some(fields) = input["master"].as_object() {
            for (key, value) in fields {
                master_input[key] = value.clone();
            }
        }
        fixture.apply(master, &master_input);
        for tower in input["towers"].as_array().cloned().unwrap_or_default() {
            let id = fixture.id(tower["name"].as_str().unwrap());
            fixture.apply(id, &tower);
        }
        if let Some(max) = input["rules"]["max"].as_i64() {
            fixture.rules.general.prism_support.max = max as i32;
        }
        let draws_before = fixture.scenario_state();
        let pending_before: BTreeMap<u64, Option<PendingBuildingFire>> = fixture
            .buildings
            .values()
            .map(|&id| {
                let entity = fixture.sim.substrate.entities.get(id).unwrap();
                (id, entity.building.pending_building_fire.pending())
            })
            .collect();
        let target = TargetKind::Entity(fixture.target);
        let returns = attack_arm(
            &mut fixture.sim,
            master,
            &fixture.rules,
            target,
            0,
            FireError::Ok,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        assert_eq!(
            i64::from(returns),
            row["returns"].as_i64().unwrap(),
            "{name}"
        );
        assert_eq!(
            fixture.scenario_state(),
            draws_before,
            "{name}: no Scenario draw"
        );

        let armed_now = |id: u64| {
            let entity = fixture.sim.substrate.entities.get(id).unwrap();
            let pending = entity.building.pending_building_fire.pending();
            pending.filter(|_| pending != pending_before[&id])
        };
        let recruited: Vec<&str> = fixture
            .buildings
            .values()
            .filter(|&&id| {
                id != master
                    && armed_now(id).is_some_and(|pending| {
                        pending.remaining_ticks == DELAY
                            && matches!(pending.fire, DelayedFire::SupportBeam { .. })
                    })
            })
            .map(|&id| fixture.name(id))
            .collect();
        assert_eq!(
            recruited,
            row["recruited"].as_str().into_iter().collect::<Vec<_>>(),
            "{name} recruited"
        );
        assert_eq!(
            armed_now(master)
                == Some(PendingBuildingFire::new(
                    DELAY,
                    DelayedFire::Weapon(WeaponSlot::Primary)
                )),
            row["armed"].as_bool().unwrap(),
            "{name} armed"
        );
        if let Some(supporter) = recruited.first().map(|supporter| fixture.id(supporter)) {
            // `+0x708..+0x710` of a recruit: `vt+0xB0(out, 0, {0, 0, 0})`.
            assert!(
                row["calls"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(["flh", "master", 0, [0, 0, 0]])),
                "{name}"
            );
            let master_entity = fixture.sim.substrate.entities.get(master).unwrap();
            let flh = fire_coord::fire_coordinate(
                &fixture.sim.substrate.entities,
                &fixture.sim.interner,
                &fixture.sim.terrain_objects,
                fixture.sim.map.resolved_terrain.as_ref(),
                fixture.sim.session.binary_frame(),
                &fixture.rules,
                &fire_coord::FireSource::of_entity(master_entity),
                fixture.rules.object("TWR").unwrap(),
                0,
                0,
                Default::default(),
            )
            .coord;
            let supporter = fixture.sim.substrate.entities.get(supporter).unwrap();
            assert_eq!(
                supporter
                    .building
                    .pending_building_fire
                    .pending()
                    .unwrap()
                    .fire,
                DelayedFire::SupportBeam { to: flh },
                "{name} beam point"
            );
        }

        let at = format!("recruit {name}");
        fixture.assert_state(master, &row["master"], &at);
        for (tower, native) in row["towers"].as_object().unwrap() {
            fixture.assert_state(fixture.id(tower), native, &at);
        }

        let plays: Vec<(&str, &str)> = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|call| call[0] == "play_anim")
            .map(|call| {
                assert_eq!(call[4], 10, "{name}: the SpecialAnim slot");
                (call[1].as_str().unwrap(), call[2].as_str().unwrap())
            })
            .collect();
        assert_eq!(plays.len(), 1, "{name}: one armed building");
        for (building, &id) in &fixture.buildings {
            let played = plays
                .iter()
                .find_map(|(armed, anim)| (armed == building).then(|| anim.to_string()));
            assert_eq!(
                slot_anim(&fixture.sim, id, 3),
                None,
                "{name} {building} Active"
            );
            assert_eq!(
                slot_anim(&fixture.sim, id, 10),
                played,
                "{name} {building} SpecialAnim"
            );
        }

        let obj = fixture.rules.object("TWR").unwrap();
        for measured in row["distances"].as_array().unwrap() {
            let tower = fixture.id(measured[0].as_str().unwrap());
            let distance = crate::util::native_x87::distance_3d_leptons(
                location(&fixture.sim, master),
                location(&fixture.sim, tower),
            );
            assert_eq!(
                i64::from(distance),
                measured[1].as_i64().unwrap(),
                "{name} distance"
            );
            let range = combat_weapon::weapon_range(
                fixture.sim.substrate.entities.get(master).unwrap(),
                obj,
                1,
                &fixture.sim.substrate.entities,
                &fixture.rules,
                &fixture.sim.interner,
            );
            assert_eq!(
                i64::from(range),
                measured[2].as_i64().unwrap(),
                "{name} range"
            );
        }
    }
}

/// Every `bonus` row VERA can hold (module doc): ProcessDelayedFire's
/// countdown and, at its end, a request for the combat phase's FireAt only
/// with a target and GetFireError OK, whose bullet takes
/// [`ObjectSubstrate::take_support_bonus`](crate::sim::world::ObjectSubstrate::take_support_bonus) (the row's `bullet_multiplier`) and
/// clears the count; otherwise the count stays. The row's GetFireError answer
/// is made real: RANGE by the target's distance, REARM by the rearm timer,
/// CANT by a power outage.
#[test]
// The stock PrismType support; an Ares game replaces it
// (`techno_ai::ares_prism_forwarding`).
fn prism_support_bonus_matches_the_original() {
    let golden = golden();
    let bonus = rows(&golden, "bonus");
    assert_eq!(bonus.len(), 60);
    let mut compared = 0;
    for row in bonus {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        if matches!(name, "mode_0" | "mode_3" | "fire_at_returns_null") {
            continue;
        }
        let mut fixture = Fixture::new(&serde_json::json!({}), "master");
        let master = fixture.id("master");
        fixture.apply(master, &input["master"]);
        if let Some(modifier) = input["rules"]["modifier"].as_i64() {
            fixture.rules.general.prism_support.modifier = modifier as i32;
        }
        match input["fire_error"][0].as_i64() {
            None => {}
            Some(8) => fixture.move_target(OUT_OF_RANGE),
            Some(3) => {
                let entity = fixture.sim.substrate.entities.get_mut(master).unwrap();
                entity
                    .seldom
                    .rearm_timer
                    .set_for_test(CdTimer::started(FRAME, ROF));
            }
            Some(6) => fixture.unpower(),
            Some(other) => panic!("{name}: GetFireError {other}"),
        }
        let draws_before = fixture.scenario_state();
        let (_, calls) = with_building_fire_stub(None, || {
            process_delayed_fire(
                &mut fixture.sim,
                master,
                &fixture.rules,
                &mut ObjectAiCtx::default(),
                &mut false,
            )
        });
        assert_eq!(
            fixture.scenario_state(),
            draws_before,
            "{name}: no Scenario draw"
        );
        let requested = calls
            .first()
            .map(|(_, shot, multiplier)| (*shot, *multiplier));
        let fire_at = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|call| call[0] == "fire_at");
        match (requested, fire_at) {
            (None, None) => {}
            (Some((BuildingShot::Delayed { slot, target }, multiplier)), Some(fire_at)) => {
                let native_slot = if fire_at[2] == 1 {
                    WeaponSlot::Secondary
                } else {
                    WeaponSlot::Primary
                };
                assert_eq!(slot, native_slot, "{name} weapon");
                assert_eq!(
                    Some(target),
                    fixture
                        .sim
                        .substrate
                        .entities
                        .get(master)
                        .and_then(|entity| entity.attack_target.target()),
                    "{name} target"
                );
                assert_eq!(
                    Some(i64::from(multiplier)),
                    row["bullet_multiplier"].as_i64(),
                    "{name} multiplier"
                );
            }
            (requested, fire_at) => panic!("{name}: {requested:?}, native {fire_at:?}"),
        }
        let entity = fixture.sim.substrate.entities.get(master).unwrap();
        let native = &row["master"];
        assert_eq!(
            i64::from(entity.building.prism_support_count.count()),
            native["count"].as_i64().unwrap(),
            "{name} count"
        );
        let (mode, countdown) = delayed_fire(entity);
        assert_eq!(mode, native["mode"].as_i64().unwrap(), "{name} mode");
        assert_eq!(
            i64::from(countdown),
            native["countdown"].as_i64().unwrap(),
            "{name} countdown"
        );
        compared += 1;
    }
    assert_eq!(compared, 57);
}

/// Every `damage` row: the damage DetonateAtCoord hands Apply_area_damage,
/// `(multiplier * damage) >> 8` with the 32-bit product wrapping.
#[test]
fn prism_bonus_damage_matches_the_original() {
    let golden = golden();
    let damage = rows(&golden, "damage");
    assert_eq!(damage.len(), 66);
    let mut interner = crate::sim::intern::StringInterner::new();
    for row in damage {
        let input = &row["input"];
        let payload = ProjectilePayload::new(
            input["damage"].as_i64().unwrap() as i32,
            interner.intern("PRISM"),
            None,
            false,
        )
        .with_damage_multiplier(input["multiplier"].as_i64().unwrap() as i32);
        assert_eq!(
            i64::from(payload.area_damage()),
            row["damage"].as_i64().unwrap(),
            "{}",
            input["name"]
        );
    }
}

/// Every `beam` row: a support beam's end clears the count and starts the
/// downtime, {Frame, `PrismSupportDelay=`}, whether or not the laser was
/// made, with no check of drain, sale or power, no request and no Scenario
/// draw; a countdown still running only counts down.
#[test]
// The stock PrismType support; an Ares game replaces it
// (`techno_ai::ares_prism_forwarding`).
fn prism_support_beam_matches_the_original() {
    let golden = golden();
    let beam = rows(&golden, "beam");
    assert_eq!(beam.len(), 7);
    for row in beam {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut fixture = Fixture::new(&serde_json::json!({}), "supporter");
        let supporter = fixture.id("supporter");
        fixture.apply(supporter, &input["supporter"]);
        if let Some(delay) = input["rules"]["delay"].as_i64() {
            fixture.rules.general.prism_support.delay = delay as i32;
        }
        if input["powered"]["supporter"] == false {
            fixture.unpower();
        }
        let draws_before = fixture.scenario_state();
        process_delayed_fire(
            &mut fixture.sim,
            supporter,
            &fixture.rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        assert!(fixture.sim.fire_events.is_empty(), "{name}");
        assert_eq!(
            fixture.scenario_state(),
            draws_before,
            "{name}: no Scenario draw"
        );
        fixture.assert_state(supporter, &row["supporter"], &format!("beam {name}"));
    }
}

/// Every building's delayed fire, by id.
fn pending_fires(fixture: &Fixture) -> BTreeMap<u64, Option<PendingBuildingFire>> {
    fixture
        .buildings
        .values()
        .map(|&id| {
            let entity = fixture.sim.substrate.entities.get(id).unwrap();
            (id, entity.building.pending_building_fire.pending())
        })
        .collect()
}

/// One cadence event, applied before the frame's building turns.
fn apply_event(fixture: &mut Fixture, action: &str, building: u64) {
    let target = fixture.target;
    match action {
        // TarCom written as the passive scan or a detach writes it.
        "acquire" | "lose" => {
            let entity = fixture.sim.substrate.entities.get_mut(building).unwrap();
            entity
                .attack_target
                .set_for_test((action == "acquire").then(|| TargetKind::Entity(target)));
        }
        // The IDLE event's BuildingClass::SetTarget(0).
        "stop" => {
            fixture
                .sim
                .assign_target_represented(
                    building,
                    None,
                    &fixture.rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
        }
        "out_of_range" => fixture.move_target(OUT_OF_RANGE),
        "in_range" => fixture.move_target(IN_RANGE),
        "unpower" => fixture.unpower(),
        other => panic!("cadence event {other}"),
    }
}

/// Every `cadence` row through BuildingClass::Update's mission pieces, per
/// frame and per building in the row's Logic order as the oracle runs them:
/// the two ready checks around MissionClass::AI, then ProcessDelayedFire.
/// The oracle replaces FireAt with a bullet return and exact ROF45; this
/// caller-only replay installs the same substitute at the synchronous live
/// receiver boundary. Later tower visits read the actual rearm immediately,
/// including `k_shooter_rearms_before_a_later_walk`. Each returned bullet's
/// support multiplier and the entire per-tower state are compared before
/// moving to the next native object. Full live-fire tests run separately.
/// Guard dispatch's `RandomRanged(0, 2)` is pinned by
/// `building_guard_attack.json`'s replay; here VERA's delay is checked to be
/// AARate's 14 plus 0..=2 and replaced by the native one, since each
/// supporter's Guard cadence decides when a tower with its own target turns
/// master.
#[test]
// The stock PrismType support; an Ares game replaces it
// (`techno_ai::ares_prism_forwarding`).
fn prism_cadence_matches_the_original() {
    let golden = golden();
    let cadence = rows(&golden, "cadence");
    assert_eq!(cadence.len(), 17);
    let (mut recruits, mut arms, mut beams, mut shots) = (0, 0, 0, 0);
    for row in cadence {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut fixture = Fixture::new(input, "master");
        let master = fixture.id("master");
        fixture.apply(master, &input["master"]);
        for tower in input["towers"].as_array().cloned().unwrap_or_default() {
            let id = fixture.id(tower["name"].as_str().unwrap());
            fixture.apply(id, &tower);
        }
        let order: Vec<u64> = match input["order"].as_array() {
            Some(order) => order
                .iter()
                .map(|building| fixture.id(building.as_str().unwrap()))
                .collect(),
            None => fixture.sim.houses[&fixture.owner]
                .base_projection()
                .buildings()
                .to_vec(),
        };
        let events = input["events"].as_array().unwrap();
        for frame in row["frames"].as_array().unwrap() {
            let k = frame["frame"].as_i64().unwrap();
            let now = FRAME + k as i32;
            fixture.sim.session.set_binary_frame_for_test(now as u32);
            for event in events.iter().filter(|event| event[0] == k) {
                let building = fixture.id(event[2].as_str().unwrap());
                apply_event(&mut fixture, event[1].as_str().unwrap(), building);
            }
            for &id in &order {
                let building = fixture.name(id).to_string();
                let at = format!("{name} frame {k} {building}");
                let native = &frame["towers"][&building];
                let native_events = native["events"].as_array().unwrap();
                let native_event = |kind: &str| native_events.iter().find(|event| event[0] == kind);

                ready_commence(&fixture.sim.session, &mut fixture.sim.substrate, id, true);
                let entity = fixture.sim.substrate.entities.get(id).unwrap();
                let timer_before = entity.mission.dispatch_timer();
                let mission_before = entity.mission.current();
                let pending_before = pending_fires(&fixture);
                dispatch(
                    &mut fixture.sim,
                    id,
                    &fixture.rules,
                    &mut ObjectAiCtx::default(),
                    &mut false,
                );
                let entity = fixture.sim.substrate.entities.get_mut(id).unwrap();
                let timer = entity.mission.dispatch_timer();
                let native_handler = native_event("guard").or(native_event("attack"));
                assert_eq!(
                    timer != timer_before,
                    native_handler.is_some(),
                    "{at} MissionClass::AI"
                );
                if let Some(handler) = native_handler {
                    let returned = handler[1].as_i64().unwrap() as i32;
                    assert_eq!(timer.start_frame(), now, "{at} dispatch start");
                    if handler[0] == "guard" && returned != 1 {
                        assert_eq!(mission_before, mission_of("guard"), "{at}");
                        assert!((14..=16).contains(&timer.delay()), "{at} Guard delay");
                        entity.mission.write_dispatch_epilogue(now, returned);
                    } else {
                        assert_eq!(timer.delay(), returned, "{at} return");
                    }
                }
                let pending_after = pending_fires(&fixture);
                let armed: Vec<(u64, PendingBuildingFire)> = pending_after
                    .iter()
                    .filter_map(|(&other, &after)| {
                        let after = after?;
                        (pending_before[&other] != Some(after)).then_some((other, after))
                    })
                    .collect();
                assert!(armed.len() <= 1, "{at}: one arm per handler");
                let recruit = armed.iter().find_map(|&(other, fire)| {
                    let beam = fire.remaining_ticks == DELAY
                        && matches!(fire.fire, DelayedFire::SupportBeam { .. });
                    (other != id && beam).then(|| fixture.name(other).to_string())
                });
                assert_eq!(
                    recruit.as_deref(),
                    native_event("recruit").and_then(|event| event[1].as_str()),
                    "{at} recruit"
                );
                let arm = armed.contains(&(
                    id,
                    PendingBuildingFire::new(DELAY, DelayedFire::Weapon(WeaponSlot::Primary)),
                ));
                assert_eq!(arm, native_event("arm").is_some(), "{at} arm");
                recruits += usize::from(recruit.is_some());
                arms += usize::from(arm);

                ready_commence(&fixture.sim.session, &mut fixture.sim.substrate, id, false);
                let beaming = pending_after[&id].is_some_and(|pending| {
                    pending.remaining_ticks() <= 1
                        && matches!(pending.fire(), DelayedFire::SupportBeam { .. })
                });
                let (_, calls) = with_building_fire_stub(Some(ROF), || {
                    process_delayed_fire(
                        &mut fixture.sim,
                        id,
                        &fixture.rules,
                        &mut ObjectAiCtx::default(),
                        &mut false,
                    )
                });
                assert_eq!(beaming, native_event("beam").is_some(), "{at} beam");
                beams += usize::from(beaming);
                match (calls.as_slice(), native_event("shot")) {
                    ([], None) => {}
                    (
                        [
                            (
                                called_id,
                                BuildingShot::Delayed {
                                    slot: WeaponSlot::Primary,
                                    ..
                                },
                                multiplier,
                            ),
                        ],
                        Some(shot),
                    ) => {
                        assert_eq!(*called_id, id, "{at} firer");
                        assert_eq!(
                            i64::from(*multiplier),
                            shot[3].as_i64().unwrap(),
                            "{at} multiplier"
                        );
                        shots += 1;
                    }
                    (calls, native) => panic!("{at}: calls {calls:?}, native {native:?}"),
                }
                fixture.assert_state(id, native, &at);
            }
        }
    }
    // Every recruit, arm, beam and shot of the rows.
    assert_eq!((recruits, arms, beams, shots), (40, 22, 38, 17));
}

/// Every `reader` row through the production reader: each pass is a Rules
/// layer processed by `RulesLayerStack` and projected by
/// `RuleSet::from_processed_rules`. A pass with a `[General]` section
/// re-reads the modifier as `ftol(ReadDouble(key, current) x 100)`, so one
/// without the key multiplies it by 100 again; a pass without the section
/// reads nothing; `none` and `<none>` clear PrismType. A row's `initial`
/// modifier is an earlier pass naming it. The oracle's keyless `[General]`
/// is a section the INI loader never inserts (a physical section with no
/// entries is dropped, `rules::ini_parser`), so the replay gives it one key
/// ReadGeneral does not read.
#[test]
fn prism_general_reader_matches_the_original() {
    let golden = golden();
    let reader = rows(&golden, "reader");
    assert_eq!(reader.len(), 22);
    let assert_native_fields = |rules: PrismSupportRules, native: &Value, at: &str| {
        for (key, value) in [
            ("modifier", rules.modifier),
            ("max", rules.max),
            ("delay", rules.delay),
            ("duration", rules.duration),
        ] {
            assert_eq!(
                i64::from(value),
                native[key].as_i64().unwrap(),
                "{at} {key}"
            );
        }
    };
    for row in reader {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        assert_native_fields(
            PrismSupportRules::default(),
            &row["defaults"],
            &format!("{name} constructor"),
        );
        let mut passes: Vec<Option<String>> = Vec::new();
        if let Some(initial) = input["initial"]["modifier"].as_i64() {
            passes.push(Some(format!("PrismSupportModifier={initial}%\n")));
        }
        let first_row_pass = passes.len();
        for pass in input["passes"].as_array().unwrap() {
            passes.push(pass.as_object().map(|keys| {
                if keys.is_empty() {
                    return "FixtureOnly=1\n".to_string();
                }
                keys.iter()
                    .map(|(key, value)| format!("{key}={}\n", value.as_str().unwrap()))
                    .collect()
            }));
        }
        let layer = |index: usize| {
            let general = passes[index]
                .as_ref()
                .map_or(String::new(), |keys| format!("[General]\n{keys}"));
            let types = if index == 0 {
                "[BuildingTypes]\n0=GAPOWR\n1=ATESLA\n"
            } else {
                ""
            };
            IniFile::from_str(&format!("{general}{types}"))
        };
        for (index, native) in row["passes"].as_array().unwrap().iter().enumerate() {
            let last = first_row_pass + index;
            let mut stack = RulesLayerStack::new(layer(0));
            for pass in 1..=last {
                let kind = if pass == 1 {
                    RulesLayerKind::GameMode
                } else {
                    RulesLayerKind::Scenario
                };
                stack.push(kind, layer(pass));
            }
            let rules = RuleSet::from_processed_rules(&stack.process().unwrap()).unwrap();
            let at = format!("{name} pass {index}");
            assert_native_fields(rules.general.prism_support, native, &at);
            assert_eq!(
                rules.general.prism_type.as_deref(),
                native["prism_type"].as_str(),
                "{at} PrismType"
            );
        }
    }
}

#[test]
fn ares_prism_modifier_retains_percent_across_map_layers_and_scales_one_shot() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut layers =
        RulesLayerStack::new(IniFile::from_str("[General]\nPrismSupportModifier=125%\n"));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nName=Mode without a prism override\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nName=Map without a prism override\n"),
    );
    let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(rules.general.prism_support.modifier, 125);

    let mut fixture = Fixture::new(&serde_json::json!({}), "master");
    let master = fixture.id("master");
    // A single supporting tower's beam adds 125% to the master's reserve
    // (Update_Prism 100169A0), rather than a map's retained value times
    // another 100; the shot takes ((125 + 100) * 256) / 100.
    let modifier = crate::rules::ares_prism_forwarding::PrismForwardingRules::default()
        .support_modifier(rules.general.prism_support.modifier);
    let reserve = |fixture: &mut Fixture, modifier| {
        fixture
            .sim
            .substrate
            .entities
            .get_mut(master)
            .unwrap()
            .seldom
            .ares
            .ares_prism
            .set_modifier_reserve_for_test(modifier);
    };
    reserve(&mut fixture, modifier);
    assert_eq!(
        fixture.sim.substrate.take_support_bonus(master, &rules),
        576
    );
    reserve(&mut fixture, 0);
    assert_eq!(
        fixture.sim.substrate.take_support_bonus(master, &rules),
        256
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nPrismSupportModifier=150%\n"),
    );
    let overridden = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(overridden.general.prism_support.modifier, 150);
}

/// Ares: the building's Prism network.
fn network(fixture: &Fixture, id: u64) -> crate::sim::world::AresPrismForwarding {
    fixture
        .sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .seldom
        .ares
        .ares_prism
        .clone()
}

/// Ares: Mission_Attack's OK arm for `id` at the fixture's target.
fn ares_attack(fixture: &mut Fixture, id: u64) {
    let target = TargetKind::Entity(fixture.target);
    attack_arm(
        &mut fixture.sim,
        id,
        &fixture.rules,
        target,
        0,
        FireError::Ok,
        &mut ObjectAiCtx::default(),
        &mut false,
    );
}

/// Ares: one ProcessDelayedFire visit of each building, in order.
fn ares_visit(fixture: &mut Fixture, ids: &[u64]) {
    for &id in ids {
        process_delayed_fire(
            &mut fixture.sim,
            id,
            &fixture.rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
    }
}

/// Ares: the support beams born so far, as (width, supported).
fn ares_beams(fixture: &Fixture) -> Vec<(i32, bool)> {
    fixture
        .sim
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            crate::sim::world::LifecycleOutput::LaserCreated(birth) => {
                Some((birth.width, birth.supported))
            }
            _ => None,
        })
        .collect()
}

/// Ares Mi_Attack_IsPrism (100167E0): the idle PrismType tower turns master
/// and recruits, in one visit and nearest first, every tower whose range
/// (PrismShot's 2048 plus a cell, without a support weapon; inclusive)
/// reaches it; `OTHER` is no forwarding tower. SetChargeDelay (10018CD0)
/// holds the master one frame while the supporters start charging at once.
/// Each supporter's beam (Update_Prism 100169A0) adds PrismSupportModifier
/// to the master's reserve, which its shot takes as
/// ((3 * 150 + 100) * 256) / 100.
#[test]
fn ares_prism_master_recruits_its_whole_network_in_one_visit() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let input = serde_json::json!({"towers": [
        {"name": "far", "offset": [2304, 0, 0]},
        {"name": "near", "offset": [512, 0, 0]},
        {"name": "out", "offset": [2305, 0, 0]},
        {"name": "other", "type": "other", "offset": [256, 0, 0]},
        {"name": "mid", "offset": [0, 768, 0]},
    ]});
    let mut fixture = Fixture::new(&input, "master");
    let master = fixture.id("master");
    fixture.apply(
        master,
        &serde_json::json!({"mission": "attack", "target": true}),
    );
    let draws = fixture.scenario_state();
    ares_attack(&mut fixture, master);
    assert_eq!(fixture.scenario_state(), draws, "no Scenario draw");
    let supporters = ["near", "mid", "far"].map(|name| fixture.id(name));
    assert_eq!(network(&fixture, master).senders(), supporters);
    assert_eq!(network(&fixture, master).charge_delay(), 1);
    let entity = fixture.sim.substrate.entities.get(master).unwrap();
    assert_eq!(
        entity.building.pending_building_fire.pending(),
        Some(PendingBuildingFire::new(
            DELAY,
            DelayedFire::Weapon(WeaponSlot::Primary)
        ))
    );
    assert_eq!(entity.building.prism_support_count.count(), 1);
    assert_eq!(slot_anim(&fixture.sim, master, 10), None);
    for &id in &supporters {
        let entity = fixture.sim.substrate.entities.get(id).unwrap();
        assert!(
            entity
                .building
                .pending_building_fire
                .pending()
                .is_some_and(|pending| {
                    pending.remaining_ticks() == DELAY
                        && matches!(pending.fire(), DelayedFire::SupportBeam { .. })
                })
        );
        assert_eq!(network(&fixture, id).support_target(), Some(master));
        assert_eq!(network(&fixture, id).charge_delay(), 0);
        assert_eq!(slot_anim(&fixture.sim, id, 10).as_deref(), Some("GAPRIS_A"));
    }
    for name in ["out", "other"] {
        let entity = fixture
            .sim
            .substrate
            .entities
            .get(fixture.id(name))
            .unwrap();
        assert!(
            entity.building.pending_building_fire.pending().is_none(),
            "{name}"
        );
    }

    // The master's first visit ends its charge delay and starts its anim.
    ares_visit(&mut fixture, &[master]);
    assert_eq!(network(&fixture, master).charge_delay(), 0);
    assert_eq!(
        slot_anim(&fixture.sim, master, 10).as_deref(),
        Some("GAPRIS_A")
    );
    for _ in 0..DELAY {
        ares_visit(&mut fixture, &supporters);
    }
    assert_eq!(ares_beams(&fixture), [(3, false); 3]);
    // The beam's downtime runs on ReloadTimer (Techno+1FC), not the rearm.
    for &id in &supporters {
        let entity = fixture.sim.substrate.entities.get(id).unwrap();
        assert!(entity.building.pending_building_fire.pending().is_none());
        let reload = entity.ammo_reload_timer();
        assert_eq!([reload.start_frame(), reload.duration()], [FRAME, 45]);
        assert_eq!(entity.seldom.rearm_timer.remaining(FRAME), 0);
    }
    assert!(network(&fixture, master).senders().is_empty());
    assert_eq!(
        fixture
            .sim
            .substrate
            .take_support_bonus(master, &fixture.rules),
        1408
    );
}

/// With `PrismForwarding.MaxChainLength=2` a tower out of the master's
/// range joins through one in range (AcquireSlaves_MultiStage 100185B0).
/// SetChargeDelay staggers the chain by one frame per link and
/// SupportingPrisms counts the links behind each tower (10017970). The
/// middle tower passes its supporter's reserve on with its own (100169A0),
/// and its beam, one link supported, thickens by Intensity -2 (10016490).
#[test]
fn ares_prism_chains_relay_their_reserves_to_the_master() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let input = serde_json::json!({
        "tower_keys": "PrismForwarding.MaxChainLength=2\n",
        "towers": [
            {"name": "end", "offset": [4000, 0, 0]},
            {"name": "link", "offset": [2000, 0, 0]},
        ],
    });
    let mut fixture = Fixture::new(&input, "master");
    let [master, link, end] = ["master", "link", "end"].map(|name| fixture.id(name));
    fixture.apply(
        master,
        &serde_json::json!({"mission": "attack", "target": true}),
    );
    ares_attack(&mut fixture, master);
    assert_eq!(network(&fixture, master).senders(), [link]);
    assert_eq!(network(&fixture, link).senders(), [end]);
    assert_eq!(network(&fixture, end).support_target(), Some(link));
    for (id, delay, links) in [(master, 2, 2), (link, 1, 1), (end, 0, 0)] {
        assert_eq!(network(&fixture, id).charge_delay(), delay);
        let entity = fixture.sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.building.prism_support_count.count(), links);
    }
    // The network is saved and folded into the world hash.
    let bytes = crate::sim::snapshot::GameSnapshot::save(&fixture.sim, 1, 2, "prism.map", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    for id in [master, link, end] {
        let entity = restored.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.ares.ares_prism, network(&fixture, id));
    }
    let hash = restored.state_hash();
    restored
        .substrate
        .entities
        .get_mut(end)
        .unwrap()
        .seldom
        .ares
        .ares_prism = Default::default();
    assert_ne!(restored.state_hash(), hash);
    // `end` beams after its countdown, `link` one frame later.
    for _ in 0..=DELAY {
        ares_visit(&mut fixture, &[end, link]);
    }
    assert_eq!(ares_beams(&fixture), [(3, false), (5, false)]);
    assert_eq!(
        fixture
            .sim
            .substrate
            .take_support_bonus(master, &fixture.rules),
        ((2 * 150 + 100) * 256) / 100
    );
}

/// `PrismForwarding.BreakSupport=yes`: a charging supporter's GetFireError
/// skips the busy test (10016360) and Mission_Attack turns it master in
/// place, keeping its countdown (100167E0). A sale (10016970) then takes the
/// master out of its network at once (RemoveFromNetwork 10018BB0): the other
/// supporter, already charging, keeps its countdown but feeds nobody, and
/// goes idle without a beam.
#[test]
fn ares_prism_break_support_and_a_sale_break_up_the_network() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let input = serde_json::json!({
        "tower_keys": "PrismForwarding.BreakSupport=yes\n",
        "towers": [
            {"name": "breaker", "offset": [0, 512, 0]},
            {"name": "loyal", "offset": [512, 0, 0]},
        ],
    });
    let mut fixture = Fixture::new(&input, "master");
    let [master, breaker, loyal] = ["master", "breaker", "loyal"].map(|name| fixture.id(name));
    fixture.apply(
        master,
        &serde_json::json!({"mission": "attack", "target": true}),
    );
    ares_attack(&mut fixture, master);
    assert_eq!(network(&fixture, master).senders(), [breaker, loyal]);
    ares_visit(&mut fixture, &[breaker, loyal]);
    let target = TargetKind::Entity(fixture.target);
    fixture
        .sim
        .substrate
        .entities
        .get_mut(breaker)
        .unwrap()
        .attack_target
        .set_for_test(Some(target));
    assert_eq!(
        fire_error_at(
            &fixture.sim.substrate.occupancy,
            &fixture.sim.substrate.entities,
            &fixture.sim.substrate.voxel_anims,
            &fixture.sim.interner,
            &fixture.sim.terrain_objects,
            &fixture.sim.session,
            &fixture.sim.fog,
            &fixture.sim.house_alliances,
            &fixture.sim.active_wave_links,
            &fixture.sim.houses,
            fixture.sim.map.resolved_terrain.as_ref(),
            fixture.sim.map.overlay_grid.as_ref(),
            &fixture.sim.power_states,
            &fixture.rules,
            breaker,
            Some(target),
            0,
            true,
        ),
        FireError::Ok
    );
    ares_attack(&mut fixture, breaker);
    let entity = fixture.sim.substrate.entities.get(breaker).unwrap();
    assert_eq!(
        entity.building.pending_building_fire.pending(),
        Some(PendingBuildingFire::new(
            DELAY - 1,
            DelayedFire::Weapon(WeaponSlot::Primary)
        ))
    );
    assert_eq!(network(&fixture, breaker).support_target(), None);
    assert_eq!(network(&fixture, master).senders(), [loyal]);

    let _ = crate::sim::production::sell_back(
        &mut fixture.sim,
        &fixture.rules,
        master,
        crate::sim::production::SellOrder::Player,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let entity = fixture.sim.substrate.entities.get(master).unwrap();
    assert!(entity.building.pending_building_fire.pending().is_none());
    assert!(network(&fixture, master).senders().is_empty());
    assert_eq!(network(&fixture, loyal).support_target(), None);
    for _ in 1..DELAY {
        ares_visit(&mut fixture, &[loyal]);
    }
    let entity = fixture.sim.substrate.entities.get(loyal).unwrap();
    assert!(entity.building.pending_building_fire.pending().is_none());
    assert!(ares_beams(&fixture).is_empty());
}

/// NPatch (NPExt changelog item 18, issue #2978): a tower in body state 0
/// (Building+534: under construction, or selling) supplies no support beam;
/// native's supporter walk (`0x0044B357..0x0044B4BD`) never asks it. The
/// oracle's `x_range` row recruits tower `a`; the same tower in its
/// Construction body does not.
#[test]
fn npatch_a_tower_in_its_construction_body_supplies_no_support_beam() {
    let row = rows(golden(), "recruit")
        .iter()
        .find(|row| row["input"]["name"] == "x_range")
        .unwrap();
    let mut fixture = Fixture::new(&row["input"], "master");
    fixture.rules.set_npatch_for_test(true);
    let master = fixture.id("master");
    let tower = fixture.id("a");
    let supporter = |fixture: &Fixture| {
        let master_entity = fixture.sim.substrate.entities.get(master).unwrap();
        let obj = fixture
            .sim
            .interner
            .object_type(master_entity.type_ref(), &fixture.rules)
            .unwrap();
        super::prism_supporter(
            &fixture.sim.substrate.entities,
            &fixture.sim.interner,
            &fixture.sim.houses,
            fixture.sim.session.binary_frame(),
            master,
            &fixture.rules,
            obj,
        )
    };
    assert_eq!(supporter(&fixture), Some(tower));
    fixture
        .sim
        .substrate
        .entities
        .get_mut(tower)
        .unwrap()
        .begin_building_body(
            crate::sim::building_construction::BuildingBodyMode::Construction,
            FRAME,
        );
    assert_eq!(supporter(&fixture), None);
}

/// NPatch (NPExt bug-fix changelog item 5, issue #2928): a `[General]` pass
/// without `PrismSupportModifier=` keeps the retained percentage exactly —
/// keyless mode and map layers neither compound it by another 100 nor chop
/// it (130% is not a multiple of 25, which the Ares round trip would lose 1
/// from per pass) — and a ruleset never naming it keeps the constructor value.
#[cfg(not(feature = "ares"))]
#[test]
fn npatch_prism_modifier_stays_stable_across_keyless_general_passes() {
    let rules_layer = || {
        IniFile::from_str(
            "[General]\nNPatch=yes\nPrismSupportModifier=130%\nVehicleParachute=VEHCHUTE\n",
        )
    };
    let modifier = |layers: RulesLayerStack| {
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        assert!(rules.npatch(), "the fixture key turns NPatch on");
        rules.prism_support_modifier()
    };
    let read_once = modifier(RulesLayerStack::new(rules_layer()));
    let mut layers = RulesLayerStack::new(rules_layer());
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nName=Mode without a prism override\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nName=Map without a prism override\n"),
    );
    assert_eq!(modifier(layers), read_once);

    let never_named = modifier(RulesLayerStack::new(IniFile::from_str(
        "[General]\nNPatch=yes\nName=No prism key anywhere\nVehicleParachute=VEHCHUTE\n",
    )));
    assert_eq!(never_named, 100);
}
