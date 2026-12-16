//! Replay of `tools/spatial_oracle/slave_manager.json`: every original row of
//! the slave manager runs against its Rust owner (`sim::slave_manager`) on
//! the harvest_field scene (the refinery_dock map, House and ore tables) with
//! a 2x2 slave refinery (YAREFN) at NW (12, 12) and its slaves.
//!
//! - `ai_update` rows: `SlaveManagerClass::AI_Update @ 0x006AF6C0`.
//! - `manager` rows: the manager's machine (`0x006AFD60`), DeploySlaves
//!   included.
//! - `deploy` rows: DeploySlaves (`0x006B04C0`) through the original
//!   PlaceInfantryInCell, Unlimbo and Scatter.
//! - `slave_harvest` rows: `InfantryClass::Mission_Harvest @ 0x00522E70`,
//!   with the Guard it queues applied as the dispatcher applies it.
//! - `deposit` rows: the slave's deposit (`0x00522D50`).
//! - `unit_manager`, `unit_helper` and `unit_mission` rows: a Slave Miner
//!   owner (SMIN at (15, 15)): the manager machine's unit states,
//!   ShouldRecallSlaves, the hunt start, the reset, HandleReturnedSlaves and
//!   the Guard/AreaGuard kick. The oracle answers UnitClass::Deploy and
//!   Find_Nearby_Passable_Cell; the scene reproduces the answers (a deploy
//!   that converts, or a structure on the footprint; the supplied deploy
//!   cell is the one VERA's search finds on the scene, whose own evidence is
//!   `find_nearby_cell`'s). A converting deploy moves the manager to the
//!   refinery, which the comparison follows.
//! - `relocation` rows: state 5 with no ore within `SlaveMinerShortScan` (the
//!   refinery's relocation test, the Building's Scan_For_Tiberium run
//!   natively). The queued Selling a relocation records is VERA's started
//!   undeploy (`building_down`); its archive is compared.
//! - `building_helper` rows: the placement hand-off (`0x006B0D60`).
//!
//! The Scenario RNG is seeded as the oracle seeds it. The oracle hands the
//! regrown slave out of a supplied `CreateObject`, so the Rust constructor's
//! own Scenario draw (the TechnoClass constructor word) is added to the
//! expected cursor for every slave created.
//!
//! Compared per row: every node (slave, state, timer), each slave's mission,
//! queued mission, NavCom, archive, Doing, Storage, Strength, SlaveOwner,
//! limbo byte and coordinate, the manager's state and frame, the row's ore
//! cells, the house balance and the RNG cursors, and a harvest row's delay.
//!
//! Not compared: the refinery smoke (`0x00459900`), which the scene's
//! refinery type gives no particle system; the Unlimbo's sight reveal and
//! layer submission, which the oracle answers; and the rows in `SKIPPED`.

use super::harvest_field_oracle_tests::{registry, row_scene_with};
use super::refinery_dock_oracle_tests::{Scene, cell};
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::miner::{CargoBale, ResourceType};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::rng::SimRng;
use crate::sim::slave_manager::infantry_mission_harvest;
use crate::sim::slave_manager::slave_deposit;
use crate::sim::slave_manager::slave_manager_hand_off;
use crate::sim::slave_manager::slave_master_kick_due;
use crate::sim::slave_manager::{DeployCellSearch, ManagerState, SlaveLink, SlaveNode, SlaveState};
use crate::sim::timer::CdTimer;
use crate::sim::world::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, UninitContext,
};
use crate::util::fixed_math::SimFixed;
use serde_json::Value;
use std::collections::BTreeMap;

/// Rows whose inputs the Rust scene does not reproduce.
const SKIPPED: &[&str] = &[
    // A supplied Unlimbo refusal on an open cell: the Rust Unlimbo places it.
    "d_unlimbo_refused",
    // FindDeployCell's supplied Find_Nearby_Passable_Cell miss: the scene's
    // open ground offers a cell, and ground no Track can cross would also
    // strand the Slave Miner and change its scan. The miss is the manager's
    // state 0 at now (and HandleReturnedSlaves' Guard), read at 0x006AFE67
    // and 0x006B0E7B.
    "mu1_no_deploy_cell",
    "hr_nav_no_cell",
];

/// The slave type and refinery the oracle builds: SLAV (Strength 125, the
/// row's Storage and HarvestRate, MovementZone Infantry, Walk) and a 2x2
/// building with no slaves of its own; the row's manager is installed after.
fn slave_rules(input: &Value) -> String {
    format!(
        "[InfantryTypes]\n0=SLAV\n\
         [SLAV]\nStrength=125\nStorage={}\nHarvestRate={}\nSpeed=4\nSlaved=yes\n\
         MovementZone=Infantry\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         [YAREFN]\nStrength=2000\nEnslaves=SLAV\nSlavesNumber=0\n\
         SlaveRegenRate={}\nSlaveReloadRate={}\nDeployFacing=0\nUndeploysInto=SMIN\n\
         [SMIN]\nStrength=2000\nSpeed=3\nROT=5\nEnslaves=SLAV\nSlavesNumber=0\nDeploysInto=YAREFN\n\
         ResourceGatherer=yes\nResourceDestination=yes\nMovementZone=Crusher\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [Area Guard]\nRate=.016\n\
         [Warheads]\n0=KILLWH\n[KILLWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        input["slave_storage"].as_i64().unwrap_or(4),
        input["harvest_rate"].as_i64().unwrap_or(150),
        input["regen"].as_i64().unwrap_or(500),
        input["reload"].as_i64().unwrap_or(25),
    )
}

/// The Do_Action sequences the slave machine requests; any non-zero count.
/// Die1/Die2 are retail `[SlaveSequence]`'s, so a killed slave plays a death
/// (a death without frames revives at Health 1, `0x0051D70F`).
const SLAVE_SEQUENCE: &str = "[SlavSequence]\nReady=0,1,1\nGuard=0,1,1\nWalk=8,6,6\n\
    Shovel=56,4,4\nCarry=228,6,6\nCheer=100,8,0,E\nDie1=86,15,0\nDie2=101,15,0\n";

const YAREFN_NW: (u16, u16) = (12, 12);
/// The oracle's regen spare (`slave_address(7)`).
const SPARE: u64 = 7;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/slave_manager.json")
}

fn mission(name: &str) -> MissionType {
    match name {
        "guard" => MissionType::Guard,
        "move" => MissionType::Move,
        "harvest" => MissionType::Harvest,
        "selling" => MissionType::Selling,
        "area_guard" => MissionType::AreaGuard,
        other => panic!("unmapped mission {other}"),
    }
}

/// The row's scene: the harvest_field world and ore, the refinery with the
/// row's mission, its manager and slaves, and the Scenario RNG seeded last.
pub(super) struct SlaveScene {
    pub(super) scene: Scene,
    pub(super) master: u64,
    /// The scene's YAREFN (the master unless a Slave Miner owns the manager).
    pub(super) refinery: u64,
    /// Oracle slave index -> Rust id.
    pub(super) slaves: BTreeMap<u64, u64>,
}

impl SlaveScene {
    /// The entity holding the row's manager: the master, or the refinery a
    /// Slave Miner's deploy made of it.
    fn holder(&self) -> u64 {
        let sim = &self.scene.sim;
        if sim.substrate.slave_managers.get(self.master).is_some() {
            return self.master;
        }
        sim.substrate
            .entities
            .values()
            .find(|entity| {
                sim.substrate
                    .slave_managers
                    .get(entity.stable_id())
                    .is_some()
                    && entity.stable_id() != self.refinery
                    && entity.stable_id() != self.master
            })
            .expect("the manager moved to the deployed refinery")
            .stable_id()
    }

    fn index_of(&self, id: u64) -> u64 {
        self.slaves
            .iter()
            .find(|(_, rust)| **rust == id)
            .map_or(SPARE, |(index, _)| *index)
    }
}

pub(super) fn row_scene(input: &Value) -> SlaveScene {
    row_scene_edited(input, |_, _| {})
}

/// [`row_scene`] on rules text that `edit` changes after the slave types are
/// added.
pub(super) fn row_scene_edited(
    input: &Value,
    edit: impl FnOnce(&mut String, &mut IniFile),
) -> SlaveScene {
    let mut input = input.clone();
    if input.get("ore").is_none() {
        input["ore"] = serde_json::json!([]);
    }
    // The oracle parks its War Miner at (2, 2); that cell is outside this
    // scene's playfield, so the miner Unlimbos on a free cell no row uses.
    input["miner_cell"] = serde_json::json!([26, 6]);
    // A Slave Miner row's owner is the oracle's Unit at (15, 15), which the
    // row strips of Harvester=; the Rust scene's War Miner stays a harvester
    // and the Slave Miner is an entity of its own.
    let unit_owner = input["owner"] == "unit";
    if let Some(fields) = input.as_object_mut() {
        fields.remove("harvester");
    }
    let mut scene = row_scene_with(&input, |text, art| {
        *text = text.replacen("2=GAOREP\n", "2=GAOREP\n3=YAREFN\n", 1);
        *text = text.replacen("1=MTNK\n", "1=MTNK\n2=SMIN\n", 1);
        text.push_str(&slave_rules(&input));
        if let Some(mult) = input["income_mult"].as_f64() {
            text.push_str(&format!(
                "[Countries]\n0=Americans\n[Americans]\nIncomeMult={mult}\n"
            ));
        }
        art.merge(&IniFile::from_str("[YAREFN]\nFoundation=2x2\n"));
        art.merge(&IniFile::from_str(&format!(
            "[SLAV]\nSequence=SlavSequence\n{SLAVE_SEQUENCE}"
        )));
        edit(text, art);
    });
    // The oracle's Rules+0x1780.. (ReadRange leptons), KickFrameDelay and
    // ApproachTargetResetMultiplier.
    let ranges = input["slave_ranges"]
        .as_array()
        .map_or(vec![8, 14, 48, 3], |r| {
            r.iter().map(|v| v.as_i64().unwrap() as i32).collect()
        });
    let general = &mut scene.rules.general;
    general.slave_miner_short_scan = ranges[0] * 256;
    general.slave_miner_slave_scan = ranges[1] * 256;
    general.slave_miner_long_scan = ranges[2] * 256;
    general.slave_miner_scan_correction = ranges[3] * 256;
    general.slave_miner_kick_frame_delay = input["kick_delay"].as_i64().unwrap_or(150) as i32;
    general.approach_target_reset_multiplier = input["approach_reset"].as_i64().unwrap_or(1) as i32;
    let rules = &scene.rules;
    let sim = &mut scene.sim;
    let frame = sim.session.binary_frame();
    let refinery = sim
        .spawn_object("YAREFN", "Americans", YAREFN_NW.0, YAREFN_NW.1, 0, rules)
        .expect("slave refinery");
    let master = if unit_owner {
        // The oracle's Slave Miner holds the manager; its fixture refinery
        // holds none (`+0x2D8` = 0), so it takes no manager turns.
        sim.substrate.remove_slave_manager(refinery);
        // Facing north, YAREFN's DeployFacing, so UnitClass::Deploy converts.
        let smin = sim
            .spawn_object_with_overlay_registry("SMIN", "Americans", 15, 15, 0, rules, registry())
            .unwrap_or_else(|| panic!("slave miner for {}", input["name"]));
        let entity = sim.substrate.entities.get_mut(smin).unwrap();
        entity
            .seldom
            .mcv_deploy_pending
            .set_for_test(input["deploy_pending"] == true);
        if let Some((nx, ny)) = input.get("owner_nav").map(cell) {
            entity
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(nx, ny)));
        }
        smin
    } else {
        refinery
    };
    // A refused UnitClass::Deploy is a structure on the deploy footprint.
    if input["deploys"] == serde_json::json!([0]) {
        sim.spawn_object("GAOREP", "Americans", 16, 16, 0, rules)
            .expect("footprint blocker");
    }
    // Supply the original body state and mission through their owners.
    // Construction and BState0 are distinct inputs to the manager.
    let owner_mission = input["owner_mission"].as_str().unwrap_or("guard");
    if owner_mission == "construction" || input["bstate"].as_i64() == Some(0) {
        sim.substrate.entities.install_building_up_for_test(
            master,
            crate::sim::components::BuildingUp::completing_in_ticks(30, 0),
            0,
        );
    }
    let owner_mission = match owner_mission {
        "construction" => MissionType::Construction,
        other => mission(other),
    };
    // The MissionClass start frame (`+0xC0`) the row supplies.
    let started = (i64::from(frame) + input["mission_start"].as_i64().unwrap_or(0)) as u32;
    sim.substrate
        .mission_assign_exact(master, MissionId::from_known(owner_mission), started)
        .unwrap();
    let mut slaves = BTreeMap::new();
    let mut nodes = Vec::new();
    for (index, node) in input["nodes"].as_array().into_iter().flatten().enumerate() {
        let slave = (node["slave"] != false).then(|| {
            let id = place_slave(sim, rules, node, master);
            slaves.insert(index as u64, id);
            id
        });
        let timer = node["timer"].as_array().map_or((0, 0), |t| {
            (t[0].as_i64().unwrap() as i32, t[1].as_i64().unwrap() as i32)
        });
        nodes.push(SlaveNode::for_test(
            slave,
            slave_state(node["state"].as_u64().unwrap()),
            CdTimer::from_raw(frame as i32 + timer.0, timer.1),
        ));
    }
    let manager_state = manager_state(input["manager_state"].as_u64().unwrap_or(5));
    let manager_frame = match input["manager_frame_ago"].as_i64() {
        Some(ago) => (i64::from(frame) - ago) as i32,
        None => input["manager_frame"].as_i64().unwrap_or(0) as i32,
    };
    sim.substrate
        .update_slave_manager(master, |manager| {
            manager.set_for_test(
                manager_state,
                manager_frame,
                nodes,
                CdTimer::started(frame as i32, 10),
            );
        })
        .expect("Enslaves= builds the manager");
    sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
    SlaveScene {
        scene,
        master,
        refinery,
        slaves,
    }
}

/// One oracle slave: constructed, then revealed at its cell's centre unless
/// it waits in limbo, with the row's missions, NavCom, Doing, Strength and
/// Storage, and the refinery as its SlaveOwner.
fn place_slave(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    node: &Value,
    master: u64,
) -> u64 {
    let frame = sim.session.binary_frame();
    let (x, y) = node.get("cell").map_or((15, 15), cell);
    let id = sim
        .construct_object_limbo_at_height(
            "SLAV",
            "Americans",
            x,
            y,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("slave");
    // make_slave supplies Object+9C's full XYZ after construction, including
    // held slaves. The constructor's zero Location is a separate input.
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.put_location(DriveCoord {
            x: i32::from(x) * 256 + 128,
            y: i32::from(y) * 256 + 128,
            z: 0,
        });
    }
    if node["limbo"] != true {
        let outcome = sim.try_reveal_entity_with_context(
            id,
            RevealRequest {
                position: RevealPosition::new(
                    x,
                    y,
                    0,
                    None,
                    SimFixed::from_num(128),
                    SimFixed::from_num(128),
                ),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
            UninitContext::new(rules),
        );
        assert!(
            matches!(outcome, RevealOutcome::Revealed { .. }),
            "slave reveal at ({x}, {y})"
        );
    }
    let current = mission(node["mission"].as_str().unwrap_or("guard"));
    sim.substrate
        .mission_assign_exact(id, MissionId::from_known(current), frame)
        .unwrap();
    if let Some(queued) = node["queued"].as_str() {
        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            MissionId::from_known(mission(queued)),
            0,
            frame,
            &LiveReadyInputProvider { rules },
        )
        .unwrap();
    }
    let (entity, health_col) = sim.substrate.entities.get_mut_with_health(id).unwrap();
    // The oracle writes the row's health to both Strength and EstimatedHealth.
    let health = node["health"].as_i64().unwrap_or(125) as i32;
    health_col.set_for_test(health);
    if let Some(doing) = node["doing"].as_i64() {
        entity
            .mission_leaf
            .set_infantry_doing_verified(doing as i32)
            .unwrap();
    }
    if let Some((nx, ny)) = node.get("nav").map(cell) {
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(nx, ny)));
    }
    let storage = node["storage"].as_array();
    let mut cargo = Vec::new();
    for (slot, kind, value) in [(0, ResourceType::Ore, 25), (1, ResourceType::Gem, 50)] {
        let count = storage.map_or(0, |s| s[slot].as_f64().unwrap() as usize);
        for _ in 0..count {
            cargo.push(CargoBale {
                tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(slot as u8),
                resource_type: kind,
                value,
            });
        }
    }
    entity.set_slave_for_test(SlaveLink::for_test(Some(master), cargo));
    sim.substrate
        .entities
        .estimated_health_mut_for_test(id)
        .unwrap()
        .reset(health);
    id
}

fn slave_state(raw: u64) -> SlaveState {
    [
        SlaveState::Ready,
        SlaveState::Scanning,
        SlaveState::Moving,
        SlaveState::Harvesting,
        SlaveState::Returning,
        SlaveState::Reloading,
        SlaveState::Dead,
    ][raw as usize]
}

fn manager_state(raw: u64) -> ManagerState {
    [
        ManagerState::Ready,
        ManagerState::Scanning,
        ManagerState::Travelling,
        ManagerState::Deploying,
        ManagerState::Deployed,
        ManagerState::Working,
        ManagerState::PackingUp,
    ][raw as usize]
}

/// The Scenario cursors the oracle reached, then `extra` more draws.
fn expected_cursors(seed: u64, native: &Value, extra: usize) -> Value {
    let mut rng = SimRng::new(seed);
    for _ in 0..10_000 {
        let view = rng.logical_view();
        if serde_json::json!([view.index_a, view.index_b]) == *native {
            for _ in 0..extra {
                rng.next_u32();
            }
            let view = rng.logical_view();
            return serde_json::json!([view.index_a, view.index_b]);
        }
        rng.next_u32();
    }
    panic!("native cursors {native} are not on the seed {seed} stream");
}

fn compare_state(s: &SlaveScene, row: &Value, context: &str) {
    let native = &row["state"];
    let sim = &s.scene.sim;
    let holder = s.holder();
    let manager = sim.substrate.slave_managers.get(holder).unwrap();
    let frame = sim.session.binary_frame() as i64;
    let nodes: Vec<Value> = manager
        .nodes()
        .iter()
        .map(|node| {
            serde_json::json!({
                "slave": node.slave().map(|id| s.index_of(id)),
                "state": node.state() as u8,
                "timer": [node.timer().start_frame(), node.timer().duration()],
            })
        })
        .collect();
    assert_eq!(Value::from(nodes), native["nodes"], "{context}: nodes");
    assert_eq!(
        manager.state() as i64,
        native["manager_state"].as_i64().unwrap(),
        "{context}: manager state"
    );
    assert_eq!(
        i64::from(manager.frame()),
        native["manager_frame"].as_i64().unwrap(),
        "{context}: manager frame"
    );
    assert_eq!(frame, native["frame"].as_i64().unwrap(), "{context}: frame");
    if !native["ai_timer"].is_null() {
        let timer = manager.ai_timer();
        assert_eq!(
            serde_json::json!([timer.start_frame(), timer.duration()]),
            native["ai_timer"],
            "{context}: manager AI timer"
        );
    }
    // The Slave Miner itself, unless its deploy converted it (the oracle
    // answers UnitClass::Deploy without converting).
    if !native["owner"].is_null() && holder == s.master {
        let (owner, owner_hot) = sim.substrate.entities.get_with_hot(s.master).unwrap();
        let expected = &native["owner"];
        assert_eq!(
            owner_hot.mission().current().raw() as i64,
            expected["mission"].as_i64().unwrap(),
            "{context}: owner mission"
        );
        assert_eq!(
            owner_hot.mission().queued().raw() as i64,
            expected["queued"].as_i64().unwrap(),
            "{context}: owner queued mission"
        );
        let nav = match owner.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
            None => Value::Null,
            Some(other) => panic!("{context}: owner NavCom {other:?}"),
        };
        assert_eq!(nav, expected["nav"], "{context}: owner NavCom");
        assert_eq!(
            u64::from(owner.seldom.mcv_deploy_pending.is_pending()),
            expected["deploy_pending"].as_u64().unwrap(),
            "{context}: owner deploy pending"
        );
    }
    // The refinery: the relocation's queued Selling selector (`+0xB4`),
    // independent of an already-current Selling mission, and its ArchiveTarget. The
    // relocation's +4F8 voice suppression is retained by the Techno owner;
    // its complete reader/voice controls live in slave_miner_pack_voice.json.
    if !native["building"].is_null() && holder == s.refinery {
        let (refinery, refinery_hot) = sim.substrate.entities.get_with_hot(s.refinery).unwrap();
        let expected = &native["building"];
        let queued = match expected["queued"].as_i64().unwrap() {
            -1 => false,
            19 => true,
            other => panic!("{context}: refinery queued mission {other}"),
        };
        assert_eq!(
            refinery_hot.mission().queued().known() == Some(MissionType::Selling),
            queued,
            "{context}: refinery Selling (undeploy)"
        );
        assert_eq!(
            refinery.deploy_voice_suppressed(),
            expected["silent"].as_u64().unwrap() != 0,
            "{context}: original relocation silencer"
        );
        let archive = match refinery.archive_target() {
            Some(TargetKind::Cell(x, y)) => serde_json::json!([x, y]),
            None => Value::Null,
            Some(other) => panic!("{context}: refinery archive {other:?}"),
        };
        assert_eq!(archive, expected["archive"], "{context}: refinery archive");
    }
    let mut compared: Vec<(u64, u64)> = s.slaves.iter().map(|(i, id)| (*i, *id)).collect();
    // A slave the call created stands for the oracle's supplied spare.
    for node in manager.nodes() {
        if let Some(id) = node.slave()
            && !s.slaves.values().any(|known| *known == id)
        {
            compared.push((SPARE, id));
        }
    }
    for (index, id) in compared {
        let context = format!("{context}: slave {index}");
        let expected = &native["slaves"][index.to_string()];
        let (entity, entity_hot) = sim
            .substrate
            .entities
            .get_with_hot(id)
            .unwrap_or_else(|| panic!("{context}: gone"));
        // The oracle's spare carries its fixture's Guard; a constructed
        // slave carries the MissionClass constructor's none.
        if index != SPARE {
            assert_eq!(
                entity_hot.mission().current().raw() as i64,
                expected["mission"].as_i64().unwrap(),
                "{context}: mission"
            );
            assert_eq!(
                entity_hot.mission().queued().raw() as i64,
                expected["queued"].as_i64().unwrap(),
                "{context}: queued"
            );
        }
        let nav = match entity.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
            None => Value::Null,
            Some(other) => panic!("{context}: NavCom {other:?}"),
        };
        assert_eq!(nav, expected["nav"], "{context}: NavCom");
        let archive = match entity.archive_target() {
            Some(TargetKind::Cell(x, y)) => serde_json::json!([x, y]),
            None => Value::Null,
            Some(other) => panic!("{context}: archive {other:?}"),
        };
        assert_eq!(archive, expected["archive"], "{context}: archive");
        assert_eq!(
            entity.mission_leaf.as_infantry().unwrap().doing() as i64,
            expected["doing"].as_i64().unwrap(),
            "{context}: Doing"
        );
        let count = |kind| {
            entity
                .seldom
                .slave
                .cargo()
                .iter()
                .filter(|bale| bale.resource_type == kind)
                .count() as f64
        };
        let storage = expected["storage"].as_array().unwrap();
        assert_eq!(
            (count(ResourceType::Ore), count(ResourceType::Gem)),
            (storage[0].as_f64().unwrap(), storage[1].as_f64().unwrap()),
            "{context}: Storage"
        );
        assert_eq!(
            i64::from(entity_hot.health().current()),
            expected["health"][0].as_i64().unwrap(),
            "{context}: Strength"
        );
        assert_eq!(
            i64::from(
                s.scene
                    .sim
                    .substrate
                    .entities
                    .estimated_health(entity.stable_id())
                    .unwrap()
                    .get()
            ),
            expected["health"][1].as_i64().unwrap(),
            "{context}: EstimatedHealth"
        );
        assert_eq!(
            entity.seldom.slave.owner() == Some(holder),
            expected["owner"].as_bool().unwrap(),
            "{context}: SlaveOwner"
        );
        assert_eq!(
            u64::from(s.scene.sim.substrate.entities.in_limbo(entity.stable_id())),
            expected["limbo"].as_u64().unwrap(),
            "{context}: limbo"
        );
        if index != SPARE {
            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            assert_eq!(
                serde_json::json!([coord.x, coord.y]),
                serde_json::json!([expected["coord"][0], expected["coord"][1]]),
                "{context}: coordinate"
            );
        }
    }
    for ore in row["input"]["ore"].as_array().into_iter().flatten() {
        let at = (
            ore[0].as_u64().unwrap() as u16,
            ore[1].as_u64().unwrap() as u16,
        );
        let key = format!("{},{}", at.0, at.1);
        let overlay = sim.map.overlay_grid.as_ref().unwrap().cell(at.0, at.1);
        let land = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(at.0, at.1)
            .unwrap()
            .land_type;
        assert_eq!(
            serde_json::json!([
                overlay.overlay_id.map_or(-1, i64::from),
                overlay.overlay_data,
                land
            ]),
            native["cells"][&key],
            "{context}: cell {key}"
        );
    }
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(
        i64::from(sim.houses[&owner].economy().credits()),
        native["balance"].as_i64().unwrap(),
        "{context}: balance"
    );
    let created = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == "create_slave")
        .count();
    // A deploy that converted constructed the refinery (its TechnoClass
    // constructor word), which the oracle's answered Deploy does not.
    let created = created + usize::from(holder != s.master);
    let view = sim.scenario_rng.logical_view();
    assert_eq!(
        serde_json::json!([view.index_a, view.index_b]),
        expected_cursors(
            row["input"]["seed"].as_u64().unwrap_or(1),
            &native["random_indices"],
            created
        ),
        "{context}: Scenario RNG cursors"
    );
}

fn rows<'a>(corpus: &'a Value, group: &str) -> impl Iterator<Item = (&'a Value, String)> {
    corpus[group]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row, row["input"]["name"].as_str().unwrap().to_string()))
        .filter(|(_, name)| !SKIPPED.contains(&name.as_str()))
}

/// The hand-off a refinery placed from production takes (`0x006B0D60`).
#[test]
fn placed_hand_off_matches_the_original() {
    let corpus = corpus();
    for (row, name) in rows(&corpus, "building_helper") {
        let mut s = row_scene(&row["input"]);
        assert_eq!(row["input"]["helper"], "placed_hand_off", "{name}");
        slave_manager_hand_off(&mut s.scene.sim.substrate, s.master);
        s.scene.sim.apply_call_follow_ups_for_test(&s.scene.rules);
        compare_state(&s, row, &name);
    }
}

#[test]
fn deploy_slaves_matches_the_original_unlimbo_and_scatter() {
    let corpus = corpus();
    for (row, name) in rows(&corpus, "deploy") {
        let mut s = row_scene(&row["input"]);
        s.scene.sim.deploy_slaves(
            s.master,
            &s.scene.rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default(),
        );
        compare_state(&s, row, &name);
    }
}

fn dig(s: &mut SlaveScene, slave: u64) -> (i32, bool) {
    let result = infantry_mission_harvest(
        s.scene.sim.playfield_bounds(),
        s.scene.sim.playfield_size_height(),
        &mut s.scene.sim.substrate,
        &mut s.scene.sim.interner,
        &s.scene.sim.terrain_objects,
        &s.scene.sim.ore_growth_config,
        &mut s.scene.sim.ore_growth_state,
        &s.scene.sim.session,
        &s.scene.sim.debug_tools,
        &s.scene.sim.object_placement_scope,
        &mut s.scene.sim.scenario_rng,
        &s.scene.sim.fog,
        &s.scene.sim.house_alliances,
        &mut s.scene.sim.lifecycle_test_events,
        &mut s.scene.sim.sound_events,
        &*s.scene.sim.team_script_vm,
        &s.scene.sim.houses,
        &mut s.scene.sim.map,
        &mut s.scene.sim.dirty_cells,
        &s.scene.sim.ares_firestorm,
        &s.scene.sim.trigger_runtime,
        slave,
        &s.scene.rules,
        Some(registry()),
    )
    .unwrap();
    s.scene.sim.apply_call_follow_ups_for_test(&s.scene.rules);
    result
}

fn deposit(s: &mut SlaveScene, slave: u64) {
    slave_deposit(
        &mut s.scene.sim.substrate,
        &s.scene.sim.interner,
        &mut s.scene.sim.terrain_objects,
        &s.scene.sim.session,
        &s.scene.sim.debug_tools,
        &mut s.scene.sim.native_unique_ids,
        &mut s.scene.sim.lifecycle_test_events,
        &mut s.scene.sim.projectiles,
        &mut s.scene.sim.waves,
        &mut s.scene.sim.houses,
        s.scene.sim.map.resolved_terrain.as_ref(),
        s.scene.sim.map.smudge_grid.as_ref(),
        &mut s.scene.sim.alpha_shapes,
        slave,
        s.master,
        &s.scene.rules,
    );
}

#[test]
fn full_infantry_harvesters_have_one_load_from_reinforcement_through_deposit() {
    let (row, _) = rows(corpus(), "slave_harvest")
        .find(|(_, name)| name == "h_cut_ore")
        .unwrap();
    let mut s = row_scene_edited(&row["input"], |text, _| {
        *text = text.replace("[SLAV]\n", "[SLAV]\nHarvester=yes\nPipScale=Tiberium\n");
    });
    let id = s.slaves[&0];
    let ore = CargoBale {
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
        resource_type: ResourceType::Ore,
        value: 25,
    };
    let sim = &mut s.scene.sim;
    assert!(sim.substrate.has_miner(id));
    sim.fill_reinforcement_storage(id, ore, 4);
    let owner = sim.substrate.entities.get(id).unwrap().owner();
    let funds = sim.houses[&owner].economy().available_money();
    let full = |s: &SlaveScene| {
        crate::sim::slave_manager::slave_is_full(
            &s.scene.sim.substrate,
            &s.scene.sim.interner,
            id,
            &s.scene.rules,
        )
    };
    let pips = |s: &SlaveScene| {
        let sim = &s.scene.sim;
        let rules = &s.scene.rules;
        let unit = sim.substrate.entities.get(id).unwrap();
        let kind = sim.object_type(unit.type_ref(), rules).unwrap();
        unit.techno_pip_fill_level(
            sim.substrate.miners.get(id),
            sim.substrate.capture_manager(id),
            kind,
            rules,
            None,
        )
    };
    assert_eq!(pips(&s), 3);
    assert!(full(&s));
    let before = crate::sim::tiberium::test_support::bales_at(&s.scene.sim, 15, 15);
    assert_eq!(dig(&mut s, id), (1, true));
    assert_eq!(
        crate::sim::tiberium::test_support::bales_at(&s.scene.sim, 15, 15),
        before
    );
    deposit(&mut s, id);
    assert_eq!(pips(&s), 0);
    assert!(!full(&s));
    assert_eq!(
        s.scene.sim.houses[&owner].economy().available_money(),
        funds + 100
    );
    assert_eq!(dig(&mut s, id), (150, false));
    let sim = &mut s.scene.sim;
    assert_eq!(sim.substrate.miners.get(id).unwrap().cargo(), [ore]);
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .slave
            .cargo()
            .is_empty()
    );

    // A previous save could hold both the initial load and later cuts.
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .slave
        .add_bales(ore, 3);
    let mut saved = crate::sim::snapshot_restore::ManagerStores::capture(sim);
    saved.install_decoded(sim);
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .slave
            .cargo()
            .is_empty()
    );
    assert_eq!(sim.substrate.miners.get(id).unwrap().cargo(), [ore; 4]);
    assert!(full(&s));
    deposit(&mut s, id);
    assert_eq!(
        s.scene.sim.houses[&owner].economy().available_money(),
        funds + 200
    );

    // A type gaining a miner after picking up ore must not strand the
    // old load. A capacity change must not consume any more of the field.
    let sim = &mut s.scene.sim;
    let rules = &s.scene.rules;
    let kind = sim
        .object_type(sim.substrate.entities.get(id).unwrap().type_ref(), rules)
        .unwrap();
    sim.substrate.remove_miner(id);
    sim.substrate.add_storage_bales(id, ore, 5);
    sim.substrate.change_miner_type(id, kind);
    assert_eq!(sim.substrate.miners.get(id).unwrap().cargo(), [ore; 5]);
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .slave
            .cargo()
            .is_empty()
    );
    let remaining = crate::sim::tiberium::test_support::bales_at(sim, 15, 15);
    assert_eq!(dig(&mut s, id), (150, false));
    assert_eq!(
        crate::sim::tiberium::test_support::bales_at(&s.scene.sim, 15, 15),
        remaining
    );
    deposit(&mut s, id);
    assert_eq!(pips(&s), 0);
    assert_eq!(
        s.scene.sim.houses[&owner].economy().available_money(),
        funds + 325
    );
}

#[test]
fn legacy_overflow_survives_resave_and_is_paid_on_the_first_return() {
    legacy_overflow_return(false);
}

#[test]
fn legacy_overflow_counts_towards_a_larger_hold_before_and_after_resaving() {
    legacy_overflow_return(true);
}

fn legacy_overflow_return(expand: bool) {
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
    use crate::sim::world::{SnapshotProcessState, retain_process_state_for_load};

    let (row, _) = rows(corpus(), "slave_harvest")
        .find(|(_, name)| name == "h_cut_ore")
        .unwrap();
    let mut s = row_scene_edited(&row["input"], |text, art| {
        *text = text.replace("[SLAV]\n", "[SLAV]\nHarvester=yes\nPipScale=Tiberium\n");
        if expand {
            *text = text.replace("0=SLAV\n", "0=SLAV\n1=BIGSLAV\n");
            text.push_str(
                "[BIGSLAV]\nStrength=125\nStorage=5\nHarvestRate=150\nSpeed=4\nSlaved=yes\n\
                 Harvester=yes\nPipScale=Tiberium\nMovementZone=Infantry\n\
                 Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
            );
            art.merge(&IniFile::from_str("[BIGSLAV]\nSequence=SlavSequence\n"));
        }
    });
    let id = s.slaves[&0];
    let ore = CargoBale {
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
        resource_type: ResourceType::Ore,
        value: 25,
    };
    let sim = &mut s.scene.sim;
    let owner = sim.entities().get(id).unwrap().owner();
    let funds = sim.houses[&owner].economy().available_money();
    sim.fill_reinforcement_storage(id, ore, 4);
    // A previous build dug a fifth bale even with a full load.
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .slave
        .add_bales(ore, 1);
    let mut first_visit = None;
    for pass in 0..2 {
        let bytes = GameSnapshot::save(&s.scene.sim, 0, 0, "legacy ore", 0);
        if expand && pass == 1 {
            first_visit = Some(dig(&mut s, id));
        }
        let sim = &mut s.scene.sim;
        let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
        retain_process_state_for_load(
            &mut loaded.substrate.raw_cell_occupation,
            &mut loaded.session,
            &mut loaded.main_rng,
            &mut loaded.mapgen_rng,
            &mut loaded.map.resolved_terrain,
            &mut loaded.map.shared_cell_dummy,
            SnapshotProcessState::Live(sim),
        );
        loaded.map.resolved_terrain = sim.map.resolved_terrain.clone();
        loaded.map.path_grid = sim.map.path_grid.clone();
        loaded.restore_after_snapshot_load().unwrap();
        loaded.resolve_type_handles(&s.scene.rules);
        *sim = loaded;
        if pass == 0 || !expand {
            assert_eq!(sim.substrate.miners.get(id).unwrap().cargo(), [ore; 4]);
            assert_eq!(sim.entities().get(id).unwrap().seldom.slave.cargo(), [ore]);
        }
        if expand && pass == 0 {
            let target = crate::rules::superweapon_type::DeliveryType {
                category: crate::rules::object_type::ObjectCategory::Infantry,
                id: "BIGSLAV".to_owned(),
            };
            assert!(sim.convert_techno_type(
                id,
                &target,
                &s.scene.rules,
                &mut crate::sim::world::FrameEffects::default(),
            ));
        }
    }
    let after_reload = dig(&mut s, id);
    if let Some(before_reload) = first_visit {
        assert_eq!(before_reload, after_reload, "resaving changed harvest");
    }
    assert_eq!(after_reload, (1, true), "guard on the next visit");
    let sim = &mut s.scene.sim;
    sim.ore_growth_config = crate::sim::ore_growth::OreGrowthConfig::disabled();
    let mut returning = false;
    for _ in 0..600 {
        let grid = path_grid_snapshot(&sim.map.path_grid);
        sim.advance_tick(
            &[],
            Some(&s.scene.rules),
            grid.as_deref(),
            Some(registry()),
            67,
        );
        let state = sim.substrate.slave_manager(s.master).unwrap().nodes()[0].state();
        returning |= state == SlaveState::Returning;
        if state == SlaveState::Reloading {
            break;
        }
    }
    assert!(returning);
    assert_eq!(sim.houses[&owner].economy().available_money(), funds + 125);
    assert_eq!(crate::sim::tiberium::test_support::bales_at(sim, 15, 15), 5);
    assert!(sim.substrate.miners.get(id).unwrap().cargo().is_empty());
    assert!(
        sim.entities()
            .get(id)
            .unwrap()
            .seldom
            .slave
            .cargo()
            .is_empty()
    );
    deposit(&mut s, id);
    assert_eq!(
        s.scene.sim.houses[&owner].economy().available_money(),
        funds + 125
    );
}

#[test]
fn slave_mission_harvest_matches_the_original_dig() {
    let corpus = corpus();
    for (row, name) in rows(&corpus, "slave_harvest") {
        let mut s = row_scene(&row["input"]);
        let slave = s.slaves[&0];
        let (delay, guard) = dig(&mut s, slave);
        if guard {
            let frame = s.scene.sim.session.binary_frame();
            mission_queue_exact(
                &s.scene.sim.substrate.occupancy,
                &mut s.scene.sim.substrate.entities,
                &mut s.scene.sim.substrate.miners,
                &s.scene.sim.interner,
                &s.scene.sim.houses,
                s.scene.sim.map.resolved_terrain.as_ref(),
                s.scene.sim.session.binary_frame(),
                slave,
                MissionId::from_known(MissionType::Guard),
                0,
                frame,
                &LiveReadyInputProvider {
                    rules: crate::rules::ruleset::RuleSet::empty_for_test(),
                },
            )
            .unwrap();
        }
        assert_eq!(
            i64::from(delay),
            row["delay"].as_i64().unwrap(),
            "{name}: delay"
        );
        compare_state(&s, row, &name);
    }
}

#[test]
fn slave_deposit_matches_the_original_payment() {
    let corpus = corpus();
    for (row, name) in rows(&corpus, "deposit") {
        let mut s = row_scene(&row["input"]);
        let slave = s.slaves[&0];
        deposit(&mut s, slave);
        compare_state(&s, row, &name);
    }
}

#[test]
fn slave_miner_kick_matches_the_original_guard_and_area_guard() {
    let corpus = corpus();
    for (row, name) in rows(&corpus, "unit_mission") {
        let mut s = row_scene(&row["input"]);
        let mission = mission(row["input"]["owner_mission"].as_str().unwrap());
        let sim = &mut s.scene.sim;
        let rules = &s.scene.rules;
        let kicked = slave_master_kick_due(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.object_placement_scope,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            &sim.map,
            &sim.ares_firestorm,
            s.master,
            rules,
            Some(registry()),
        )
        .unwrap()
        .decide(|native| {
            let answer =
                crate::sim::ext_modules::harvest_cell_ask(&sim.trigger_runtime, s.master, native)
                    .and_then(|ask| sim.decide(rules, ask).answer);
            crate::sim::ext_modules::harvest_cell_answer(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                native,
                answer,
            )
        })
        .then(|| {
            crate::sim::slave_manager::slave_master_kick(
                &mut sim.substrate,
                &mut sim.scenario_rng,
                rules,
                s.master,
                mission,
            )
        });
        assert_eq!(
            kicked.is_some(),
            row["kicked"].as_bool().unwrap(),
            "{name}: kicked"
        );
        if let Some(delay) = kicked {
            assert_eq!(
                i64::from(delay),
                row["delay"].as_i64().unwrap(),
                "{name}: delay"
            );
        }
        compare_state(&s, row, &name);
    }
}

/// FindDeployCell's Find_Nearby_Passable_Cell and GetZoneID arguments as the
/// oracle recorded them at the calls (`0x006B0417`, `0x006B0400`), against
/// the request VERA builds. The zone value itself is the oracle's answer;
/// the obstacle gate and quadrant skip, which VERA's search does not carry,
/// are pushed as 0.
#[test]
fn deploy_cell_search_matches_the_recorded_native_arguments() {
    let corpus = corpus();
    let mut compared = 0;
    for group in ["unit_manager", "unit_helper", "relocation"] {
        // The row's Slave Miner stands at (15, 15); the refinery's own cell
        // (`vt+0x1B8`) is its north-west one. YAREFN is 2x2 either way.
        let owner = if group == "relocation" {
            (YAREFN_NW.0 as i16, YAREFN_NW.1 as i16)
        } else {
            (15, 15)
        };
        for row in corpus[group].as_array().unwrap() {
            let name = row["input"]["name"].as_str().unwrap();
            let events = row["events"].as_array().unwrap();
            let Some(query) = events.iter().find(|event| event[0] == "deploy_cell_query") else {
                continue;
            };
            let zone = events
                .iter()
                .find(|event| event[0] == "zone")
                .unwrap_or_else(|| panic!("{name}: GetZoneID precedes the search"));
            let seed = (
                query[1][0].as_u64().unwrap() as u16,
                query[1][1].as_u64().unwrap() as u16,
            );
            let search = DeployCellSearch::new(owner, seed, (2, 2));
            assert_eq!(
                *query,
                serde_json::json!([
                    "deploy_cell_query",
                    [search.seed.0, search.seed.1],
                    search.speed_type as i64,
                    query[3],
                    search.movement_zone as i64,
                    i64::from(search.bridge_aware),
                    search.footprint.0,
                    search.footprint.1,
                    i64::from(search.reject_any_overlay),
                    i64::from(search.check_height),
                    0,
                    i64::from(search.allow_bridge_cells),
                    [search.target.0, search.target.1],
                    0,
                    i64::from(search.check_occupancy),
                ]),
                "{name}: Find_Nearby_Passable_Cell arguments"
            );
            assert_eq!(
                *zone,
                serde_json::json!([
                    "zone",
                    [search.zone_cell.0, search.zone_cell.1],
                    search.zone_movement_zone as i64,
                    i64::from(search.zone_check_bridge),
                ]),
                "{name}: GetZoneID arguments"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 11, "every recorded search");
}

#[test]
fn replay_covers_every_row() {
    let corpus = corpus();
    let total: usize = [
        "ai_update",
        "manager",
        "deploy",
        "slave_harvest",
        "deposit",
        "unit_manager",
        "unit_helper",
        "unit_mission",
        "relocation",
        "building_helper",
    ]
    .iter()
    .map(|group| corpus[*group].as_array().unwrap().len())
    .sum();
    assert_eq!(total, 104);
    assert_eq!(SKIPPED.len(), 3);
}
