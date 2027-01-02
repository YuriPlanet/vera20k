use super::*;
use crate::sim::timer::CdTimer;
use serde_json::Value;

/// A sparse row merged over the corpus defaults, as the oracle's `resolve`
/// does: groups merge per key (cell verdicts one level deeper) and weapons
/// per slot (null is an empty slot, at least two slots).
fn resolve(defaults: &Value, row: &Value) -> Value {
    let mut full = defaults.clone();
    let full_map = full.as_object_mut().unwrap();
    for (key, given) in row.as_object().unwrap() {
        match key.as_str() {
            "name" | "covers" => {}
            "weapons" => {
                let base = &defaults["weapons"][0];
                let given = given.as_array().unwrap();
                let slots: Vec<Value> = (0..given.len().max(2))
                    .map(|slot| match given.get(slot) {
                        Some(Value::Null) => Value::Null,
                        other => {
                            let mut weapon = base.clone();
                            if let Some(Value::Object(fields)) = other {
                                for (field, value) in fields {
                                    weapon[field] = value.clone();
                                }
                            }
                            weapon
                        }
                    })
                    .collect();
                full_map.insert(key.clone(), Value::Array(slots));
            }
            _ => match given {
                Value::Object(fields) => {
                    let group = full_map.get_mut(key).unwrap();
                    for (field, value) in fields {
                        match (&mut group[field], value) {
                            (Value::Object(cell), Value::Object(update)) => {
                                for (name, part) in update {
                                    cell.insert(name.clone(), part.clone());
                                }
                            }
                            (slot, value) => *slot = value.clone(),
                        }
                    }
                }
                value => {
                    full_map.insert(key.clone(), value.clone());
                }
            },
        }
    }
    full
}

fn int(value: &Value) -> i32 {
    match value {
        Value::Bool(flag) => i32::from(*flag),
        value => value.as_i64().unwrap() as i32,
    }
}

fn flag(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Null => false,
        value => value.as_i64().unwrap() != 0,
    }
}

/// A binary64 input: a JSON number, or "0x" and its 16 hex digits of bits.
fn float(value: &Value) -> f64 {
    match value {
        Value::String(bits) => {
            f64::from_bits(u64::from_str_radix(bits.trim_start_matches("0x"), 16).unwrap())
        }
        value => value.as_f64().unwrap(),
    }
}

fn link(value: &Value) -> Link {
    match value.as_str() {
        None => Link::None,
        Some("target") => Link::Target,
        Some(_) => Link::Other,
    }
}

fn cell(value: &Value) -> CellFacts {
    CellFacts {
        land_type: int(&value["land_type"]),
        flags: int(&value["flags"]) as u32,
    }
}

/// A CDTimer's time left (`+0` start, `+8` duration): the stopped sentinel -1
/// keeps the duration.
fn time_left(start: &Value, left: &Value, frame: i32) -> i32 {
    CdTimer::from_raw(int(start), int(left)).remaining(frame)
}

/// vt+0x184 (`0x005B3040`) through the mission owner.
fn effective_mission(current: &Value, queued: &Value) -> i32 {
    let mut state = crate::sim::mission::MissionCom::at_frame(0);
    state.apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
        current: crate::sim::mission::MissionId::from_raw(int(current)),
        queued: crate::sim::mission::MissionId::from_raw(int(queued)),
        suspended: crate::sim::mission::MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
    });
    state.effective().raw()
}

fn weapon(slot: &Value, input: &Value) -> Option<WeaponFacts> {
    if slot.is_null() {
        return None;
    }
    let warhead = &input["warhead"];
    let target_type = &input["target_type"];
    let verses = float(&warhead["verses"][usize::try_from(int(&target_type["armor"])).unwrap()]);
    let projectile = &input["projectile"];
    Some(WeaponFacts {
        damage: int(&slot["damage"]),
        ambient_damage: int(&slot["ambient_damage"]),
        burst: int(&slot["burst"]),
        range: int(&slot["range"]),
        use_fire_particles: flag(&slot["use_fire_particles"]),
        use_spark_particles: flag(&slot["use_spark_particles"]),
        omni_fire: flag(&slot["omni_fire"]),
        is_railgun: flag(&slot["is_railgun"]),
        is_sonic: flag(&slot["is_sonic"]),
        spawner: flag(&slot["spawner"]),
        decloak_to_fire: flag(&slot["decloak_to_fire"]),
        fire_while_moving: flag(&slot["fire_while_moving"]),
        drain_weapon: flag(&slot["drain_weapon"]),
        fire_in_transport: flag(&slot["fire_in_transport"]),
        area_fire: flag(&slot["area_fire"]),
        is_mag_beam: flag(&slot["is_mag_beam"]),
        no_money_no_talk: slot["no_money_no_talk"].as_i64().unwrap_or(0) as i32,
        dont_need_money: flag(&slot["dont_need_money"]),
        warhead: Some(WarheadFacts {
            mind_control: flag(&warhead["mind_control"]),
            ivan_bomb: flag(&warhead["ivan_bomb"]),
            parasite: flag(&warhead["parasite"]),
            temporal: flag(&warhead["temporal"]),
            is_locomotor: flag(&warhead["is_locomotor"]),
            psychedelic: flag(&warhead["psychedelic"]),
            bomb_disarm: flag(&warhead["bomb_disarm"]),
            // `FCOMP` then `TEST AH,0x40`: C3 is set for equal and unordered.
            armor_rejects_fire: verses == 0.0 || verses.is_nan(),
            ..WarheadFacts::default()
        }),
        projectile: ProjectileFacts {
            aa: flag(&projectile["aa"]),
            ag: flag(&projectile["ag"]),
            rot: int(&projectile["rot"]),
            aa_only: flag(&projectile["aa_only"]),
        },
    })
}

fn class(name: &str) -> FirerClass {
    match name {
        "unit" => FirerClass::Unit,
        "infantry" => FirerClass::Infantry,
        "aircraft" => FirerClass::Aircraft,
        "building" => FirerClass::Building,
        other => panic!("class {other}"),
    }
}

fn target_kind(name: &str) -> FireTargetKind {
    match name {
        "none" => FireTargetKind::None,
        "unit" => FireTargetKind::Unit,
        "infantry" => FireTargetKind::Infantry,
        "aircraft" => FireTargetKind::Aircraft,
        "building" => FireTargetKind::Building,
        "cell" => FireTargetKind::Cell,
        "object" => FireTargetKind::Object,
        other => panic!("target kind {other}"),
    }
}

/// The plain fields of one resolved row, for a game where Ares plays or does
/// not ([`FireFacts::ares`]).
fn facts(input: &Value, ares: bool) -> FireFacts {
    let class = class(input["class"].as_str().unwrap());
    let frame = int(&input["frame"]);
    let f = &input["firer"];
    let ft = &input["firer_type"];
    let t = &input["target"];
    let tt = &input["target_type"];
    let spawns = f["spawn_slots"].as_array().map(|slots| {
        // `0x006B7D30` and `0x006B7D80` over the SpawnManager's items.
        let state = |slot: &Value| int(&slot["state"]);
        SpawnCounts {
            not_regenerating: slots.iter().filter(|slot| state(slot) != 7).count() as i32,
            launched_missiles: slots
                .iter()
                .filter(|slot| {
                    state(slot) == 1
                        || (state(slot) == 2
                            && slot["child"].is_object()
                            && !flag(&slot["child"]["in_limbo"])
                            && flag(&slot["child"]["missile_spawn"]))
                })
                .count() as i32,
        }
    });
    FireFacts {
        ares,
        refuses_shore_trees: false,
        refuses_naval_targeting_cells: false,
        refuses_crashing: false,
        kratos: flag(&input["kratos"]),
        phobos: false,
        berzerk_targeting: crate::rules::phobos_shields::AffectedHouse::ALL,
        class,
        frame,
        weapon_index: int(&input["weapon_index"]),
        firer: FirerFacts {
            enslaved: flag(&f["enslaved"]),
            warped_out: flag(&f["warped_out"]),
            warping_in: flag(&f["warping_in"]),
            robot_offline: flag(&f["robot_offline"]),
            sinking: flag(&f["sinking"]),
            berserk: flag(&f["berserk"]),
            falling: flag(&f["falling"]),
            crashing: flag(&f["crashing"]),
            in_open_transport: flag(&f["in_open_transport"]),
            building_upgraded: false,
            transporter: match f["transporter"].as_str() {
                None => Transporter::None,
                Some("target") => Transporter::Target,
                Some("plain") => Transporter::Plain,
                Some("warped_out") => Transporter::WarpedOut,
                Some("nested") => Transporter::Nested,
                Some(other) => panic!("transporter {other}"),
            },
            on_bridge: flag(&f["on_bridge"]),
            z: int(&f["z"]),
            // The native rows run without Ares: no DisableWeaponTimer.
            weapons_disabled: false,
            module_weapons_disabled: false,
            transporter_weapons_disabled: false,
            transporter_deactivated: false,
            transporter_attacked_by_locomotor: false,
            transporter_allow_firing_if_deactivated: true,
            transporter_allow_firing_if_attacked_by_locomotor: true,
            transporter_decloak_to_fire: false,
            transporter_fire_while_moving: true,
            open_transport_fire_while_moving: true,
            transporter_fire_while_moving_based_on_destination: false,
            transporter_really_moving: false,
            transporter_moving_now: false,
            transporter_has_destination: false,
            transporter_balloon_hover: false,
            transporter_gunner_open_topped: false,
            transporter_cloaked: false,
            emp_remaining: int(&f["emp_remaining"]),
            death_frame_counter: int(&f["death_frame_counter"]),
            webbed: false,
            fire_particles_live: flag(&f["fire_particles_live"]),
            spark_particles_live: flag(&f["spark_particles_live"]),
            railgun_particles_live: flag(&f["railgun_particles_live"]),
            wave_live: flag(&f["wave_live"]),
            rearming: time_left(&f["rearm_start"], &f["rearm_left"], frame) != 0,
            burst_index: int(&f["burst_index"]),
            ammo: int(&f["ammo"]),
            cloak_state: int(&f["cloak_state"]),
            current_weapon: int(&f["current_weapon"]),
            draining_me: flag(&f["draining_me"]),
            drain_target: link(&f["drain_target"]),
            locomotor_target: link(&f["locomotor_target"]),
            temporal: match f["temporal"].as_str() {
                None => None,
                Some("idle") => Some(Link::None),
                Some(other) => Some(link(&Value::from(other))),
            },
            // The native rows run without Ares: no UnitClass_CanFire
            // (1004BC80) weapon test.
            temporal_gunner_weapon: false,
            owner_is_human: flag(&f["owner_is_human"]),
            // Foot `0x004DE770` (SETNE); a Building's vt+0x380 is false.
            paralyzed: class.is_foot()
                && time_left(&f["paralysis_start"], &f["paralysis_left"], frame) != 0,
            spawns,
            primary_facing: int(&f["primary_facing"]) as u16,
            secondary_facing: int(&f["secondary_facing"]) as u16,
            magnetron_lifted: flag(&f["magnetron_lifted"]),
            navcom: flag(&f["navcom"]),
            // I4: `FCOMP 0.1` then `TEST AH,0x41`; NaN is not above.
            moving_faster_than_tenth: float(&f["speed_fraction"]) > 0.1,
            rocker_link: flag(&f["rocker_link"]),
            deploying: flag(&f["deploying"]) || flag(&f["undeploying"]),
            tethered: flag(&f["tethered"]),
            radio_link: match f["radio_link"].as_str() {
                None => RadioLink::None,
                Some("building") => RadioLink::Building,
                Some(_) => RadioLink::Other,
            },
            firing_sequence: flag(&f["firing_sequence"]),
            turret_rotation_latch: flag(&f["turret_rotation_latch"]),
            firing_frame: int(&f["firing_frame"]),
            sequence: int(&f["sequence"]),
            paradrop_payload: flag(&f["paradrop_payload"]),
            has_passenger: flag(&f["has_passenger"]),
            effective_mission: effective_mission(&f["mission"], &f["queued_mission"]),
            delayed_fire_counter: int(&f["delayed_fire_counter"]),
            // The native corpus supplies the host flag and installed-turret
            // input separately; the production fact now carries the query result.
            building_has_turret: flag(&ft["turret"]) || flag(&f["turret_upgrade"]),
            prism_breaks_support: false,
        },
        firer_type: FirerTypeFacts {
            natural: flag(&ft["natural"]),
            pushy: flag(&ft["pushy"]),
            // The oracle writes no `+0x600` (stock GetFireError reads it only
            // inside the selector, a verdict here), so every row's firer
            // holds the constructor 0 and npatch's NavalTargeting=6 arm
            // (#2961) reaches no row.
            naval_targeting: 0,
            land_targeting: int(&ft["land_targeting"]),
            mobile_fire: flag(&ft["mobile_fire"]),
            turret_count: int(&ft["turret_count"]),
            turret: flag(&ft["turret"]),
            is_gattling: flag(&ft["is_gattling"]),
            hunter_seeker: flag(&ft["hunter_seeker"]),
            balloon_hover: flag(&ft["balloon_hover"]),
            jumpjet: flag(&ft["jumpjet"]),
            organic: flag(&ft["organic"]),
            deploy_to_fire: flag(&ft["deploy_to_fire"]),
            small_visceroid: flag(&ft["small_visceroid"]),
            large_visceroid: flag(&ft["large_visceroid"]),
            facings: int(&ft["facings"]),
            firing_sync_frame: [
                int(&ft["firing_sync_frame"][0]),
                int(&ft["firing_sync_frame"][1]),
            ],
            jumpjet_turn: flag(&ft["jumpjet_turn"]),
            no_turret_track_target: flag(&ft["no_turret_track_target"]),
            fixed_vehicle: flag(&ft["fixed_vehicle"]),
            can_be_occupied: flag(&ft["can_be_occupied"]),
            can_occupy_fire: flag(&ft["can_occupy_fire"]),
            emp_pulse_cannon: flag(&ft["emp_pulse_cannon"]),
            turret_anim_is_voxel: flag(&ft["turret_anim_is_voxel"]),
            multi_weapon: false,
            gunner: false,
            weapon_count: 0,
        },
        target: TargetFacts {
            kind: target_kind(t["kind"].as_str().unwrap()),
            bomb: flag(&t["bomb"]),
            bomb_fixed: false,
            in_limbo: flag(&t["in_limbo"]),
            on_bridge: flag(&t["on_bridge"]),
            z: int(&t["z"]),
            mission: int(&t["mission"]),
            // `0x0041BF40` (SETG): a stopped timer with negative time is off.
            iron_curtained: time_left(&t["iron_curtain_start"], &t["iron_curtain_left"], frame) > 0,
            draining_me: flag(&t["draining_me"]),
            warped_out: flag(&t["warped_out"]),
            chrono_warp_latch: flag(&t["chrono_warp_latch"]),
            bunkered: flag(&t["bunkered"]),
            sinking: flag(&t["sinking"]),
            crashing: flag(&t["crashing"]),
            untargetable: false,
            tethered: flag(&t["docked"]),
            health: crate::sim::combat::Health::new(int(&t["health"])),
            parasite_lock_until: int(&t["parasite_lock_until"]),
            deploying: flag(&t["deploying"]) || flag(&t["undeploying"]),
            rocked_by_another: t["rocker_link"].as_str() == Some("other"),
            land_type: int(&t["land_type"]),
        },
        target_type: TargetTypeFacts {
            strength: int(&tt["strength"]),
            drainable: flag(&tt["drainable"]),
            berserk_friendly: flag(&tt["berserk_friendly"]),
            unnatural: flag(&tt["unnatural"]),
            immune_to_psionics: flag(&tt["immune_to_psionics"]),
            spawned: flag(&tt["spawned"]),
            balloon_hover: flag(&tt["balloon_hover"]),
            jumpjet: flag(&tt["jumpjet"]),
            organic: flag(&tt["organic"]),
            is_simple_deployer: flag(&tt["is_simple_deployer"]),
            non_vehicle: flag(&tt["non_vehicle"]),
            // The fixture's BuildingType is not a 1x1 undeployer.
            is_1x1_with_undeploy: false,
            ..TargetTypeFacts::default()
        },
    }
}

/// The oracle's substituted queries: the row's verdicts, logged by name.
struct RowQuery<'a> {
    input: &'a Value,
    weapons: Vec<Option<WeaponFacts>>,
    calls: Vec<&'static str>,
}

impl RowQuery<'_> {
    fn verdict(&mut self, name: &'static str) -> &Value {
        self.calls.push(name);
        &self.input["verdicts"][name]
    }
}

impl FireQuery for RowQuery<'_> {
    fn retain_target_center_cell(&mut self) {
        // This older scalar corpus supplies Map565730 and does not log it.
        // The production cell-query comparisons cover the retained identity.
    }
    fn weapon(&mut self, index: i32) -> Option<WeaponFacts> {
        usize::try_from(index)
            .ok()
            .and_then(|slot| self.weapons.get(slot).copied().flatten())
    }
    fn in_range(&mut self) -> bool {
        flag(self.verdict("in_range"))
    }
    fn naval_selector(&mut self) -> i32 {
        int(self.verdict("naval_selector"))
    }
    fn visual_state(&mut self) -> i32 {
        int(self.verdict("visual_state"))
    }
    fn high_flying(&mut self) -> bool {
        flag(self.verdict("high_flying"))
    }
    fn low_flying(&mut self) -> bool {
        flag(self.verdict("low_flying"))
    }
    fn firer_high_flying(&mut self) -> bool {
        flag(self.verdict("firer_high_flying"))
    }
    fn target_layer(&mut self) -> i32 {
        int(self.verdict("target_layer"))
    }
    fn target_cell(&mut self) -> Option<CellFacts> {
        Some(cell(self.verdict("target_cell")))
    }
    fn firer_cell(&mut self) -> FirerCell {
        match self.verdict("firer_cell") {
            Value::Null => FirerCell::None,
            Value::String(_) => FirerCell::Target,
            value => FirerCell::Cell(cell(value)),
        }
    }
    fn sensor(&mut self) -> bool {
        flag(self.verdict("sensor"))
    }
    fn allied(&mut self) -> bool {
        flag(self.verdict("allied"))
    }
    fn bridge_for_firing(&mut self) -> bool {
        flag(self.verdict("bridge_for_firing"))
    }
    fn available_money(&mut self) -> i32 {
        int(self.verdict("available_money"))
    }
    fn can_infect(&mut self) -> bool {
        flag(self.verdict("can_infect"))
    }
    fn can_capture(&mut self) -> bool {
        flag(self.verdict("can_capture"))
    }
    fn deploy_cell_ok(&mut self) -> bool {
        flag(self.verdict("deploy_cell_ok"))
    }
    fn locomotor_moving(&mut self) -> bool {
        flag(self.verdict("locomotor_moving"))
    }
    fn target_locomotor_moving(&mut self) -> bool {
        flag(self.verdict("target_locomotor_moving"))
    }
    fn locomotor_can_fire(&mut self) -> FireError {
        match int(self.verdict("locomotor_can_fire")) {
            0 => FireError::Ok,
            7 => FireError::Moving,
            other => panic!("Can_Fire {other}"),
        }
    }
    fn jumpjet_locomotor(&mut self) -> bool {
        flag(self.verdict("jumpjet_locomotor"))
    }
    fn fighter(&mut self) -> bool {
        flag(self.verdict("fighter"))
    }
    fn direction_to_target(&mut self) -> u16 {
        int(self.verdict("direction_to_target")) as u16
    }
    fn turret_direction(&mut self) -> u16 {
        int(self.verdict("turret_direction")) as u16
    }
    fn occupants(&mut self) -> i32 {
        int(self.verdict("occupants"))
    }
    fn operational(&mut self) -> bool {
        // `0x004555D0` runs natively in the oracle; only its house power
        // ratio is substituted.
        let input = self.input;
        let f = &input["firer"];
        let ft = &input["firer_type"];
        let frame = int(&input["frame"]);
        let facts = crate::sim::power_system::OperationalFacts {
            online: flag(&f["online"]),
            tesla_chargers: int(&f["tesla_chargers"]),
            charger_bypass: 2,
            charger_bypass_ignores_charge: false,
            emp_remaining: int(&f["emp_remaining"]),
            health: int(&f["health"]),
            powered: flag(&ft["powered"]),
            power_drain: int(&ft["power_drain"]),
            powered_special: flag(&ft["powered_special"]),
            owner_outage: time_left(&f["owner_blackout_start"], &f["owner_blackout_left"], frame)
                != 0
                || flag(&f["owner_drained_power_source"]),
            needs_engineer: flag(&ft["needs_engineer"]),
            has_engineer: flag(&f["has_engineer"]),
            effective_mission: effective_mission(&f["mission"], &f["queued_mission"]),
        };
        crate::sim::power_system::is_operational_for_output(&facts, || {
            float(self.verdict("power_fraction")) < 1.0
        })
    }
}

/// One resolved row through the port: its code and query log.
fn evaluate(input: &Value, ares: bool) -> (i32, Vec<&'static str>) {
    let facts = facts(input, ares);
    let mut query = RowQuery {
        input,
        weapons: input["weapons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|slot| weapon(slot, input))
            .collect(),
        calls: Vec::new(),
    };
    // T61 reads only the low byte of `check_range`.
    let check_range = match &input["check_range"] {
        Value::Bool(flag) => *flag,
        value => value.as_i64().unwrap() & 0xFF != 0,
    };
    let code = get_fire_error(&facts, &mut query, check_range) as i32;
    (code, query.calls)
}

/// A row evaluated with an explicit Phobos switch, after changing the
/// resolved facts.
fn evaluate_with_phobos(input: &Value, phobos: bool, edit: impl FnOnce(&mut FireFacts)) -> i32 {
    let mut facts = facts(input, false);
    facts.phobos = phobos;
    edit(&mut facts);
    let mut query = RowQuery {
        input,
        weapons: input["weapons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|slot| weapon(slot, input))
            .collect(),
        calls: Vec::new(),
    };
    get_fire_error(&facts, &mut query, true) as i32
}

/// A row evaluated as a Phobos game, after changing the resolved facts.
fn evaluate_phobos(input: &Value, edit: impl FnOnce(&mut FireFacts)) -> i32 {
    evaluate_with_phobos(input, true, edit)
}

/// `tools/spatial_oracle/fire_error.json`: the original class entries run
/// with each row's fields, the substituted queries logged in call order.
/// Every row's code and query log must match. Building GetWeapon's own
/// occupant query (`occupants_via_get_weapon`, `0x004526F0` through
/// vt+0x400) belongs to weapon lookup, which the corpus fixes to the type's
/// own slots, so it is left out of the comparison.
#[test]
fn original_fire_error_rows() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1191);
    let mut failures = Vec::new();
    // The rows are the original without Ares, so every row runs as a game
    // where Ares does not play. Ares replaces U6 (UnitClass_CanFire_Heal
    // 1004E540, hook 0x741113), U10 (UnitClass_CanFire 1004BC80, hook
    // 0x741206) and I2 (InfantryClass_CanFire_Heal 1004E270, hook 0x51C913);
    // `ares_heal_and_temporal_fire_errors` runs those arms as an Ares game.
    for row in rows {
        let input = resolve(&corpus["defaults"], &row["input"]);
        let (code, calls) = evaluate(&input, false);
        let native_calls: Vec<&str> = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|call| call.as_str().unwrap())
            .filter(|call| *call != "occupants_via_get_weapon")
            .collect();
        if code != int(&row["code"]) || calls != native_calls {
            failures.push(format!(
                "{}: code {} vs native {}, calls {:?} vs native {:?}",
                row["input"]["name"], code, row["code"], calls, native_calls
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} rows differ:\n{}",
        failures.len(),
        rows.len(),
        failures.join("\n")
    );
}

/// T58 with a deck between firer and target: Phobos (hook at `0x006FCBE6`)
/// skips it for a target in the air.
#[test]
fn a_bridge_does_not_shield_a_target_in_the_air_with_phobos() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "T58.firer_on_bridge_target_below.unit")
        .unwrap();
    let error = |phobos, in_air: bool| {
        let mut input = resolve(&corpus["defaults"], &row["input"]);
        input["verdicts"]["high_flying"] = Value::Bool(in_air);
        input["projectile"]["aa"] = Value::Bool(true);
        let mut facts = facts(&input, false);
        facts.phobos = phobos;
        let mut query = RowQuery {
            input: &input,
            weapons: input["weapons"]
                .as_array()
                .unwrap()
                .iter()
                .map(|slot| weapon(slot, &input))
                .collect(),
            calls: Vec::new(),
        };
        get_fire_error(&facts, &mut query, true)
    };
    assert_eq!(error(false, false), FireError::Illegal);
    assert_eq!(error(false, true), FireError::Illegal);
    assert_eq!(error(true, false), FireError::Illegal);
    assert_eq!(error(true, true), FireError::Ok);
}

/// `tools/spatial_oracle/aircraft_attack_release.json` runs the original's
/// Ammo check (T47, `0x006FCA0D`) alone over signed counts. Each count, put
/// in the otherwise passing `T47.twin.ammo_1.aircraft` row, answers the
/// `T47.no_ammo.aircraft` code where the original blocks and the twin's code
/// elsewhere.
#[test]
fn original_signed_ammo_check() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let row = |name: &str| {
        corpus["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == name)
            .unwrap()
    };
    let twin = row("T47.twin.ammo_1.aircraft");
    let blocked_code = int(&row("T47.no_ammo.aircraft")["code"]);
    let release: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_attack_release.json",
    ))
    .unwrap();
    let counts = release["fire_error_ammo"].as_array().unwrap();
    assert_eq!(counts.len(), 7);
    for count in counts {
        let mut input = resolve(&corpus["defaults"], &twin["input"]);
        input["firer"]["ammo"] = count["ammo"].clone();
        let expected = if count["blocked"].as_bool().unwrap() {
            blocked_code
        } else {
            int(&twin["code"])
        };
        assert_eq!(evaluate(&input, false).0, expected, "{count}");
    }
}

/// Phobos `NoTurret.TrackTarget` at U4 `0x007410BB`: a turretless Unit that
/// is rearming may answer FACING so the firing path turns the hull, but only
/// while it is not warping in and only for a type without a turret. Once the
/// hull is aligned the earlier REARM still wins and the ROF timer holds fire.
#[test]
fn no_turret_track_target_turns_during_rearm() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "T45.stopped_time_left.unit")
        .unwrap();
    let mut input = resolve(&corpus["defaults"], &row["input"]);
    input["firer_type"]["no_turret_track_target"] = Value::Bool(true);
    input["verdicts"]["direction_to_target"] = Value::from(0x4000);

    assert_eq!(evaluate(&input, false).0, FireError::Facing as i32);
    input["verdicts"]["direction_to_target"] = Value::from(0);
    assert_eq!(
        evaluate(&input, false).0,
        FireError::Rearm as i32,
        "an aligned hull still waits for the ROF timer"
    );

    input["firer"]["warping_in"] = Value::from(1);
    assert_eq!(
        evaluate(&input, false).0,
        FireError::Rearm as i32,
        "warping in skips the tracking arm"
    );
    input["firer"]["warping_in"] = Value::from(0);
    input["firer_type"]["turret"] = Value::from(1);
    assert_eq!(
        evaluate(&input, false).0,
        FireError::Rearm as i32,
        "a turreted Unit does not turn its hull"
    );
    input["firer_type"]["turret"] = Value::from(0);
    input["firer_type"]["deploy_to_fire"] = Value::Bool(true);
    input["verdicts"]["deploy_cell_ok"] = Value::Bool(false);
    input["verdicts"]["direction_to_target"] = Value::from(0x4000);
    assert_eq!(
        evaluate(&input, false).0,
        FireError::Facing as i32,
        "tracking REARM skips U4's cell query"
    );
}

/// A Phobos stationary Vehicle turns the base RANGE answer into ILLEGAL at
/// `0x0074132B`, so an out-of-range target is not retained for a chase.
#[test]
fn fixed_vehicle_out_of_range_is_illegal() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "T61.out_of_range.unit")
        .unwrap();
    let mut input = resolve(&corpus["defaults"], &row["input"]);
    assert_eq!(evaluate(&input, false).0, FireError::Range as i32);
    input["firer_type"]["fixed_vehicle"] = Value::Bool(true);
    assert_eq!(evaluate(&input, false).0, FireError::Illegal as i32);
}

/// T35 beside a bridge: the original answers CANT, which leaves a spawner
/// standing there. Phobos (hook at `0x006FC617`) answers RANGE, so it looks
/// for another cell, and asks nothing of a spawner in the air.
#[test]
fn a_spawner_beside_a_bridge_is_out_of_range_with_phobos() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "T35.spawner_on_bridge.unit")
        .unwrap();
    let error = |phobos, in_air: bool, paralyzed: bool| {
        let mut input = resolve(&corpus["defaults"], &row["input"]);
        input["verdicts"]["firer_high_flying"] = Value::Bool(in_air);
        let mut facts = facts(&input, false);
        facts.phobos = phobos;
        facts.firer.paralyzed = paralyzed;
        let mut query = RowQuery {
            input: &input,
            weapons: input["weapons"]
                .as_array()
                .unwrap()
                .iter()
                .map(|slot| weapon(slot, &input))
                .collect(),
            calls: Vec::new(),
        };
        get_fire_error(&facts, &mut query, true)
    };
    assert_eq!(error(false, false, false), FireError::Cant);
    assert_eq!(error(false, true, false), FireError::Cant);
    assert_eq!(error(true, false, false), FireError::Range);
    assert_ne!(error(true, true, false), FireError::Range);
    assert_ne!(error(true, true, false), FireError::Cant);
    assert_eq!(error(true, true, true), FireError::Cant, "still paralysed");
}

/// Retail `rulesmd.ini` through the production reader: the type flags and the
/// weapon flag GetFireError reads land on the stock types that author them.
#[test]
fn retail_fire_error_flags() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let object = |name: &str| rules.object(name).unwrap_or_else(|| panic!("{name}"));
    // T14: the dogs and animals never attack Brutes, Yuri Prime, Mummies or
    // the Boomer.
    for natural in [
        "ADOG", "DOG", "YADOG", "YDOG", "COW", "ALL", "POLARB", "JOSH", "CAML",
    ] {
        assert!(object(natural).natural, "{natural}");
    }
    for unnatural in ["BRUTE", "YURIPR", "MUMY", "BSUB"] {
        assert!(object(unnatural).unnatural, "{unnatural}");
    }
    assert!(!object("E1").natural);
    // T13: berserk units spare the Chaos Drone.
    assert!(object("CAOS").berserk_friendly);
    // I6: only the Cosmonaut turns in flight; the Rocketeer does not.
    assert!(object("LUNR").jumpjet_turn);
    assert!(!object("JUMPJET").jumpjet_turn);
    // U8: only the Floating Disc's drain beam holds fire while moving.
    assert!(!rules.weapon("DiskDrain").unwrap().fire_while_moving);
    assert!(rules.weapon("DiskLaser").unwrap().fire_while_moving);
    // U7's key is unset in retail: every type keeps the constructor's yes.
    assert!(object("MTNK").mobile_fire);
}

/// Ares 3.0 on the original rows of the three arms it replaces: a healing
/// Unit takes any damaged Techno (1004E540, hook 0x741113), a medic any
/// damaged Techno (1004E270, hook 0x51C913), and a moving Unit holding a
/// TemporalClass fires unless its selected gunner weapon is Temporal
/// (1004BC80, hook 0x741206).
#[test]
fn ares_heal_and_temporal_fire_errors() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let input = |name: &str| {
        let row = corpus["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == name)
            .unwrap_or_else(|| panic!("{name}"));
        resolve(&corpus["defaults"], &row["input"])
    };
    let code = |name: &str| evaluate(&input(name), true).0;
    // The wounded-infantry twin with a vehicle target.
    let mut wounded_vehicle = input("I2.twin.medic_vs_wounded_infantry");
    wounded_vehicle["target"]["kind"] = Value::from("unit");
    let illegal = FireError::Illegal as i32;
    assert_ne!(code("U6.healer_vs_infantry"), illegal);
    assert_ne!(code("U6.healer_vs_non_vehicle"), illegal);
    assert_eq!(code("U6.healer_vs_full_health_vehicle"), illegal);
    assert_eq!(code("U6.healer_vs_cell"), illegal);
    assert_ne!(evaluate(&wounded_vehicle, true).0, illegal);
    assert_eq!(
        code("I2.medic_vs_vehicle"),
        illegal,
        "a full-health vehicle"
    );
    assert_eq!(code("I2.medic_vs_cell"), illegal);
    assert_eq!(code("I2.medic_vs_healthy_infantry"), illegal);
    assert_ne!(code("U10.temporal_idle_moving"), FireError::Moving as i32);
}

/// Kratos `AAOnly` (hook `0x6FC339`, refusal `0x6FCB7E`): a projectile that may
/// only be fired at a target in the air refuses a grounded one. The corpus
/// defaults are a Unit firing an AA+AG projectile at a grounded Unit with
/// LandTargeting 0, which the original allows.
#[test]
fn kratos_aa_only_refuses_a_ground_target() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let mut input = resolve(
        &corpus["defaults"],
        &serde_json::json!({"name": "kratos.aa_only"}),
    );
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);

    input["kratos"] = true.into();
    input["projectile"]["aa_only"] = true.into();
    assert_eq!(evaluate(&input, false).0, FireError::Illegal as i32);

    // The projectile's own AA flag is part of the condition.
    input["projectile"]["aa"] = false.into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
    input["projectile"]["aa"] = true.into();

    // A target in the air is what the piece allows.
    input["verdicts"]["high_flying"] = true.into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
    input["verdicts"]["high_flying"] = false.into();

    // LandTargeting 2 (`Land_Secondary`) is not `Land_Not_OK`, so the piece
    // still stops the shot.
    input["firer_type"]["land_targeting"] = 2.into();
    assert_eq!(evaluate(&input, false).0, FireError::Illegal as i32);

    // A game that does not play Kratos keeps the original answer.
    input["kratos"] = false.into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
}

/// Kratos `NoMoneyNoTalk` (hook `0x6FC339`, refusal `0x6FCB7E`): the shot waits
/// until the firer's house holds the named money, a negative value refuses
/// while it holds more than the magnitude, and `DontNeedMoney` skips the test.
#[test]
fn kratos_no_money_no_talk_gates_the_shot() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let mut input = resolve(
        &corpus["defaults"],
        &serde_json::json!({"name": "kratos.no_money"}),
    );
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
    input["kratos"] = true.into();
    input["weapons"][0]["no_money_no_talk"] = 1000.into();

    input["verdicts"]["available_money"] = 500.into();
    assert_eq!(evaluate(&input, false).0, FireError::Illegal as i32);

    input["verdicts"]["available_money"] = 1500.into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);

    // `DontNeedMoney` ignores the price.
    input["weapons"][0]["dont_need_money"] = true.into();
    input["verdicts"]["available_money"] = 0.into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
    input["weapons"][0]["dont_need_money"] = false.into();

    // A negative value refuses the house that holds too much.
    input["weapons"][0]["no_money_no_talk"] = (-1000).into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
    input["verdicts"]["available_money"] = 1500.into();
    assert_eq!(evaluate(&input, false).0, FireError::Illegal as i32);

    // A game that does not play Kratos keeps the original answer.
    input["kratos"] = false.into();
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
}

#[test]
fn phobos_weapon_damage_average_skips_upgraded_and_occupied_fire_buildings() {
    let values = [Some(10), Some(20), Some(30)];
    let damage = |upgraded: bool, occupied_fire: bool| {
        weapon_damage_value(
            true,
            false,
            upgraded,
            occupied_fire,
            0,
            false,
            true,
            false,
            3,
            0,
            |slot| values.get(slot as usize).copied().flatten(),
        )
    };
    assert_eq!(
        damage(false, false),
        20,
        "MultiWeapon averages all three slots"
    );
    assert_eq!(
        damage(true, false),
        15,
        "upgraded buildings use the native two-slot average"
    );
    assert_eq!(
        damage(false, true),
        15,
        "occupied-fire buildings use the native two-slot average"
    );
}

/// Phobos `TechnoClass_CanFire_OpenTopped` (`Hooks.Firing.cpp:484-532`,
/// hook `0x6FC5C7`) and the `0x6FCA26` cloak override: the transport's
/// deactivated, locomotor-held, weapons-disabled and decloak options decide
/// an open-topped passenger's answer.
#[test]
fn phobos_open_topped_fire_options_gate_the_shot() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fire_error.json",
    ))
    .unwrap();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "T32.twin.fire_in_transport.infantry")
        .unwrap();
    let input = resolve(&corpus["defaults"], &row["input"]);
    assert_eq!(evaluate(&input, false).0, FireError::Ok as i32);
    assert_eq!(evaluate_phobos(&input, |_| {}), FireError::Ok as i32);

    // A deactivated transport blocks the passenger only when its resolved
    // option is false (default true).
    assert_eq!(
        evaluate_phobos(&input, |f| f.firer.transporter_deactivated = true),
        FireError::Ok as i32
    );
    assert_eq!(
        evaluate_phobos(&input, |f| {
            f.firer.transporter_deactivated = true;
            f.firer.transporter_allow_firing_if_deactivated = false;
        }),
        FireError::Illegal as i32
    );

    // A transport held by an IsLocomotor warhead follows the same option.
    assert_eq!(
        evaluate_phobos(&input, |f| {
            f.firer.transporter_attacked_by_locomotor = true;
            f.firer.transporter_allow_firing_if_attacked_by_locomotor = false;
        }),
        FireError::Illegal as i32
    );

    // Disabled transport weapons return OutOfRange after T32/T33.
    assert_eq!(
        evaluate_phobos(&input, |f| f.firer.transporter_weapons_disabled = true),
        FireError::Range as i32
    );

    // DecloakToFire=yes on the transport skips its cloak check; without it
    // the passenger's own cloak blocks a DecloakToFire weapon.
    assert_eq!(
        evaluate_phobos(&input, |f| {
            f.firer.cloak_state = 1;
        }),
        FireError::Cloaked as i32
    );
    assert_eq!(
        evaluate_phobos(&input, |f| {
            f.firer.cloak_state = 1;
            f.firer.transporter_decloak_to_fire = true;
        }),
        FireError::Ok as i32
    );

    // With `[General] Phobos=no`, the new options do not affect the stock
    // T32/T33 answer even when the resolved facts carry type-derived values.
    assert_eq!(
        evaluate_with_phobos(&input, false, |f| {
            f.firer.transporter_deactivated = true;
            f.firer.transporter_allow_firing_if_deactivated = false;
            f.firer.transporter_attacked_by_locomotor = true;
            f.firer.transporter_allow_firing_if_attacked_by_locomotor = false;
            f.firer.transporter_weapons_disabled = true;
            f.firer.transporter_decloak_to_fire = true;
            f.firer.cloak_state = 1;
        }),
        FireError::Cloaked as i32,
        "Phobos off keeps only the stock T32/T33 checks"
    );
}
