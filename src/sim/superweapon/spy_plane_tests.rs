//! The Spy Plane (`spy_plane`, `aircraft::spyplane_mission`): its native
//! comparisons against `tools/superweapon_oracle.json` (`spy_plane_launch`,
//! `send_spy_planes`, `spyplane_missions`; `--check` regenerates them), and
//! flights on retail rules through production frames.

use super::chronosphere_tests::{charge_super, click, retail_rules_binding, step, world_with};
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::combat::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::edge_cell::{Edge, find_paradrop_edge_cell};
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

const SPY_PLANE: &str = "SpyPlaneSpecial";
const TARGET: (u16, u16) = (40, 40);
const FLY: &str = "{4A582746-9839-11D1-B709-00A024DDAFD1}";

pub(super) fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

pub(super) fn rows<'a>(oracle: &'a Value, section: &str) -> &'a [Value] {
    oracle[section].as_array().unwrap()
}

pub(super) fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

pub(super) fn flag(row: &Value, key: &str) -> bool {
    row[key].as_bool().unwrap()
}

/// The row's events named `name`, in order.
pub(super) fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

/// A replay's rules: SPYP as retail authors it, with the row's camera keys
/// and weapon.
struct Keys {
    /// `AllyParaDropInf=`/`AllyParaDropNum=` entries.
    planes: usize,
    /// Whether `[AircraftTypes]` names SPYP.
    known: bool,
    /// `SpyCameraWeapon`'s `Range=`, in leptons, and `Damage=`.
    range: i32,
    damage: i32,
    /// `SpyPlaneCamera=` (else absent) and `SpyPlaneCameraFrames=`.
    camera: bool,
    frames: i32,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            planes: 1,
            known: true,
            range: 5120,
            damage: 6,
            camera: true,
            frames: 12,
        }
    }
}

fn rules(keys: &Keys) -> RuleSet {
    let infantry = vec!["E1"; keys.planes].join(",");
    let counts = vec!["1"; keys.planes].join(",");
    let aircraft = if keys.known { "0=SPYP\n" } else { "" };
    let camera = if keys.camera {
        "SpyPlaneCamera=SpyPlaneSnapshot\n"
    } else {
        ""
    };
    let ini = IniFile::from_str(&format!(
        "[General]\nAllyParaDropInf={infantry}\nAllyParaDropNum={counts}\nFlightLevel=1500\n\
         [AudioVisual]\n{camera}SpyPlaneCameraFrames={frames}\n\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n{aircraft}[BuildingTypes]\n\
         [SuperWeaponTypes]\n0={SPY_PLANE}\n[{SPY_PLANE}]\nType=SpyPlane\n[E1]\nStrength=125\n\
         [SPYP]\nStrength=200\nSpeed=15\nROT=2\nFlyBy=yes\nLandable=no\nSelectable=no\n\
         Sight=0\nPrimary=SpyCameraWeapon\nLocomotor={FLY}\n\
         [SpyCameraWeapon]\nDamage={damage}\nRange={range}\nROF=10\n",
        frames = keys.frames,
        damage = keys.damage,
        range = f64::from(keys.range) / 256.0,
    ));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_sound_references(&ini, &sounds("[SoundList]\n0=SpyPlaneSnapshot\n"));
    rules
}

fn sounds(ini: &str) -> SoundRegistry {
    SoundRegistry::from_ini(&IniFile::from_str(ini))
}

/// Retail rules with their `[AudioVisual]` sounds resolved against retail
/// SOUNDMD, as the production rules owner binds them.
fn retail_rules() -> Option<RuleSet> {
    let mut rules = retail_rules_binding(&[])?;
    let (rules_ini, _) = crate::rules::retail_ini_fixture::retail_rules_and_art()?;
    let soundmd = crate::rules::retail_ini_fixture::retail_ini("soundmd.ini")?;
    rules.bind_type_sound_references(&rules_ini, &SoundRegistry::from_ini(&soundmd));
    Some(rules)
}

/// `rules` on a flat 64-cell map whose `Size=` is 32 by 32 with LocalSize
/// 2,4,28,22: the North edge runs along cells whose coordinates sum to 36,
/// the diamond ends at 96, and the target (40, 40) is well inside.
pub(super) fn world(rules: RuleSet) -> (RuleSet, Simulation, InternedId) {
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_raw_local_size(
        32,
        32,
        [2, 4, 28, 22],
    )));
    sim.set_playfield_size_height_for_test(Some(32));
    sim.fog.set_width_for_test(64);
    sim.fog.set_height_for_test(64);
    (rules, sim, americans)
}

/// Bind the original reader's authored Edge control through the same map and
/// House owners as campaign loading. The requested edge is supplied by the
/// original send-body corpus; its textual input comes from ReadEdge475980.
pub(super) fn install_campaign_edge(sim: &mut Simulation, owner: InternedId, edge: i32) {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/campaign_start_houses.json",
    ))
    .unwrap();
    let control = native["edge_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["default"] == -1 && row["result"] == edge)
        .expect("original Edge control");
    let name = sim.interner.resolve(owner);
    let mut houses = IniSection::new("Houses".to_owned());
    houses.set("0", name);
    let mut body = IniSection::new(name.to_owned());
    if let Some(value) = control["sections"]["Control"]["Edge"].as_str() {
        body.set("Edge", value);
    }
    let ini = IniFile::from_sections_for_test([houses, body]);
    let roster = crate::map::houses::parse_house_roster(&ini, &[], None);
    let read = roster.houses[0].read_scenario_parameters(&ini, 1);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.initialize_scenario_parameters(read, None, None);
    assert_eq!(house.authored_edge(), edge);
}

/// Launch case 8 ([`super::spy_plane::launch`]) for `owner`'s Super
/// `sw_type` at `cell`, as the Super's launch makes it: the planes it leaves
/// fly right after.
fn launch_spy_planes(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    cell: (u16, u16),
) {
    super::spy_plane::launch(
        &mut sim.substrate.call_follow_ups,
        &mut sim.sound_events,
        &sim.map,
        &sim.super_weapons,
        rules,
        owner,
        sw_type,
        cell,
    );
    sim.apply_call_follow_ups_for_test(rules);
}

fn spy_planes(sim: &Simulation) -> Vec<u64> {
    sim.substrate
        .entities
        .values_with_status()
        .filter(|(entity, status)| {
            sim.interner.resolve(entity.type_ref()) == "SPYP" && !status.is_dying()
        })
        .map(|(entity, _)| entity.stable_id())
        .collect()
}

/// The camera's sounds: `SpyPlaneCamera=` bound to its SOUNDMD entry, which
/// retail spells `SpyPlaneSnapShot` (`VocClass::FindIndex` ignores case).
fn camera_sounds(rules: &RuleSet, sim: &Simulation) -> usize {
    sim.sound_events
        .iter()
        .filter(|event| {
            matches!(event, SimSoundEvent::VocAt { sound_id, .. }
                if sound_id.name_in(rules).eq_ignore_ascii_case("SpyPlaneSnapshot"))
        })
        .count()
}

/// The edge an oracle event names (`Edge` order: North, East, South, West).
pub(super) fn edge(event: &Value) -> Edge {
    Edge::from_index(u8::try_from(int(&event[1])).unwrap()).unwrap()
}

/// The cell `find_paradrop_edge_cell` picks on `edge` from the current
/// Scenario stream, `draws` words in.
pub(super) fn expected_pick(sim: &Simulation, edge: Edge, draws: usize) -> (u16, u16) {
    let mut rng = sim.scenario_rng.clone();
    for _ in 0..draws {
        rng.next_u32();
    }
    find_paradrop_edge_cell(
        sim.playfield_bounds(),
        sim.map.resolved_terrain.as_ref(),
        edge,
        &mut rng,
    )
    .unwrap()
}

/// Launch case 8: one plane per AllyParaDrop entry, each taking the clicked
/// cell as its target, only for a charged Super, a known SPYP and a real
/// cell. The player's launch drops the queued `EVA_SpyPlaneReady`
/// whatever was sent; VERA reports every launch and the app drops the line
/// for its player (`launch_drops_ready_line`).
#[test]
fn launch_case_eight_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "spy_plane_launch");
    assert!(rows.len() > 10);
    for row in rows {
        let sent = events(row, "send_spy_planes").count();
        if !flag(row, "charged") {
            // ClickFire admits only a charged Super; case 8 checks again.
            assert_eq!(row["events"], json!([]), "{row}");
            continue;
        }
        assert_eq!(
            events(row, "find_aircraft_type").next(),
            Some(&json!(["find_aircraft_type", "SPYP"]))
        );
        let eva: Vec<Value> = events(row, "vox_find").cloned().collect();
        let expected = if flag(row, "player") {
            vec![json!(["vox_find", "EVA_SpyPlaneReady"])]
        } else {
            vec![]
        };
        assert_eq!(eva, expected, "{row}");
        let (infantry, counts) = (int(&row["counts"][0]), int(&row["counts"][1]));
        if infantry != counts || infantry == 0 {
            // The plane-count RESIDUAL in `spy_plane`'s module doc.
            assert_eq!(sent, 0, "{row}");
            continue;
        }
        for event in events(row, "send_spy_planes") {
            // One plane each, Mission_SpyplaneApproach, the clicked cell as
            // its target, no destination.
            assert_eq!(
                event,
                &json!(["send_spy_planes", 5, 1, 30, "target", "null"])
            );
        }
        let keys = Keys {
            planes: infantry as usize,
            known: int(&row["type_index"]) != -1,
            ..Keys::default()
        };
        let (rules, mut sim, americans) = world(rules(&keys));
        let cell = if row["cell"] == "real" {
            TARGET
        } else {
            (200, 200)
        };
        let sw_type = sim.interner.intern(SPY_PLANE);
        launch_spy_planes(&mut sim, &rules, americans, sw_type, cell);
        assert_eq!(spy_planes(&sim).len(), sent, "{row}");
        let reports = sim
            .sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::SuperWeaponLaunched { .. }))
            .count();
        assert_eq!(reports, 1, "{row}");
    }
}

/// SendSpyPlanes with case 8's arguments: the plane is mission-only before
/// its edge is picked (the house's own edge, `GetEdge`), queues
/// Mission_SpyplaneApproach, targets the clicked cell, Unlimbos at the picked
/// cell's centre facing North inside the ScenarioInit bracket, and starts
/// its mission at once.
#[test]
fn send_spy_planes_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "send_spy_planes");
    assert!(rows.len() > 8);
    let mut authored_replayed = 0;
    for row in rows {
        let events: Vec<&Value> = row["events"].as_array().unwrap().iter().collect();
        let created = events.iter().find(|event| event[0] == "create").unwrap();
        // CreateObject runs inside the ScenarioInit bracket.
        assert_eq!(created[1], 1, "{row}");
        if created[2] == false {
            // No object: nothing else runs, so no pick draws.
            assert_eq!(events.len(), 1, "{row}");
            continue;
        }
        let names: Vec<&str> = events
            .iter()
            .map(|event| event[0].as_str().unwrap())
            .collect();
        let tail = if int(&row["returned"]) == 1 {
            "commence"
        } else {
            "delete"
        };
        assert_eq!(
            names,
            [
                "create",
                "pick_cell_on_edge",
                "queue",
                "target",
                "unlimbo",
                tail
            ],
            "{row}"
        );
        let pick = events[1];
        assert_eq!(pick[2], "0xb04c38");
        assert_eq!(
            pick.as_array().unwrap()[4..],
            [json!(4), json!(1), json!(0), json!([1])]
        );
        assert_eq!(events[2], &json!(["queue", 0, 30, 0]));
        assert_eq!(events[3], &json!(["target", 0, "target"]));
        // Unlimbo at the picked cell's centre, height 0, facing North,
        // ScenarioInit raised again.
        let unlimbo = events[4];
        let requested = &row["picks"][0];
        let centre = |axis: usize| int(&requested[axis]) * 256 + 128;
        assert_eq!(unlimbo[2], json!([centre(0), centre(1), 0]), "{row}");
        assert_eq!(unlimbo[3], 0, "{row}");
        assert_eq!(unlimbo[4], 1, "{row}");
        if tail == "delete" {
            // A refused Unlimbo deletes the plane.
            continue;
        }
        let edge_field = int(&row["edge"]);
        let waypoint_edge = int(&row["waypoint_edge"]);
        let own = edge(pick);

        let (rules, mut sim, americans) = world(rules(&Keys::default()));
        if (0..=3).contains(&edge_field) {
            install_campaign_edge(&mut sim, americans, edge_field);
            authored_replayed += 1;
        } else {
            assert_eq!(
                own,
                Edge::own_edge(u8::try_from(waypoint_edge).unwrap_or(u8::MAX)),
                "{row}"
            );
        }
        sim.houses
            .get_mut(&americans)
            .unwrap()
            .set_waypoint_edge_for_test(u8::try_from(waypoint_edge).unwrap_or(u8::MAX));
        // The plane's constructor draws one word before the pick.
        let expected = expected_pick(&sim, own, 1);
        let sw_type = sim.interner.intern(SPY_PLANE);
        launch_spy_planes(&mut sim, &rules, americans, sw_type, TARGET);
        let [id] = spy_planes(&sim)[..] else {
            panic!("one plane");
        };
        let (plane, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
        assert!(sim.substrate.entities.mission_only(id).get());
        assert_eq!(
            hot.mission().current(),
            MissionId::from_known(MissionType::SpyplaneApproach)
        );
        assert_eq!(hot.mission().queued(), MissionId::NONE);
        assert_eq!(
            sim.substrate.entities.attack_target_of(id),
            Some(TargetKind::Cell(TARGET.0, TARGET.1))
        );
        assert_eq!(plane.navigation.nav_com(), None);
        assert_eq!(
            (plane.position.rx(), plane.position.ry()),
            expected,
            "{row}"
        );
        assert_eq!(
            (plane.position.sub_x(), plane.position.sub_y()),
            (SimFixed::from_num(128), SimFixed::from_num(128))
        );
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(id, sim.session.binary_frame())
                .unwrap(),
            0
        );
    }
    assert_eq!(authored_replayed, 1);
}

/// A real launch reaches its first camera before Foot's next sight refresh.
/// RevealArea visits the center before its neighbors; the camera's final
/// Map567DA0 call (4156D1) must then store the fully open ground frame there.
#[test]
fn retail_spy_plane_camera_finishes_its_ground_edge_frames() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    sim.session.set_current_house_for_test(Some(americans));
    charge_super(&mut sim, americans, SPY_PLANE);
    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one stock Spy Plane");
    };

    for _ in 0..3000 {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        if camera_sounds(&rules, &sim) == 0 {
            continue;
        }
        let source = sim.fog.source_sight(plane, americans).unwrap();
        assert!(source.latched, "the first camera survives this Foot visit");
        assert_eq!(source.radius, 6, "stock camera Damage, not SPYP Sight=0");
        let center = crate::sim::vision::sight_border_cells(source.origin, 9, 0)[0];
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(
            sim.map.resolved_terrain.as_ref().unwrap(),
        );
        assert_eq!(
            sim.fog
                .map_cell_edge_frame(americans, center, false, Some(&cells)),
            -1,
            "all eight neighbors opened during this camera"
        );
        assert_eq!(
            sim.fog.by_owner_mut_for_test()[&americans]
                .map_cell_edge_cache_for_test(center)
                .0[0],
            -1,
            "4156D1 must replace the center's early RevealArea edge frame"
        );
        return;
    }
    panic!("the stock Spy Plane never took a camera snapshot");
}

/// An enemy camera runs its border on the current client's map even though
/// RevealArea refuses that enemy's sight. Capture's UpdateReveal70187B has
/// no border suffix, so it supplies fresh ground with an early center frame.
#[test]
fn retail_enemy_spy_plane_refreshes_existing_player_ground_without_revealing() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, player) = world(rules);
    sim.session.set_current_house_for_test(Some(player));
    let computer = sim.interner.get("Russians").unwrap();
    sim.houses
        .get_mut(&computer)
        .unwrap()
        .set_enemy_house_for_test(Some(player));
    sim.houses
        .get_mut(&player)
        .unwrap()
        .set_base_center_for_test(Some(TARGET));
    charge_super(&mut sim, computer, SPY_PLANE);
    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        computer,
        None,
        &mut FrameEffects::default(),
    );
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one computer Spy Plane");
    };

    let mut center = None;
    for _ in 0..3000 {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        // Leave time for the next 16-frame camera before Logic's periodic
        // 120-frame edge sweep can repair the newly captured tank's border.
        if camera_sounds(&rules, &sim) > 0 && sim.session.binary_frame() % 120 < 95 {
            let source = sim.fog.source_sight(plane, player).unwrap();
            assert_eq!(source.radius, 6);
            assert!(sim.fog.sight_admission(plane, player).is_none());
            center = Some(crate::sim::vision::sight_border_cells(source.origin, 9, 0)[0]);
            break;
        }
    }
    let center = center.expect("an Approach camera before the periodic sweep");
    assert!(!sim.fog.is_cell_revealed(player, center.0, center.1));
    let tank = sim
        .spawn_object("MTNK", "Russians", center.0, center.1, 0, &rules)
        .expect("a ground tank below the plane");
    sim.change_owner_with_rules(tank, player, &rules, None, &mut FrameEffects::default());
    assert!(sim.fog.is_cell_revealed(player, center.0, center.1));
    assert_eq!(
        sim.fog.by_owner_mut_for_test()[&player]
            .map_cell_edge_cache_for_test(center)
            .0[0],
        -2,
        "capture reveals the center before its neighbors"
    );

    for _ in 0..20 {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        if camera_sounds(&rules, &sim) > 0 {
            assert!(sim.fog.sight_admission(plane, player).is_none());
            assert_eq!(
                sim.fog.by_owner_mut_for_test()[&player]
                    .map_cell_edge_cache_for_test(center)
                    .0[0],
                -1,
                "the enemy camera refreshes existing player ground frames"
            );
            assert!(!sim.fog.is_cell_revealed(player, TARGET.0, TARGET.1));
            return;
        }
    }
    panic!("the next Approach camera must run at the stock 16-frame interval");
}

/// The player's Spy Plane on retail rules, from the click through
/// production frames. AllyParaDrop authors one entry, so one SPYP enters at
/// the Americans' North edge (its cells sum to 36 on this map) in
/// Mission_SpyplaneApproach with the clicked cell as its Target. Within its
/// camera weapon's 20 cells it photographs (`SpyPlaneSnapshot`, `Damage=6`
/// cells of shroud), within three cells it turns to Overfly, and it flies on
/// straight, photographing without the sound, until it leaves the map's
/// `Size=` diamond, where it is removed. It never fires the camera weapon.
/// The Super recharges.
#[test]
fn retail_spy_plane_photographs_the_target_and_leaves() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    let sw_type = charge_super(&mut sim, americans, SPY_PLANE);
    assert!(!sim.fog.is_cell_revealed(americans, TARGET.0, TARGET.1));

    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);

    assert!(!sim.super_weapons[&americans][&sw_type].is_ready);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one plane");
    };
    let (entity, hot) = sim.substrate.entities.get_with_hot(plane).unwrap();
    assert_eq!(entity.owner(), americans);
    assert!(sim.substrate.entities.mission_only(plane).get());
    assert_eq!(
        hot.mission().current(),
        MissionId::from_known(MissionType::SpyplaneApproach)
    );
    assert_eq!(
        sim.substrate.entities.attack_target_of(plane),
        Some(TargetKind::Cell(TARGET.0, TARGET.1))
    );
    assert_eq!(entity.position.rx() + entity.position.ry(), 36);

    let revealed = |sim: &Simulation| {
        (0..64u16)
            .flat_map(|x| (0..64u16).map(move |y| (x, y)))
            .filter(|&(x, y)| sim.fog.is_cell_revealed(americans, x, y))
            .count()
    };
    let mut frames = 0;
    let mut snapshots = 0;
    let mut overfly = None;
    let mut saw_body_counter_advance = false;
    while sim.substrate.entities.contains(plane) {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        frames += 1;
        snapshots += camera_sounds(&rules, &sim);
        let current = sim.substrate.entities.hot_of(plane).map(|hot| {
            saw_body_counter_advance |= hot.body_frame_counter().get() != 0;
            hot.mission().current()
        });
        if overfly.is_none() && current == Some(MissionId::from_known(MissionType::SpyplaneOverfly))
        {
            overfly = Some(revealed(&sim));
        }
        assert!(sim.projectiles.is_empty(), "the camera never fires");
        assert!(frames < 3000, "the plane never left");
    }
    let at_overfly = overfly.expect("no Overfly");
    assert!(
        saw_body_counter_advance,
        "Aircraft414DA3 reaches Foot4DA886: the flying SPYP body counter must advance"
    );
    assert!(snapshots > 0, "no snapshot");
    assert!(sim.fog.is_cell_revealed(americans, TARGET.0, TARGET.1));
    // Overfly photographs on past the target, silently.
    assert!(revealed(&sim) > at_overfly);
    assert!(!sim.fog.is_cell_revealed(americans, 60, 5));
}

/// The Super Weapons option off (`0x00A8B263`) withholds only the
/// `DisableableFromShell=` types, which retail's Spy Plane is not, through
/// the production frames: both houses' radars grant it at the first frame
/// while the silo grants nothing, its charge runs out in the frame's Super
/// pass, and the click flies the plane.
#[test]
fn retail_spy_plane_flies_with_super_weapons_off() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.session.game_options_mut_for_test().super_weapons = false;
    for (kind, owner, at) in [
        // Native Grant pauses a fresh Super in low power even when its
        // type is not IsPowered. This option test supplies working power.
        ("NANRCT", "Americans", (20, 24)),
        ("NARADR", "Americans", (24, 24)),
        ("NAMISL", "Americans", (28, 24)),
        ("NANRCT", "Russians", (20, 32)),
        ("NARADR", "Russians", (24, 32)),
    ] {
        sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} stands"));
    }
    let spy_plane = sim.interner.intern(SPY_PLANE);
    let nuke = sim.interner.intern("NukeSpecial");
    let granted = |sim: &Simulation, owner: InternedId, sw_type: InternedId| {
        sim.super_weapons
            .get(&owner)
            .and_then(|supers| supers.get(&sw_type))
            .is_some_and(|instance| instance.is_active)
    };

    step(&mut sim, &rules);
    assert!(!sim.power_states[&americans].is_low_power());
    assert!(!sim.power_states[&russians].is_low_power());
    assert!(granted(&sim, americans, spy_plane));
    assert!(granted(&sim, russians, spy_plane));
    assert!(!granted(&sim, americans, nuke));

    let instance = sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&americans)
        .and_then(|supers| supers.get_mut(&spy_plane))
        .unwrap();
    instance.charge_start_tick -= instance.charge_duration;
    step(&mut sim, &rules);
    assert!(sim.super_weapons[&americans][&spy_plane].is_ready);

    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);
    assert!(!sim.super_weapons[&americans][&spy_plane].is_ready);
    assert_eq!(spy_planes(&sim).len(), 1);
}

/// The computer's Spy Plane on retail rules, through AI_TryFireSW's
/// GroundRallyPoint arm (`0x00509CD0`): its enemy's base cell is passable,
/// so the plane's Target is two cells past it on both axes.
#[test]
fn retail_computer_sends_its_spy_plane_past_the_enemy_base() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_base_center_for_test(Some(TARGET));
    let sw_type = charge_super(&mut sim, russians, SPY_PLANE);

    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!sim.super_weapons[&russians][&sw_type].is_ready);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one plane");
    };
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(entity.owner(), russians);
    assert_eq!(
        sim.substrate.entities.attack_target_of(plane),
        Some(TargetKind::Cell(TARGET.0 + 2, TARGET.1 + 2))
    );
}

#[test]
fn phobos_spawn_distance_height_and_target_facing() {
    let Some(mut rules) = retail_rules() else {
        return;
    };
    rules.set_phobos_for_test(true);
    {
        let ty = rules.object_mut_for_test("SPYP").expect("SPYP type");
        ty.spawn_distance_from_target = Some(2 * 256);
        ty.spawn_height = Some(1200);
    }
    let (rules, mut sim, americans) = world(rules);
    charge_super(&mut sim, americans, SPY_PLANE);
    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);

    let [plane] = spy_planes(&sim)[..] else {
        panic!("one plane");
    };
    let (entity, core) = sim.substrate.entities.get_with_core(plane).unwrap();
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        core.status().on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    let target = [
        i32::from(TARGET.0) * 256 + 128,
        i32::from(TARGET.1) * 256 + 128,
    ];
    let dx = i64::from(coord.x) - i64::from(target[0]);
    let dy = i64::from(coord.y) - i64::from(target[1]);
    let distance = ((dx * dx + dy * dy) as f64).sqrt();
    assert!(
        (distance - 512.0).abs() <= 2.0,
        "spawn is two cells from the target, got {distance}"
    );
    assert_eq!(
        crate::sim::movement::air_movement::current_fly_height(
            entity,
            core.status().on_bridge(),
            sim.map.resolved_terrain.as_ref()
        ),
        1200
    );
    assert_eq!(
        core.body_facing().destination(),
        crate::util::direction_tables::facing16_between([coord.x, coord.y], target)
    );
}
