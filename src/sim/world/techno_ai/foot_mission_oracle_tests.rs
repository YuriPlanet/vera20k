//! Supplied-state comparisons with original Foot mission/scan execution.
//!
//! The evidence owner is `tools/spatial_oracle/anytown_damage/foot_missions.py`
//! (`mission --foot-missions --check`). Unit743190/Infantry51E140 dispatch to
//! Foot4D9920 and Techno6F8DF0 without replacing their bodies or vtables.
//! The fixture adopts the observed constructor/Unlimbo state, three complete
//! RNG streams and separate Techno, Logic and Display lists. It is not a Rust
//! replay of native construction, map loading or zone initialization. These
//! rows supply cropped map/zone state; this comparison supplies entity lists
//! and occupancy, with no claim about a whole-map connectivity producer.
//! Timer comparisons cover the represented start/duration fields; the native
//! timer's auxiliary stack/storage word is outside this state projection.

use crate::sim::movement::DriveLocomotionRuntime;
use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::infantry::InfantryRuntime;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionTimer};
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::occupancy::CellListInsertion;
use crate::sim::rng::SimRng;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::infantry_death::begin_infantry_death_sequence;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::util::fixed_math::SimFixed;

#[path = "area_guard_oracle_tests.rs"]
mod area_guard_oracle_tests;

pub(in crate::sim::world::techno_ai) fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/anytown_damage/foot_missions.json")
}

pub(in crate::sim::world::techno_ai) fn signed(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

pub(in crate::sim::world::techno_ai) fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|index| signed(&value[index]))
}

fn hex_double(value: f64) -> String {
    value
        .to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn rules_receipt(rules: &RuleSet) -> Value {
    json!({
        "guard_mode_stray": rules.general.guard_mode_stray,
        "idle_action_frequency_bits": hex_double(rules.general.idle_action_frequency),
    })
}

fn sections_ini(sections: &Value) -> IniFile {
    let mut text = String::new();
    for (section, entries) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in entries.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

/// Physical RULESMD and the single ARTMD snapshot go through the production
/// layered/type/ART readers. Later passes project the original saved selected
/// mode/map keys; their native readers retain E1/MTNK/weapon values. This does
/// not stand in for archive-backed map or whole ScenarioLoad validation.
pub(in crate::sim::world::techno_ai) fn retail_rules() -> Option<RuleSet> {
    rules_with_native_reader_context(false, "handler_rules_after_physical")
}

fn retained_reader_ini(ini: IniFile, unread_weapons: bool, constructor_idle: bool) -> IniFile {
    if !unread_weapons && !constructor_idle {
        return ini;
    }
    let omitted = oracle()["weapon_reader_receipts"]["omitted_sections"]
        .as_array()
        .unwrap();
    let mut text = String::new();
    for name in ini.section_names() {
        if unread_weapons && omitted.iter().any(|section| section == name) {
            continue;
        }
        text.push_str(&format!("[{name}]\n"));
        for (key, value) in ini.section(name).unwrap().raw_entries() {
            // Original665650 constructor state survives until the actual
            // AudioVisual66B3E4..66B40B reader, independently of weapons.
            if constructor_idle && name == "AudioVisual" && key == "IdleActionFrequency" {
                continue;
            }
            text.push_str(&format!("{key}={value}\n"));
        }
    }
    IniFile::from_str(&text)
}

/// Whether `ini/<file>` is the exact oracle corpus. A present but different
/// file (a machine-local extract holding the RA2 base ARTMD rather than YR's
/// embedded one, #6038 / #6046) skips like a missing file does, so a fixture
/// mismatch is not reported as a mission regression;
/// `VERA20K_REQUIRE_RETAIL_INI=1` still fails such a run.
fn fixture_matches_oracle(file: &str, bytes: &[u8], expected: &str) -> bool {
    let local = crate::util::sha256::sha256_hex(bytes);
    if local == expected {
        return true;
    }
    let message = format!(
        "ini/{file} is not the oracle corpus (local {}…, {} bytes; oracle {}…); see #6038",
        &local[..12],
        bytes.len(),
        &expected[..12]
    );
    if crate::rules::retail_ini_fixture::require_retail_ini() {
        panic!("{message} (VERA20K_REQUIRE_RETAIL_INI is set)");
    }
    eprintln!("SKIPPED: {message} (set VERA20K_REQUIRE_RETAIL_INI=1 to fail)");
    false
}

/// Its inputs are the fixed retail files and the oracle, so each context's
/// rules are built once per test process; every caller gets its own copy.
fn rules_with_native_reader_context(unread_weapons: bool, context: &str) -> Option<RuleSet> {
    crate::test_fixture::once_per_process(
        ("foot mission rules", unread_weapons, context.to_owned()),
        || build_rules_with_native_reader_context(unread_weapons, context),
    )
    .map(RuleSet::with_fresh_serial)
}

fn build_rules_with_native_reader_context(unread_weapons: bool, context: &str) -> Option<RuleSet> {
    let native = oracle();
    let constructor_idle = match context {
        "handler_rules_before_physical" => true,
        "handler_rules_after_physical" => false,
        context => panic!("unsupported native AV reader context {context}"),
    };
    let rules_bytes = crate::rules::retail_ini_fixture::retail_ini_bytes("rulesmd.ini")?;
    let art_bytes = crate::rules::retail_ini_fixture::retail_ini_bytes("artmd.ini")?;
    let rules_match = fixture_matches_oracle(
        "rulesmd.ini",
        &rules_bytes,
        native["inputs"]["layers"][0]["sha256"].as_str().unwrap(),
    );
    let art_match = fixture_matches_oracle(
        "artmd.ini",
        &art_bytes,
        native["inputs"]["art_sha256"].as_str().unwrap(),
    );
    if !rules_match || !art_match {
        return None;
    }
    let mut layers = RulesLayerStack::new(retained_reader_ini(
        IniFile::from_bytes(&rules_bytes).unwrap(),
        unread_weapons,
        constructor_idle,
    ));
    for index in 1..native["inputs"]["layers"].as_array().unwrap().len() {
        let pass = &native["inputs"]["layers"][index];
        if pass["sha256"].is_null() {
            assert_eq!(pass["file"], "LANGRULE.INI");
            continue;
        }
        let mut sections = json!({});
        for entry in pass["source_lines"].as_array().unwrap() {
            let section = entry["section"].as_str().unwrap();
            let key = entry["key"].as_str().unwrap();
            if sections.get(section).is_none() {
                sections[section] = json!({});
            }
            sections[section][key] = entry["value"].clone();
        }
        if let Some(read) = native["mission_inputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|read| read["file"] == pass["file"])
            .and_then(|read| read["inputs"].as_object())
        {
            for (section, entries) in read {
                sections[section] = entries.clone();
            }
        }
        let kind = if index == 2 {
            RulesLayerKind::GameMode
        } else {
            RulesLayerKind::Scenario
        };
        layers.push(
            kind,
            retained_reader_ini(sections_ini(&sections), unread_weapons, constructor_idle),
        );
    }
    let art = IniFile::from_bytes(&art_bytes).unwrap();
    let mut rules =
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    assert_eq!(
        rules.object("MTNK").unwrap().strength,
        signed(&native["inputs"]["strength"])
    );
    assert_eq!(
        rules.object("E1").unwrap().strength,
        signed(&native["e1_ctor"]["health"])
    );
    assert_eq!(
        rules.weapon("M60").unwrap().range_leptons,
        signed(&native["mission_inputs"][0]["e1_range"])
    );
    assert_eq!(
        rules_receipt(&rules),
        native["rules_reader_receipts"][context]
    );
    assert_weapon_reader_projection(
        &rules,
        &native["weapon_reader_receipts"][if unread_weapons { "before" } else { "after" }],
        "E1",
    );
    Some(rules)
}

/// Named type identity and gameplay fields only: native allocation pointers,
/// image storage/padding and reader-callback ABI are retained in the evidence,
/// not inferred from Rust allocation. Null children remain null references.
fn assert_weapon_reader_projection(rules: &RuleSet, expected: &Value, family: &str) {
    use crate::sim::combat::combat_weapon::{weapon_for_index, weapon_range};
    use crate::sim::combat::threat_range::{stock_guard_weapon_range, threat_range_leptons};

    let object = rules.object(family).unwrap();
    assert_eq!(expected["range_entry"], "0x7012c0");
    assert_eq!(expected["get_weapon_entry"], "0x70e140");
    assert_eq!(expected["rng_unchanged"], true);
    for slot in expected["slots"].as_array().unwrap() {
        let tier = match slot["tier"].as_str().unwrap() {
            "normal" => 0,
            "elite" => 200,
            tier => panic!("unrepresented native weapon tier {tier}"),
        };
        let index = signed(&slot["index"]);
        let name = weapon_for_index(object, tier, index).and_then(|record| record.weapon_id);
        let receipt = &slot["weapon"];
        if receipt.is_null() {
            assert_eq!(name, None, "native type slot {slot}");
            continue;
        }
        assert_eq!(name, receipt["name"].as_str(), "native type slot {slot}");
        let weapon = rules.weapon(name.unwrap()).unwrap();
        for (actual, field) in [
            (weapon.range_leptons, "range_leptons"),
            (weapon.minimum_range_leptons, "minimum_range_leptons"),
            (weapon.damage, "damage"),
            (weapon.rof, "rof"),
            (weapon.burst, "burst"),
            (weapon.speed, "speed"),
        ] {
            assert_eq!(actual, signed(&receipt[field]), "{}: {field}", weapon.id);
        }
        let projectile = &receipt["projectile"];
        assert_eq!(
            weapon.projectile.as_deref(),
            projectile["name"].as_str(),
            "{}: native projectile reference",
            weapon.id
        );
        if let Some(name) = weapon.projectile.as_deref() {
            let actual = rules.projectile(name).unwrap();
            for (actual, field) in [
                (actual.aa, "aa"),
                (actual.ag, "ag"),
                (actual.arcing, "arcing"),
                (actual.inviso, "inviso"),
                (actual.shadow, "shadow"),
                (actual.flat, "flat"),
                (actual.rotates, "inverse_rotates"),
                (actual.voxel, "voxel"),
                (actual.theater, "theater"),
                (actual.new_theater, "new_theater"),
            ] {
                assert_eq!(
                    actual,
                    projectile[field].as_bool().unwrap(),
                    "{name}: {field}"
                );
            }
            for (actual, field) in [
                (actual.subject_to_cliffs, "subject_to_cliffs"),
                (actual.subject_to_elevation, "subject_to_elevation"),
                (actual.subject_to_walls, "subject_to_walls"),
            ] {
                assert_eq!(actual, projectile[field] != 0, "{name}: {field}");
            }
        }
        let warhead = &receipt["warhead"];
        assert_eq!(
            weapon.warhead.as_deref(),
            warhead["name"].as_str(),
            "{}: native warhead reference",
            weapon.id
        );
        if let Some(name) = weapon.warhead.as_deref() {
            let actual = rules.warhead(name).unwrap();
            assert_eq!(
                std::array::from_fn::<_, 11, _>(|index| format!(
                    "{:016x}",
                    actual
                        .interaction(crate::rules::armor::ArmorId::from_index(index))
                        .multiplier()
                        .bits()
                )),
                std::array::from_fn::<_, 11, _>(|index| {
                    warhead["verses_bits"][index].as_str().unwrap().to_owned()
                }),
                "{name}: native Verses doubles"
            );
            assert_eq!(
                hex_double(actual.prone_damage_f64),
                warhead["prone_damage_bits"],
                "{name}: ProneDamage"
            );
            assert_eq!(actual.wall, warhead["wall"] != 0, "{name}: Wall");
            assert_eq!(actual.wood, warhead["wood"] != 0, "{name}: Wood");
        }
    }
    let row = oracle()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["family"] == family)
        .unwrap();
    let mut fixture = SuppliedFootFixture::new(row, rules);
    for control in expected["range_controls"].as_array().unwrap() {
        let rank = match control["veterancy_bits"].as_str().unwrap() {
            "00000000" => 0,
            "00000040" => 200,
            bits => panic!("unrepresented native veterancy input {bits}"),
        };
        fixture
            .sim
            .substrate
            .entities
            .get_mut(fixture.actor)
            .unwrap()
            .veterancy
            .set_rank_for_test(rank);
        let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
        let ranges = std::array::from_fn(|index| {
            weapon_range(
                actor,
                object,
                index as i32,
                &fixture.sim.substrate.entities,
                rules,
                &fixture.sim.interner,
            )
        });
        assert_eq!(
            ranges,
            std::array::from_fn::<_, 2, _>(|index| signed(&control["weapon_range_leptons"][index])),
            "{}: original7012C0",
            control["name"]
        );
        // The oracle rows must also run the owner that answers GetGuardRange's
        // weapon fallback, not re-derive its wider-of-two here.
        let range = stock_guard_weapon_range(
            actor,
            object,
            &fixture.sim.substrate.entities,
            rules,
            &fixture.sim.interner,
        );
        assert_eq!(
            std::array::from_fn::<_, 3, _>(|mode| {
                threat_range_leptons(object, mode as i32, range, None)
            }),
            xyz(&control["threat_range_leptons"]),
            "{}: original707E60 modes0/1/2",
            control["name"]
        );
        assert_rng(
            &fixture.sim,
            &row["rng_before"],
            "native range getters draw no RNG",
        );
    }
}

pub(super) fn assert_rng(sim: &Simulation, expected: &Value, name: &str) {
    for (stream, rng) in [
        ("scenario", serde_json::to_value(&sim.scenario_rng).unwrap()),
        ("main", serde_json::to_value(&sim.main_rng).unwrap()),
        ("mapgen", serde_json::to_value(&sim.mapgen_rng).unwrap()),
    ] {
        assert_eq!(
            rng["state"].as_array().unwrap().len(),
            250,
            "{name}: {stream}"
        );
        assert_eq!(rng, expected[stream], "{name}: full {stream} RNG");
    }
}

/// Native pointers are transported to monotonic constructor ORDINALS, rather
/// than pointer magnitude. Native Logic and Display keep independent orders.
/// The literal Foot rows call only the existing entity mask/latch owner: no
/// test port of Foot's scanner or alternate class dispatch is introduced.
pub(in crate::sim::world::techno_ai) struct SuppliedFootFixture {
    pub(in crate::sim::world::techno_ai) sim: Simulation,
    pub(in crate::sim::world::techno_ai) actor: u64,
    pointers: BTreeMap<String, u64>,
    cells: BTreeMap<String, (u16, u16)>,
}

fn supplied_target(
    objects: &BTreeMap<String, u64>,
    cells: &BTreeMap<String, (u16, u16)>,
    pointer: &Value,
) -> Option<TargetKind> {
    let pointer = pointer.as_str().unwrap();
    if pointer == "0x0" {
        None
    } else if let Some(&id) = objects.get(pointer) {
        Some(TargetKind::Entity(id))
    } else if let Some(&(x, y)) = cells.get(pointer) {
        Some(TargetKind::Cell(x, y))
    } else {
        panic!("unrepresented native target {pointer}");
    }
}

impl SuppliedFootFixture {
    /// Transport a fresh native VM's constructor roles onto this fixture's
    /// existing stable identities. Resolve every old binding before replacing
    /// the table, so coincident pointer values cannot change a later role.
    pub(super) fn remap_native_objects(&mut self, bindings: &[(&Value, &Value)]) {
        let mapped = bindings
            .iter()
            .map(|(fresh, original)| {
                let id = self.id(original).expect("native role is nonnull");
                (
                    fresh.as_str().expect("native pointer string").to_owned(),
                    id,
                )
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            mapped.len(),
            bindings.len(),
            "native role pointers are distinct"
        );
        assert_eq!(
            mapped.len(),
            self.pointers.len(),
            "transport every constructor role"
        );
        self.pointers = mapped;
    }

    pub(in crate::sim::world::techno_ai) fn id(&self, pointer: &Value) -> Option<u64> {
        let pointer = pointer.as_str().unwrap();
        if pointer == "0x0" {
            None
        } else {
            Some(
                *self
                    .pointers
                    .get(pointer)
                    .unwrap_or_else(|| panic!("unrepresented native object {pointer}")),
            )
        }
    }

    pub(super) fn target(&self, pointer: &Value) -> Option<TargetKind> {
        supplied_target(&self.pointers, &self.cells, pointer)
    }

    pub(super) fn nav(&self, pointer: &Value) -> Option<NavTargetRef> {
        self.target(pointer).map(NavTargetRef::from)
    }

    pub(in crate::sim::world::techno_ai) fn new(row: &Value, rules: &RuleSet) -> Self {
        let native = oracle();
        let input = &row["input"];
        let setup = &native["setup"];
        let registration = &native["greatest_threat_registration"];
        let lists = if row["registration_before"].is_object() {
            assert_eq!(
                input["registration_context"],
                "greatest_threat_registration.after"
            );
            assert_eq!(row["registration_before"], registration["after"]);
            let liveness = row["candidate_liveness_before"].as_array().unwrap();
            assert_eq!(
                liveness
                    .iter()
                    .map(|actor| &actor["pointer"])
                    .collect::<Vec<_>>(),
                row["registration_before"]["techno"]["actors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .collect::<Vec<_>>(),
                "native supplied lifecycle order follows the actual Techno list"
            );
            &row["registration_before"]
        } else if input["greatest_threat"].is_object() || input["navigation_control"].is_object() {
            &registration["after"]
        } else {
            &registration["before"]
        };
        let pointers: BTreeMap<String, u64> = lists["techno"]["actors"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(ordinal, pointer)| (pointer.as_str().unwrap().to_owned(), ordinal as u64 + 1))
            .collect();
        // OriginalRim allocates the supplied Geometry cells in its input
        // order (CELLS+ordinal*0x200). anytown_geometry.inputs supplies y47..61,
        // x82..93. This is identity transport, not a map lookup/height port.
        let cells = (47_u16..62)
            .flat_map(|y| (82_u16..94).map(move |x| (x, y)))
            .enumerate()
            .map(|(ordinal, cell)| (format!("0x{:x}", 0x4000_0000 + ordinal * 0x200), cell))
            .collect::<BTreeMap<_, _>>();
        let actor_pointer = &setup[if input["family"] == "E1" {
            "e1"
        } else {
            "source"
        }];
        let actor = pointers[actor_pointer.as_str().unwrap()];
        let mut sim = Simulation::with_seed(input["scenario_seed"].as_u64().unwrap());
        sim.session.set_binary_frame_for_test(1);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        // Use the persistence owner to adopt the complete supplied original
        // cursor, including pre-fixture Main/MapGen history; no seed fitting.
        sim.scenario_rng =
            serde_json::from_value::<SimRng>(row["rng_before"]["scenario"].clone()).unwrap();
        sim.main_rng = serde_json::from_value::<SimRng>(row["rng_before"]["main"].clone()).unwrap();
        sim.mapgen_rng =
            serde_json::from_value::<SimRng>(row["rng_before"]["mapgen"].clone()).unwrap();
        let friendly = sim.interner.intern("SuppliedFriendlyHouse");
        let enemy = sim.interner.intern("SuppliedEnemyHouse");
        let country = sim.interner.intern("Americans");
        // Original fixture supplies House human bytes and country links, then
        // executes4F643B..4F6455. Whole House construction remains excluded.
        sim.houses
            .register(HouseState::new(friendly, 0, Some(country), true, 0, 10));
        sim.houses
            .register(HouseState::new(enemy, 0, Some(country), true, 0, 10));
        let source_pose = native["greatest_threat_rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["family"] == "MTNK")
            .unwrap()["before"]["position"]
            .clone();
        let mut placed_cells = BTreeMap::new();
        let mut supplied_poses = BTreeMap::new();
        for pointer in lists["techno"]["actors"].as_array().unwrap() {
            let pointer_text = pointer.as_str().unwrap();
            let id = pointers[pointer_text];
            // Constructor ordinals use the shared Rust namespace/cursor as
            // well as its entity store, so this supplied world can be saved.
            // Native Abstract IDs are transported separately by consumers.
            assert_eq!(sim.substrate.allocate_stable_id(), id);
            let extra = registration["placements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|placement| placement["actor"] == *pointer);
            let infantry = pointer == &setup["e1"]
                || extra.is_some_and(|placement| placement["label"] == "E1");
            let type_name = if infantry { "E1" } else { "MTNK" };
            let object = rules.object(type_name).unwrap();
            let placed = if pointer == &setup["source"] {
                &source_pose
            } else if pointer == &setup["e1"] {
                &native["e1_placement"]["xyz"]
            } else if pointer == &setup["victim"] {
                &native["victim_placement"]["xyz"]
            } else if pointer == &setup["candidate"] {
                &native["candidate_placement"]["xyz"]
            } else {
                &extra.unwrap()["xyz"]
            };
            let placed = xyz(placed);
            placed_cells.insert(id, ((placed[0] / 256) as u16, (placed[1] / 256) as u16));
            let mut pose = placed;
            if id == actor {
                pose = xyz(&row["before"]["position"]);
            } else if pointer == &setup["victim"] && input["archive_xyz"].is_array() {
                pose = xyz(&input["archive_xyz"]);
            } else if pointer == &setup["candidate"] && input["candidate_xyz"].is_array() {
                pose = xyz(&input["candidate_xyz"]);
            }
            let supplied_lifecycle =
                row["candidate_liveness_before"]
                    .as_array()
                    .and_then(|controls| {
                        controls
                            .iter()
                            .find(|control| control["pointer"] == *pointer)
                    });
            if let Some(control) = supplied_lifecycle {
                pose = xyz(&control["xyz"]);
                if id == actor {
                    assert_eq!(pose, xyz(&row["before"]["position"]));
                }
            }
            supplied_poses.insert(id, pose);
            let hostile = pointer == &setup["candidate"] || extra.is_some();
            let (mut entity, mut hot) = GameEntity::new_at_frame_for_test(
                id,
                (placed[0] / 256) as u16,
                (placed[1] / 256) as u16,
                4,
                0x80,
                if hostile { enemy } else { friendly },
                Health::new(object.strength),
                sim.interner.intern(type_name),
                if infantry {
                    EntityCategory::Infantry
                } else {
                    EntityCategory::Unit
                },
                0,
                object.sight as u16,
                !infantry,
                0,
            );
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(placed[0] % 256));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(placed[1] % 256));
            entity
                .position
                .set_exact_z_leptons_for_test(Some(placed[2]));
            let status = hot.status_mut_for_test();
            status.lifecycle_mut_for_test().set_in_limbo_for_test(
                if pointer == &setup["candidate"] {
                    input["candidate_live"] != true
                } else if let Some(extra) = extra {
                    input["greatest_threat"]["extra_live"][extra["label"].as_str().unwrap()] != true
                } else {
                    false
                },
            );
            if let Some(control) =
                row["inactive_candidate_readback"]
                    .as_array()
                    .and_then(|controls| {
                        controls
                            .iter()
                            .find(|control| control["pointer"] == *pointer)
                    })
            {
                // Preserve both explicitly supplied lifecycle bytes. Native
                //6F7D98 rejects InLimbo; the earlier scratch observation of
                //a limbo-only hit came from prototype_restore, not this row.
                status
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(control["limbo"] != 0);
                status
                    .lifecycle_mut_for_test()
                    .set_object_alive_for_test(control["alive"] != 0);
            }
            if let Some(control) = supplied_lifecycle {
                assert_eq!(
                    control["house"],
                    setup[if hostile { "enemy" } else { "house" }],
                    "recorded native House identity for {pointer_text}"
                );
                // These receipts occur after prototype_restore and the row's
                // explicit controls. Do not infer extra-candidate liveness
                // from the earlier scan arrays or outside-row scratch writes.
                status
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(control["limbo"] != 0);
                status
                    .lifecycle_mut_for_test()
                    .set_object_alive_for_test(control["alive"] != 0);
            }
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(true);
            status.set_in_playfield_for_test(true);
            entity.locomotor = Some(LocomotorState::from_object_type(object, 0));
            if infantry {
                entity.infantry = Some(InfantryRuntime::new());
            }
            if id == actor {
                let before = &row["before"];
                hot.mission_mut_for_test()
                    .apply_test_fixture(MissionTestFixture {
                        current: MissionId::from_raw(signed(&before["mission"])),
                        suspended: MissionId::NONE,
                        queued: MissionId::from_raw(signed(&before["queued"])),
                        movement_bypass_latch: 0,
                        handler_state: signed(&before["status"]) as u32,
                        mission_start_frame: 0,
                        ai_counter: signed(&before["visit"]) as u32,
                        dispatch_timer: MissionDispatchTimer::from_raw(
                            signed(&before["dispatch"][0]),
                            signed(&before["dispatch"][1]),
                        ),
                    });
                let target = |pointer: &Value| supplied_target(&pointers, &cells, pointer);
                entity.set_archive_target(target(&before["archive"]));
                // The oracle writes raw NavCom without Move_To. A supplied
                // nonnull NavCom therefore does not arm Walk's moving byte.
                entity
                    .navigation
                    .set_nav_com_for_test(target(&before["nav"]).map(NavTargetRef::from));
                if input["navigation_control"].is_object() {
                    entity
                        .navigation
                        .set_nav_com_aux_for_test(target(&before["aux"]).map(NavTargetRef::from));
                    entity.navigation.set_nav_queue_for_test(
                        before["nav_queue"]["entries"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|pointer| NavTargetRef::from(target(pointer).unwrap()))
                            .collect(),
                    );
                    entity.navigation.path_replay_mut().set_directions_for_test(
                        before["path"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|direction| signed(direction) as u8)
                            .collect(),
                    );
                    entity
                        .navigation
                        .path_replay_mut()
                        .set_reference_cell_for_test(Some((
                            signed(&before["reference_cell"][0]) as i16,
                            signed(&before["reference_cell"][1]) as i16,
                        )));
                    let path = entity.navigation.path_runtime_mut();
                    path.set_movement_timer_for_test(crate::sim::timer::CdTimer::from_raw(
                        signed(&before["movement_timer_words"][0]),
                        signed(&before["movement_timer_words"][2]),
                    ));
                    path.set_blocked_timer_for_test(crate::sim::timer::CdTimer::from_raw(
                        signed(&before["blocked_timer_words"][0]),
                        signed(&before["blocked_timer_words"][2]),
                    ));
                    path.set_path_blocked_for_test(before["blocked"] != 0);
                    path.set_retries_left_for_test(signed(&before["retry"]) as u32);
                }
                let head = xyz(&before["loco_head"]);
                if head != [0, 0, 0] {
                    let head = DriveCoord {
                        x: head[0],
                        y: head[1],
                        z: head[2],
                    };
                    if infantry {
                        entity.locomotor.as_mut().unwrap().set_step_head(Some(head));
                    } else {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_drive_state_for_test(Some(
                                    DriveLocomotionRuntime::default()
                                        .with_head_to_for_test(Some(head))
                                ))
                        );
                    }
                }
                if before["scan"] != 0 {
                    entity
                        .seldom
                        .foot_retarget_after_stop
                        .mark_stopped_cannot_fire();
                }
                // Foot+68D is serialized for every concrete Foot class. This
                // includes the supplied Unit raw-load control; it does not
                // establish a stock Unit producer for a nonzero byte.
                entity
                    .mission_leaf
                    .set_foot_firing_sequence(signed(&before["firing"]) as u8);
                if infantry {
                    entity
                        .mission_leaf
                        .set_infantry_doing_verified(signed(&before["doing"]))
                        .unwrap();
                    entity
                        .infantry
                        .as_mut()
                        .unwrap()
                        .set_is_prone_for_test(before["prone_6db"] == 1);
                    entity
                        .infantry
                        .as_mut()
                        .unwrap()
                        .set_idle_action_timer_for_test(MissionTimer::armed(
                            signed(&before["idle_timer"][0]) as u32,
                            signed(&before["idle_timer"][2]) as u32,
                        ));
                }
            }
            let inserted_id = entity.stable_id();
            sim.substrate.entities.insert_with_hot_for_test(entity, hot);
            if id == actor {
                let before = &row["before"];
                let target = |pointer: &Value| supplied_target(&pointers, &cells, pointer);
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(inserted_id)
                    .unwrap()
                    .set_for_test(target(&before["target"]));
                if infantry {
                    if let Some(words) = before["primary_facing_words"].as_array() {
                        sim.substrate
                            .entities
                            .body_facing_mut_for_test(inserted_id)
                            .unwrap()
                            .snap(signed(&words[0]) as u16, 1);
                    }
                    let words = before["sequence_timer_words"].as_array();
                    let word = |index| words.and_then(|w| w.get(index)).map_or(0, signed);
                    sim.substrate.entities.install_native_stage_fixture(
                        inserted_id,
                        crate::sim::stage::StageClass::from_native_fixture(
                            before["frame_f8"].as_i64().unwrap_or(0) as i32,
                            0,
                            crate::sim::timer::CdTimer::from_raw(word(0), word(2)),
                            word(3),
                            1,
                        ),
                    );
                }
                sim.substrate
                    .entities
                    .passive_scan_mut_for_test(inserted_id)
                    .unwrap()
                    .set_passive_scan_timer_for_test(MissionTimer::armed(
                        signed(&before["targeting_timer"][0]) as u32,
                        signed(&before["targeting_timer"][2]) as u32,
                    ));
            }
        }
        if row["destination_input_readback"].is_object() {
            let before = &row["destination_input_readback"]["archive_object"];
            let archive_id = pointers[setup["victim"].as_str().unwrap()];
            let (_, mut archive_hot) = sim
                .substrate
                .entities
                .hot_slot_mut_for_test(archive_id)
                .unwrap();
            archive_hot
                .mission_mut()
                .apply_test_fixture(MissionTestFixture {
                    current: MissionId::from_raw(signed(&before["mission"])),
                    suspended: MissionId::NONE,
                    queued: MissionId::from_raw(signed(&before["queued"])),
                    movement_bypass_latch: 0,
                    handler_state: signed(&before["status"]) as u32,
                    mission_start_frame: 0,
                    ai_counter: signed(&before["visit"]) as u32,
                    dispatch_timer: MissionDispatchTimer::from_raw(
                        signed(&before["dispatch"][0]),
                        signed(&before["dispatch"][1]),
                    ),
                });
            archive_hot
                .status_mut()
                .set_on_bridge_for_test(before["on_bridge"] != 0);
            sim.substrate
                .entities
                .passive_scan_mut_for_test(archive_id)
                .unwrap()
                .set_passive_scan_timer_for_test(MissionTimer::armed(
                    signed(&before["targeting_timer"][0]) as u32,
                    signed(&before["targeting_timer"][2]) as u32,
                ));
            assert_eq!(before["nav"], "0x0");
            assert_eq!(before["target"], "0x0");
            assert_eq!(before["archive"], "0x0");
            assert_eq!(
                row["destination_input_readback"]["archive_locomotor"]["head"],
                json!([0, 0, 0])
            );
            assert_eq!(
                row["destination_input_readback"]["archive_locomotor"]["destination"],
                json!([0, 0, 0])
            );
        }
        // Cell membership comes from actual placement, not subsequently
        // supplied XYZ controls. Limbo controls deliberately retain Cell and
        // Display registration, just as the native oracle does.
        let logic: Vec<u64> = lists["logic"]["actors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pointer| pointers[pointer.as_str().unwrap()])
            .collect();
        for &id in &logic {
            let (rx, ry) = placed_cells[&id];
            let sub_cell = (sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .category()
                .is_infantry())
            .then_some(2);
            sim.substrate.occupancy.add(
                rx,
                ry,
                id,
                MovementLayer::Ground,
                sub_cell,
                CellListInsertion::PrependNonBuilding,
            );
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        sim.set_logic_order_for_test(logic);
        // The original row writes pose/layer controls AFTER Unlimbo. They do
        // not reinsert Display or relocate the native Cell lists. In
        // particular a NullCoord archive keeps its original Display slot.
        for (id, pose) in supplied_poses {
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(id)
                .unwrap();
            entity.position.set_rx_for_test((pose[0] / 256) as u16);
            entity.position.set_ry_for_test((pose[1] / 256) as u16);
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(pose[0] % 256));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(pose[1] % 256));
            entity.position.set_exact_z_leptons_for_test(Some(pose[2]));
            if id == actor {
                status.set_on_bridge_for_test(row["before"]["on_bridge"] != 0);
            }
        }
        let fixture = Self {
            sim,
            actor,
            pointers,
            cells,
        };
        for (actual, native_order, list) in [
            (
                fixture
                    .sim
                    .substrate
                    .entities
                    .values()
                    .map(GameEntity::stable_id)
                    .collect::<Vec<_>>(),
                &lists["techno"]["actors"],
                "Techno",
            ),
            (
                fixture.sim.logic_order().to_vec(),
                &lists["logic"]["actors"],
                "Logic",
            ),
            (
                fixture
                    .sim
                    .display_layers()
                    .members(DisplayLayer::GROUND)
                    .to_vec(),
                &lists["ground_display"]["actors"],
                "Ground Display",
            ),
        ] {
            let mut actual = actual;
            let mut expected: Vec<u64> = native_order
                .as_array()
                .unwrap()
                .iter()
                .map(|pointer| fixture.id(pointer).unwrap())
                .collect();
            // VERA keeps Ground as an unordered set (`DisplayLayers::submit`).
            if list == "Ground Display" {
                actual.sort_unstable();
                expected.sort_unstable();
            }
            assert_eq!(actual, expected, "supplied {list} registration order");
        }
        assert_rng(
            &fixture.sim,
            &row["rng_before"],
            input["name"].as_str().unwrap(),
        );
        fixture
    }
}

#[test]
fn original_rules_key_controls_match_sequential_production_reads() {
    let receipt = &oracle()["rules_reader_receipts"];
    let mut layers = RulesLayerStack::new(IniFile::empty());
    let mut rules = RuleSet::from_rules_layers(&layers).unwrap();
    assert_eq!(rules_receipt(&rules), receipt["constructor"]["after"]);
    //665650 stores the IdleActionFrequency double at667574/66757E but does
    //not initialize+1724. The native canary stays supplied; Rust deliberately
    //starts it at deterministic zero instead of exposing allocation garbage.
    let retained = &receipt["constructor_retained_guard_control"];
    assert_eq!(
        retained["before"]["guard_mode_stray"],
        retained["after"]["guard_mode_stray"]
    );
    assert_ne!(
        rules.general.guard_mode_stray,
        signed(&retained["after"]["guard_mode_stray"])
    );
    for control in receipt["controls"].as_array().unwrap() {
        let name = control["name"].as_str().unwrap();
        assert_eq!(
            rules_receipt(&rules),
            control["before"],
            "{name}: current default"
        );
        layers.push(RulesLayerKind::Scenario, sections_ini(&control["sections"]));
        rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(
            rules_receipt(&rules),
            control["after"],
            "{name}: production read"
        );
    }
    assert_eq!(receipt["controls"].as_array().unwrap().len(), 10);
}

/// Adopt only the Cell+48 height/identity observations used by these handler
/// prefixes. These are native getter receipts, not values calculated by Rust.
/// Other terrain and whole-map path/zone initialization remain outside this
/// fixture; full home queries use the retail map fixture in a separate test.
pub(in crate::sim::world::techno_ai) fn install_recorded_cell_coordinates(
    fixture: &mut SuppliedFootFixture,
) {
    let stride = oracle()["world"]["zone_storage"]["stride"]
        .as_u64()
        .unwrap() as u16;
    let mut cells = (0..stride)
        .flat_map(|y| (0..stride).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y)))
        .collect::<Vec<_>>();
    for row in oracle()["rows"].as_array().unwrap() {
        for event in row["events"].as_array().unwrap() {
            if event["kind"] != "physical_getcoords" {
                continue;
            }
            let Some(&(x, y)) = fixture.cells.get(event["this"].as_str().unwrap()) else {
                continue;
            };
            let coord = xyz(&event["xyz"]);
            assert_eq!(
                [i32::from(x) * 256 + 128, i32::from(y) * 256 + 128],
                [coord[0], coord[1]]
            );
            // The observed Cell receivers are flat ground at level4;
            // this test does not fit or infer a slope from getter output.
            assert_eq!(coord[2], 416);
            cells[usize::from(y) * usize::from(stride) + usize::from(x)] =
                crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 4, false);
        }
    }
    // Original Cell486840 -> Unlimbo receipts independently establish the
    // ground under every real registered candidate. Missing this supplied
    // map state makes exact-Z416 appear airborne to5F5F40/+54, changing the
    // shared SelectWeapon/GetFireError owner before the scan can score it.
    let native = oracle();
    let source = native["greatest_threat_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["family"] == "MTNK")
        .unwrap()["before"]["position"]
        .clone();
    let mut placements = vec![
        &source,
        &native["e1_placement"]["xyz"],
        &native["victim_placement"]["xyz"],
        &native["candidate_placement"]["xyz"],
    ];
    placements.extend(
        native["greatest_threat_registration"]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .map(|placement| &placement["xyz"]),
    );
    for placement in placements {
        let [x, y, z] = xyz(placement);
        assert_eq!(z, 416, "observed original flat Cell placement height");
        let (x, y) = ((x / 256) as u16, (y / 256) as u16);
        cells[usize::from(y) * usize::from(stride) + usize::from(x)] =
            crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 4, false);
    }
    let mut terrain =
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(stride, stride, cells);
    terrain.test_set_native_allocated_cells(&fixture.cells.values().copied().collect::<Vec<_>>());
    install_resolved_terrain_for_new_map(
        &mut fixture.sim.terrain_objects,
        &mut fixture.sim.houses,
        &mut fixture.sim.movement_pass_cache,
        &mut fixture.sim.map.resolved_terrain,
        &mut fixture.sim.map.shared_cell_dummy,
        &mut fixture.sim.map.real_cell_bridge_flags_0x1180,
        &mut fixture.sim.map.dynamic_terrain_cells,
        &mut fixture.sim.map.ice_cracks,
        terrain,
    );
}

pub(in crate::sim::world::techno_ai) fn assert_foot_projection(
    fixture: &SuppliedFootFixture,
    row: &Value,
) {
    let name = row["input"]["name"].as_str().unwrap();
    let expected = &row["after"];
    let blocks_landing = fixture.sim.substrate.entities.flight_attitude(fixture.actor).blocks_landing();
    let (actor, actor_hot) = fixture
        .sim
        .substrate
        .entities
        .get_with_hot(fixture.actor)
        .unwrap();
    let actor_mission = actor_hot.mission();
    assert_eq!(
        actor_mission.current().raw(),
        signed(&expected["mission"]),
        "{name}: mission"
    );
    assert_eq!(
        actor_mission.queued().raw(),
        signed(&expected["queued"]),
        "{name}: queued"
    );
    assert_eq!(
        actor_mission.handler_state(),
        signed(&expected["status"]) as u32,
        "{name}: status"
    );
    assert_eq!(
        fixture
            .sim
            .substrate
            .entities
            .mission_ai_counter(fixture.actor)
            .unwrap(),
        signed(&expected["visit"]) as u32,
        "{name}: visit"
    );
    assert_eq!(
        actor.archive_target(),
        fixture.target(&expected["archive"]),
        "{name}: archive"
    );
    assert_eq!(
        fixture
            .sim
            .substrate
            .entities
            .attack_target_of(fixture.actor),
        fixture.target(&expected["target"]),
        "{name}: TarCom"
    );
    assert_eq!(
        actor.navigation.nav_com(),
        fixture.nav(&expected["nav"]),
        "{name}: NavCom"
    );
    assert_eq!(
        actor.foot_retarget_after_stop(),
        expected["scan"] != 0,
        "{name}: Foot+688"
    );
    assert_eq!(
        [
            actor_mission.dispatch_timer().start_frame(),
            actor_mission.dispatch_timer().delay()
        ],
        [
            signed(&expected["dispatch"][0]),
            signed(&expected["dispatch"][1])
        ],
        "{name}: dispatch timer"
    );
    let passive = fixture
        .sim
        .substrate
        .entities
        .passive_scan(actor.stable_id())
        .unwrap();
    assert_eq!(
        [
            passive.timer().start_frame() as i32,
            passive.timer().duration() as i32
        ],
        [
            signed(&expected["targeting_timer"][0]),
            signed(&expected["targeting_timer"][2])
        ],
        "{name}: passive targeting timer"
    );
    let position = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
    assert_eq!(
        [position.x, position.y, position.z],
        xyz(&expected["position"]),
        "{name}: physical XYZ"
    );
    assert_eq!(
        fixture.sim.substrate.entities.on_bridge(fixture.actor),
        expected["on_bridge"] != 0,
        "{name}: OnBridge"
    );
    assert_eq!(
        actor.mission_leaf.foot_firing_sequence_latch(),
        signed(&expected["firing"]) as u8,
        "{name}: Foot+68D firing"
    );
    if let Some(leaf) = actor.mission_leaf.as_infantry() {
        assert_eq!(leaf.doing(), signed(&expected["doing"]), "{name}: Doing");
        let timer = actor.infantry.as_ref().unwrap().idle_action_timer();
        assert_eq!(
            [timer.start_frame() as i32, timer.duration() as i32],
            [
                signed(&expected["idle_timer"][0]),
                signed(&expected["idle_timer"][2])
            ],
            "{name}: idle timer"
        );
        if expected["frame_f8"].is_number() {
            assert_eq!(
                fixture
                    .sim
                    .substrate
                    .entities
                    .stage(fixture.actor)
                    .unwrap()
                    .value(),
                signed(&expected["frame_f8"]),
                "{name}: action frame"
            );
        }
        if expected["primary_facing_words"].is_array() {
            assert_eq!(
                fixture
                    .sim
                    .substrate
                    .entities
                    .body_facing_current(fixture.actor, 1)
                    .unwrap(),
                signed(&expected["primary_facing_words"][0]) as u16,
                "{name}: primary facing"
            );
        }
        if expected["walk_moving"].is_object() {
            assert_eq!(
                crate::sim::movement::motion_query::is_moving(actor, blocks_landing),
                Some(expected["walk_moving"]["value"] != 0),
                "{name}: actual Walk IsMoving"
            );
        }
    }
    assert_rng(&fixture.sim, &row["rng_after"], name);
}

fn assert_full_retail_row_context(rules: &RuleSet, row: &Value) {
    assert_eq!(
        row["input"]["reader_context"],
        "weapon_reader_receipts.after"
    );
    let context = row["input"]["rules_context"].as_str().unwrap();
    assert_eq!(
        rules_receipt(rules),
        oracle()["rules_reader_receipts"][context],
        "new original rows declare their actual AudioVisual reader chronology"
    );
}

#[test]
fn original_full_retail_supplied_rescue_gates_compare_distance_and_range_prerequisites() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut compared = 0;
    for row in oracle()["retail_weapon_rows"].as_array().unwrap() {
        if row["input"]["supplied_scanner_result"].is_null() {
            continue;
        }
        let name = row["input"]["name"].as_str().unwrap();
        assert_full_retail_row_context(&rules, row);
        let mut fixture = SuppliedFootFixture::new(row, &rules);
        install_recorded_cell_coordinates(&mut fixture);
        let distance = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "math" && event["pc"] == "0x4de0db")
            .unwrap();
        assert_eq!(
            object_distance_to(
                &fixture.sim.substrate.entities,
                &fixture.sim.substrate.voxel_anims,
                &fixture.sim.terrain_objects,
                fixture.sim.map.resolved_terrain.as_ref(),
                fixture.id(&row["before"]["archive"]).unwrap(),
                fixture
                    .target(&row["input"]["supplied_scanner_result"])
                    .unwrap(),
            ),
            Some(signed(&distance["eax"])),
            "{name}: original inline rescue distance at4DE0DB"
        );
        let range = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "threat_range")
            .unwrap();
        assert_eq!(range["caller"], "0x4de0f3");
        assert_eq!(range["args"][0], 1);
        assert_eq!(
            crate::sim::combat::threat_range::object_threat_range(
                &fixture.sim.substrate.entities,
                &fixture.sim.interner,
                fixture.actor,
                &rules
            ),
            signed(&range["result_eax"]),
            "{name}: original live7012C0/707E60 range"
        );
        assert_rng(&fixture.sim, &row["rng_after"], name);
        compared += 1;
    }
    // These controls substitute the original scan return at its caller. This
    // API exposes the live scanner, not a supplied-pick handler seam. Compare
    // the two original numeric prerequisites only; assignment/refusal in the
    // isolated3839/3840/3841 controls is not certified by this test.
    assert_eq!(compared, 3);
}

#[test]
fn original_ground_fireup_stage_uses_absolute_native_frames() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let base = oracle()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "E1_area_guard_post")
        .unwrap();
    let mut compared = 0;
    for case in oracle()["ground_firing_receipt"]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| {
            case["input"]["expiry_after_completed_ai_calls"].is_null()
                && !case["frames"].as_array().unwrap().is_empty()
        })
    {
        let name = case["input"]["name"].as_str().unwrap();
        let frames = case["frames"].as_array().unwrap();
        let mut row = base.clone();
        row["before"]["doing"] = json!(0);
        row["before"]["frame_f8"] = json!(0);
        let mut fixture = SuppliedFootFixture::new(&row, &rules);
        fixture
            .sim
            .session
            .set_binary_frame_for_test(frames[0]["native_frame"].as_u64().unwrap() as u32);
        fixture
            .sim
            .substrate
            .entities
            .status_mut_for_test(fixture.actor)
            .unwrap()
            .set_on_bridge_for_test(case["input"]["source_on_bridge"] != 0);
        let rng = (
            fixture.sim.scenario_rng.logical_state(),
            fixture.sim.main_rng.logical_state(),
            fixture.sim.mapgen_rng.logical_state(),
        );
        // Original whole51BAB0 observations transport only the stage boundary
        // here: real DoAction51D6F0 starts FireUp after that visit's Techno step.
        // This direct-owner regression excludes Mission cadence/firing/launch;
        // it does not substitute a whole native AI or shot comparison.
        assert!(
            infantry_do_action(
                fixture.sim.playfield_bounds(),
                fixture.sim.playfield_size_height(),
                fixture.sim.object_placement_scope_depth(),
                &mut fixture.sim.substrate,
                &mut fixture.sim.interner,
                &fixture.sim.terrain_objects,
                &fixture.sim.session,
                &fixture.sim.debug_tools,
                &mut fixture.sim.scenario_rng,
                &fixture.sim.fog,
                &fixture.sim.house_alliances,
                &mut fixture.sim.lifecycle_test_events,
                &mut fixture.sim.sound_events,
                &*fixture.sim.team_script_vm,
                &fixture.sim.houses,
                fixture.sim.map.zone_grid.as_ref(),
                &fixture.sim.map.path_grid,
                &fixture.sim.map.resolved_terrain,
                &fixture.sim.map.shared_cell_dummy,
                fixture.sim.map.overlay_grid.as_ref(),
                &fixture.sim.ares_firestorm,
                &fixture.sim.trigger_runtime,
                fixture.actor,
                4,
                false,
                &rules
            )
            .unwrap()
        );
        for (index, frame) in frames.iter().enumerate() {
            fixture
                .sim
                .session
                .set_binary_frame_for_test(frame["native_frame"].as_u64().unwrap() as u32);
            if index != 0 {
                fixture
                    .sim
                    .substrate
                    .entities
                    .tick_native_stage(fixture.actor, fixture.sim.session.binary_frame() as i32);
            }
            assert_eq!(
                fixture
                    .sim
                    .substrate
                    .entities
                    .stage(fixture.actor)
                    .unwrap()
                    .value(),
                signed(&frame["after"]["frame_f8"]),
                "{name}: native absolute frame {}",
                fixture.sim.session.binary_frame()
            );
        }
        assert_eq!(
            (
                fixture.sim.scenario_rng.logical_state(),
                fixture.sim.main_rng.logical_state(),
                fixture.sim.mapgen_rng.logical_state(),
            ),
            rng,
            "DoAction(random0) and the Stage primitive draw no RNG"
        );
        compared += 1;
    }
    assert_eq!(compared, 4);
}

fn native_clock_fixture(sample: &Value) -> crate::sim::stage::StageClass {
    crate::sim::stage::StageClass::from_native_fixture(
        signed(&sample["value"]),
        sample["changed"].as_u64().unwrap() as u8,
        crate::sim::timer::CdTimer::from_raw(
            signed(&sample["timer"]["start"]),
            signed(&sample["timer"]["duration"]),
        ),
        signed(&sample["rate"]),
        signed(&sample["increment"]),
    )
}

/// Original scalar instruction blocks only, with caller state declared by
/// the corpus. This establishes numeric clock behavior, not whole class AI.
#[test]
fn native_stage_clock_matches_original_techno_and_building_blocks() {
    let corpus = oracle();
    let receipt = &corpus["stage_clock_receipt"];
    assert_eq!(receipt["native_text_unchanged"], true);
    assert_eq!(receipt["native_vtables_unchanged"], true);
    let rows = receipt["clock_rows"].as_array().unwrap();
    let mut visits = 0;
    for row in rows {
        let input = &row["input"];
        let family = input["family"].as_str().unwrap();
        let name = input["name"].as_str().unwrap();
        assert!(matches!(family, "techno" | "building"));
        let frames = row["frames"].as_array().unwrap();
        let mut stage = native_clock_fixture(&frames[0]["before"]);
        for frame in frames {
            let at = format!("{family}/{name}: {}", frame["native_frame"]);
            assert_eq!(
                stage,
                native_clock_fixture(&frame["before"]),
                "{at}: prior state"
            );
            stage.advance(signed(&frame["native_frame"]));
            assert_eq!(
                stage,
                native_clock_fixture(&frame["after"]),
                "{at}: original clock outputs"
            );
            assert_eq!(
                frame["rng_before"], frame["rng_after"],
                "{at}: full three native RNG states"
            );
            assert!(
                frame["callback_events"].as_array().unwrap().is_empty(),
                "{at}: no replaced class callback"
            );
            visits += 1;
        }
    }
    assert_eq!((rows.len(), visits), (36, 58));
}

/// Infantry51BC9F calls Foot4DA539/Techno6F9E50 even for a retained Die1
/// sequence. This projects its shared clock against the executed scalar
/// Stage block; it does not certify the remainder of the dying AI subset.
#[test]
fn dying_infantry_visits_shared_native_clock() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let corpus = oracle();
    let base = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "E1_area_guard_post")
        .unwrap();
    let clock = corpus["stage_clock_receipt"]["clock_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["family"] == "techno" && row["input"]["name"] == "running_repeated_and_gap"
        })
        .unwrap();
    let frame = &clock["frames"][0];
    let mut fixture = SuppliedFootFixture::new(base, &rules);
    fixture
        .sim
        .session
        .set_binary_frame_for_test(signed(&frame["native_frame"]) as u32);
    begin_infantry_death_sequence(
        fixture.sim.playfield_bounds(),
        fixture.sim.playfield_size_height(),
        fixture.sim.object_placement_scope_depth(),
        &mut fixture.sim.substrate,
        &mut fixture.sim.interner,
        &fixture.sim.terrain_objects,
        &fixture.sim.session,
        &fixture.sim.debug_tools,
        &mut fixture.sim.scenario_rng,
        &fixture.sim.fog,
        &fixture.sim.house_alliances,
        &mut fixture.sim.lifecycle_test_events,
        &mut fixture.sim.sound_events,
        &*fixture.sim.team_script_vm,
        &fixture.sim.houses,
        fixture.sim.map.zone_grid.as_ref(),
        &fixture.sim.map.path_grid,
        &fixture.sim.map.resolved_terrain,
        &fixture.sim.map.shared_cell_dummy,
        fixture.sim.map.overlay_grid.as_ref(),
        &fixture.sim.ares_firestorm,
        &fixture.sim.trigger_runtime,
        fixture.actor,
        crate::sim::world::InfantryDeathSequence::Die1,
        &rules,
    );
    let (_, mut hot) = fixture
        .sim
        .substrate
        .entities
        .hot_slot_mut_for_test(fixture.actor)
        .unwrap();
    hot.health_mut().set_for_test(0);
    *hot.stage_mut() = native_clock_fixture(&frame["before"]);
    fixture.sim.object_ai_visit_one(
        fixture.actor,
        Some(&rules),
        &mut super::super::ObjectAiCtx::default(),
    );
    assert_eq!(
        fixture.sim.substrate.entities.stage(fixture.actor).unwrap(),
        native_clock_fixture(&frame["after"]),
        "retained Die1 shares the executed Techno stage clock"
    );
}

/// The production save envelope must retain the native clock's full signed
/// state. Resuming each saved visit compares against the next original block
/// execution, including paused, negative, wrapping and repeated-frame inputs.
#[test]
fn saved_native_stage_resumes_original_clock_and_changes_world_hash() {
    use crate::sim::game_entity::GameEntity;
    use crate::sim::snapshot::GameSnapshot;
    let corpus = oracle();
    let rows = corpus["stage_clock_receipt"]["clock_rows"]
        .as_array()
        .unwrap();
    let mut compared = 0;
    for row in rows {
        let mut sim = Simulation::new();
        assert_eq!(sim.substrate.allocate_stable_id(), 1);
        let actor = GameEntity::test_default(1, "CLOCK", "Americans", 2, 2);
        let frames = row["frames"].as_array().unwrap();
        sim.substrate.entities.insert(actor);
        sim.substrate
            .entities
            .install_native_stage_fixture(1, native_clock_fixture(&frames[0]["before"]));
        for frame in frames {
            let name = row["input"]["name"].as_str().unwrap();
            let at = format!("{name}: {}", frame["native_frame"]);
            let before = native_clock_fixture(&frame["before"]);
            let after = native_clock_fixture(&frame["after"]);
            let before_hash = sim.state_hash();
            let bytes = GameSnapshot::save_validated(&sim, 0, 0, &at, 0);
            sim = GameSnapshot::load_validated(&bytes, 0, 0, sim.session.map_name())
                .unwrap()
                .sim;
            assert_eq!(
                sim.substrate.entities.stage(1).unwrap(),
                before,
                "{at}: every retained clock field survives the save"
            );
            sim.substrate
                .entities
                .tick_native_stage(1, signed(&frame["native_frame"]));
            assert_eq!(
                sim.substrate.entities.stage(1).unwrap(),
                after,
                "{at}: resumed visit matches original execution"
            );
            assert_eq!(
                sim.state_hash() == before_hash,
                before == after,
                "{at}: changing the native clock changes the world checksum"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 58);
}

#[test]
fn original_do_action_restart_preserves_independent_stage_fields() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let corpus = oracle();
    let base = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "E1_area_guard_post")
        .unwrap();
    let rows = corpus["stage_clock_receipt"]["action_restart_rows"]
        .as_array()
        .unwrap();
    for native in rows {
        let name = native["input"]["name"].as_str().unwrap();
        let mut row = base.clone();
        row["before"]["doing"] = native["doing_before"].clone();
        let mut fixture = SuppliedFootFixture::new(&row, &rules);
        fixture
            .sim
            .session
            .set_binary_frame_for_test(signed(&native["input"]["native_frame"]) as u32);
        fixture
            .sim
            .substrate
            .entities
            .install_native_stage_fixture(fixture.actor, native_clock_fixture(&native["before"]));
        let before_rng = (
            fixture.sim.scenario_rng.logical_state(),
            fixture.sim.main_rng.logical_state(),
            fixture.sim.mapgen_rng.logical_state(),
        );
        let args = &native["input"]["args"];
        assert_eq!(args[2], 0, "{name}: original random-first-stage argument");
        let accepted = infantry_do_action(
            fixture.sim.playfield_bounds(),
            fixture.sim.playfield_size_height(),
            fixture.sim.object_placement_scope_depth(),
            &mut fixture.sim.substrate,
            &mut fixture.sim.interner,
            &fixture.sim.terrain_objects,
            &fixture.sim.session,
            &fixture.sim.debug_tools,
            &mut fixture.sim.scenario_rng,
            &fixture.sim.fog,
            &fixture.sim.house_alliances,
            &mut fixture.sim.lifecycle_test_events,
            &mut fixture.sim.sound_events,
            &*fixture.sim.team_script_vm,
            &fixture.sim.houses,
            fixture.sim.map.zone_grid.as_ref(),
            &fixture.sim.map.path_grid,
            &fixture.sim.map.resolved_terrain,
            &fixture.sim.map.shared_cell_dummy,
            fixture.sim.map.overlay_grid.as_ref(),
            &fixture.sim.ares_firestorm,
            &fixture.sim.trigger_runtime,
            fixture.actor,
            signed(&args[0]),
            args[1] != 0,
            &rules,
        )
        .unwrap();
        assert_eq!(
            u8::from(accepted),
            native["returned_al"].as_u64().unwrap() as u8,
            "{name}: actual AL"
        );
        let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
        assert_eq!(
            actor.mission_leaf.as_infantry().unwrap().doing(),
            signed(&native["doing_after"]),
            "{name}: Doing"
        );
        assert_eq!(
            fixture.sim.substrate.entities.stage(fixture.actor).unwrap(),
            native_clock_fixture(&native["after"]),
            "{name}: all retained clock fields"
        );
        assert_eq!(
            native["rng_before"], native["rng_after"],
            "{name}: original full RNG states"
        );
        assert_eq!(
            (
                fixture.sim.scenario_rng.logical_state(),
                fixture.sim.main_rng.logical_state(),
                fixture.sim.mapgen_rng.logical_state()
            ),
            before_rng,
            "{name}: Rust action consumes no RNG"
        );
    }
    assert_eq!(rows.len(), 2);
}
