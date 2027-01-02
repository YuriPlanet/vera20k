//! The Lightning Storm (`lightning_storm`): its native comparisons against
//! `tools/superweapon_oracle.json` (`storm_start`, `storm_cloud`,
//! `storm_pixel_heights`, `storm_strike`, `storm_process`; `--check`
//! regenerates them), its strike's effects on the world, and a storm on
//! retail rules through production frames.
//!
//! The oracle stubs AnimClass's constructor, SelectAnim, the flash and
//! Apply_area_damage, recording each call, so a row's Scenario stream holds
//! the storm's own draws. VERA runs its ports of those calls; on the
//! fixture's anim types and empty cells they draw nothing either.

use super::chronosphere_tests::{charge_super, retail_rules_binding};
use super::lightning_storm::{self, LightningStorm};
use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, test_grid};
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioLightingProfile;
use crate::sim::superweapon::cell_receiver_tests::test_terrain_cell;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const STORM: &str = "LightningStormSpecial";
/// The oracle's anim types (`STORM_CLOUDS`, `STORM_BOLTS`, `STORM_DEBRIS`
/// and the explosion): name, SHP height, SHP frames.
const FIXTURE_ANIMS: [(&str, i32, i32); 9] = [
    ("WCCLOUD1", 80, 20),
    ("WCCLOUD2", 80, 21),
    ("WCLBOLT1", 381, 10),
    ("WCLBOLT2", 381, 11),
    ("WCLBOLT3", 381, 12),
    ("DBRIS1SM", 0, 9),
    ("DBRIS2SM", 0, 9),
    ("DBRIS3SM", 0, 9),
    ("WCBOLTX", 0, 9),
];
/// The oracle's map: cells beyond its 60-cell Size stay real cells.
const FIXTURE_MAP: u16 = 128;

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

/// The oracle's Rules: retail's storm keys (`STORM_RETAIL`), its anim types
/// with their SHP heights and frames bound, `Sound17` for its one sound, and
/// a warhead for `LightningWarhead=`.
fn fixture_rules() -> RuleSet {
    // The anims are registered, as retail registers the clouds and bolts, so
    // that Ares's Find-only WeatherCon* reads (Buf_General 1005BB00, hook
    // 0x66D55E) resolve them too.
    let anims: String = FIXTURE_ANIMS
        .iter()
        .enumerate()
        .map(|(index, (name, ..))| format!("{index}={name}\n"))
        .collect();
    fixture_rules_with(&format!(
        "[Animations]\n{anims}[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n"
    ))
}

/// [`fixture_rules`] with `extra` sections in place of its empty type lists.
fn fixture_rules_with(extra: &str) -> RuleSet {
    fixture_rules_with_general("", extra)
}

/// [`fixture_rules_with`], with `general_extra`'s `Key=Value` lines in
/// `[General]`, each replacing the fixture's line of that key (the reader
/// keeps a duplicate key's first value).
fn fixture_rules_with_general(general_extra: &str, extra: &str) -> RuleSet {
    const GENERAL: &str = "LightningDeferment=250\nLightningDamage=250\n\
         LightningStormDuration=180\nLightningHitDelay=10\nLightningScatterDelay=5\n\
         LightningCellSpread=10\nLightningSeparation=3\nLightningWarhead=IonWH\n\
         WeatherConBoltExplosion=WCBOLTX\nWeatherConClouds=WCCLOUD1,WCCLOUD2\n\
         WeatherConBolts=WCLBOLT1,WCLBOLT2,WCLBOLT3\nMetallicDebris=DBRIS1SM,DBRIS2SM,DBRIS3SM\n";
    let key = |line: &str| line.split('=').next().unwrap_or_default().to_owned();
    let general: String = GENERAL
        .lines()
        .filter(|line| !general_extra.lines().any(|extra| key(extra) == key(line)))
        .chain(general_extra.lines())
        .map(|line| format!("{line}\n"))
        .collect();
    let rules_ini = IniFile::from_str(&format!(
        "[General]\n{general}\
         [AudioVisual]\nLightningSounds=Sound17\nStormSound=WeatherIntro\n\
         [Warheads]\n0=IonWH\n\
         [IonWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{extra}"
    ));
    let art_ini = IniFile::from_str(
        &FIXTURE_ANIMS
            .iter()
            .map(|(name, ..)| format!("[{name}]\nRate=900\n"))
            .collect::<String>(),
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    for (name, height, frames) in FIXTURE_ANIMS {
        rules.bind_anim_frame_count_for_test(name, frames);
        rules.bind_anim_shp_height_for_test(name, height);
    }
    rules
}

/// A fixture cell: the row's Level (signed), bridge bit and land over a
/// flat passable cell.
fn fixture_cell(x: u16, y: u16, spec: Option<&Value>) -> ResolvedTerrainCell {
    let mut cell = test_terrain_cell(x, y);
    let Some(spec) = spec else {
        return cell;
    };
    if let Some(level) = spec.get("level").and_then(Value::as_i64) {
        cell.level = level as i8 as u8;
    }
    if spec.get("bridge").and_then(Value::as_bool) == Some(true) {
        cell.bridge_facts = BridgeCellFacts {
            raw_flags: BRIDGE_FLAG_STRUCTURAL,
            ..BridgeCellFacts::default()
        };
    }
    if let Some(land) = spec.get("land").and_then(Value::as_i64) {
        cell.land_type = land as u8;
    }
    cell
}

/// The oracle's world (`StormFixture`): a 128-cell square of `specs` cells
/// whose Size (`MapClass+0xF4/+0xF8`) is `size`; houses `H0..` from `houses`
/// (ally bits, defeated) with settled power states, `player` the PlayerPtr;
/// the Scenario stream seeded with `seed` at `frame`.
fn fixture_world(
    rules: &RuleSet,
    seed: i32,
    frame: i32,
    size: (i32, i32),
    specs: &[((u16, u16), &Value)],
    houses: &[Value],
    player: Option<usize>,
) -> (Simulation, Vec<InternedId>) {
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.resolve_rule_animation_lists(rules);
    sim.scenario_rng = SimRng::new(seed as u64);
    sim.session.set_binary_frame_for_test(frame as u32);
    sim.session.set_map_width_for_test(FIXTURE_MAP);
    sim.session.set_map_height_for_test(FIXTURE_MAP);
    sim.map.resolved_terrain = Some(test_grid(FIXTURE_MAP, FIXTURE_MAP, |x, y| {
        fixture_cell(
            x,
            y,
            specs
                .iter()
                .find(|(at, _)| *at == (x, y))
                .map(|(_, spec)| *spec),
        )
    }));
    let span = i32::from(FIXTURE_MAP);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: size.0,
        off_fc: -span,
        off_100: -span,
        off_104: span * 2,
        off_108: span * 2,
    }));
    sim.set_playfield_size_height_for_test(Some(size.1));
    let terrain_key: Vec<_> = specs
        .iter()
        .map(|(at, spec)| (*at, spec.to_string()))
        .collect();
    crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, terrain_key);
    let mut ids = Vec::new();
    for (index, house) in houses.iter().enumerate() {
        let name = format!("H{index}");
        let id = sim.interner.intern(&name);
        let mut state = HouseState::new(id, 0, None, Some(index) == player, 0, 10);
        state.set_is_defeated_for_test(flag(&house[1]));
        sim.houses.register(state);
        sim.power_states
            .map_mut_for_test()
            .insert(id, PowerState::settled_for_test());
        let bits = int(&house[0]);
        let allies = sim.house_alliances_mut_for_test().entry(name).or_default();
        for other in (0..31).filter(|other| bits & (1 << other) != 0) {
            allies.insert(format!("H{other}"));
        }
        ids.push(id);
    }
    sim.session
        .set_current_house_for_test(player.map(|index| ids[index]));
    (sim, ids)
}

/// Shared declared map/House/animation priors for original Execute44/45
/// controls and their production-trigger consumers. Two allied live Houses
/// and one defeated House distinguish a NULL storm owner from an ally filter.
pub(crate) fn trigger_control_fixture(
    seed: i32,
    size: (i32, i32),
) -> (RuleSet, Simulation, Vec<InternedId>) {
    let rules = fixture_rules();
    let houses = [
        serde_json::json!([3, false]),
        serde_json::json!([3, false]),
        serde_json::json!([4, true]),
    ];
    let (sim, ids) = fixture_world(&rules, seed, 1000, size, &[], &houses, Some(0));
    (rules, sim, ids)
}

/// `0x006D2120` against native execution: the sampled pixel counts, and an
/// FNV-1a digest of every half SHP height's result, which the oracle found
/// equal under the control words `0x0E7F`, `0x027F` and `0x037F`.
#[test]
fn pixel_heights_match_native_rows() {
    let oracle = oracle();
    let rows = &oracle["storm_pixel_heights"];
    for sample in rows["heights"].as_array().unwrap() {
        assert_eq!(
            crate::util::lepton::native_pixel_height_leptons(int(&sample[0])),
            int(&sample[1]),
            "{sample}"
        );
    }
    let (first, last) = (int(&rows["domain"][0]), int(&rows["domain"][1]));
    let digest = (first..=last).fold(crate::util::fnv::FNV1A64_OFFSET_BASIS, |hash, pixels| {
        crate::util::fnv::fnv1a64_fold_bytes(
            hash,
            &crate::util::lepton::native_pixel_height_leptons(pixels).to_le_bytes(),
        )
    });
    assert_eq!(format!("{digest:#018x}"), rows["fnv1a64"].as_str().unwrap());
}

fn lighting_timing_rules(deferment: i32, duration: i32, rate: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n\
         LightningDeferment={deferment}\n\
         LightningStormDuration={duration}\n\
         LightningHitDelay=1000\n\
         LightningScatterDelay=1000\n\
         [AudioVisual]\n\
         AmbientChangeRate={rate}\n\
         AmbientChangeStep=.2\n"
    )))
    .expect("lighting timing rules should parse")
}

fn began(event: &SimSoundEvent) -> bool {
    matches!(event, SimSoundEvent::LightningStormBegan)
}

fn launched(event: &SimSoundEvent) -> bool {
    matches!(event, SimSoundEvent::SuperWeaponLaunched { .. })
}

fn launch(sim: &mut Simulation, rules: &RuleSet) -> InternedId {
    let owner = sim.interner.intern("Americans");
    let sw_type = charge_super(sim, owner, STORM);
    assert!(lightning_storm::launch(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.interner,
        &mut sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.power_states,
        &sim.super_weapons,
        &mut sim.lightning_storm,
        &sim.psychic_dominator,
        rules,
        owner,
        sw_type,
        (8, 9)
    ));
    owner
}

/// A storm through production frames: the countdown's last Process starts
/// it after that frame's ambient rung; it rages through `start + duration`,
/// the next Process marks its end and the one after, with no cloud present,
/// restores the ordinary profile, again after the rung. No cloud gathers on
/// these frames, so nothing draws.
#[test]
fn a_storm_starts_and_ends_after_the_frames_ambient_rung() {
    let rules = lighting_timing_rules(1, 2, ".0012");
    assert_eq!(rules.general.ambient_change_interval_frames, 1);
    let mut sim = Simulation::with_seed(0x420);
    let rng_before = sim.scenario_rng.state();
    launch(&mut sim, &rules);
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal,
        "a deferred launch selects nothing"
    );
    let globals = |sim: &Simulation| {
        let (active, time_to_end, ..) = sim.lightning_storm.globals_for_test();
        (active, time_to_end)
    };

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, false));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Ion
    );
    assert_eq!(sim.session.lighting().target_ambient(), 87);
    assert_eq!(
        sim.session.lighting().current_ambient(),
        100,
        "the frame's ambient rung ran before the start"
    );

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, false));
    assert_eq!(sim.session.lighting().current_ambient(), 87);
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, false), "start + duration still rages");
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (true, true));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Ion
    );

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(globals(&sim), (false, false));
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal
    );
    assert_eq!(sim.session.lighting().target_ambient(), 100);
    assert_eq!(
        sim.session.lighting().current_ambient(),
        87,
        "the end selects Normal after this frame's ambient rung"
    );

    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(sim.session.lighting().current_ambient(), 100);
    assert_eq!(sim.scenario_rng.state(), rng_before);
}

/// `LightningDeferment=0` skips Start's deferred branch, so the storm
/// starts inside `SuperClass::Launch`, before the case's EVA line
/// (`0x006CCD81`).
#[test]
fn a_zero_deferment_storm_starts_on_the_launch_frame() {
    let rules = lighting_timing_rules(0, 2, ".2");
    let mut sim = Simulation::with_seed(0x423);
    launch(&mut sim, &rules);
    let position = |wanted: fn(&SimSoundEvent) -> bool| sim.sound_events.iter().position(&wanted);
    assert!(position(began).unwrap() < position(launched).unwrap());
}

/// LWH is declared only by `[Warheads]`; no object or ordinary weapon
/// points to it, as retail's IonWH.
fn registry_only_warhead_rules() -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=DUMMY\n\n\
         [VehicleTypes]\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=GAPOWR\n\n\
         [Animations]\n0=WCLBOLT1\n1=WCLBOLT2\n2=WCLBOLT3\n\n\
         [Warheads]\n0=LWH\n\n\
         [DUMMY]\nStrength=100\nArmor=none\nSpeed=4\n\n\
         [GAPOWR]\nStrength=200\nArmor=wood\n\n\
         [General]\nLightningDamage=100\nLightningWarhead=LWH\n\
         WeatherConBoltExplosion=EXPLOSION\nWeatherConBolts=WCLBOLT1,WCLBOLT2,WCLBOLT3\n\n\
         [LWH]\nCellSpread=1\nPercentAtMax=1\nAnimList=EXPLOSION\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("lightning test rules should parse");
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[EXPLOSION]\nRate=900\n[WCLBOLT1]\nLayer=ground\n[WCLBOLT2]\nLayer=ground\n\
         [WCLBOLT3]\nLayer=ground\n",
    ));
    for name in ["EXPLOSION", "WCLBOLT1", "WCLBOLT2", "WCLBOLT3"] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.replace_art_registry_for_test(art);
    rules
}

/// A strike on cell `(x, y)` of a storm the Americans' raging there.
fn strike(
    sim: &mut Simulation,
    rules: &RuleSet,
    (x, y): (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
) {
    let owner = sim.interner.intern("Americans");
    sim.lightning_storm = LightningStorm::raging_for_test(owner, (x as i16, y as i16));
    let _ = lightning_storm::ground_strike(
        sim,
        rules,
        0,
        registry,
        [i32::from(x) * 256 + 128, i32::from(y) * 256 + 128, 0],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

/// The production `[General]` reader and ordinary strike must use the named
/// bolt type, rather than the stock `WCLBOLT1..3` list.
#[test]
fn renamed_general_weather_bolt_reaches_ground_strike() {
    let ini = IniFile::from_str(
        "[Animations]\n0=CUSTOMBOLT\n\
         [General]\nWeatherConBolts=CUSTOMBOLT\nLightningWarhead=LWH\n\
         [Warheads]\n0=LWH\n[LWH]\nCellSpread=0\n",
    );
    let mut rules = RuleSet::from_ini(&ini).expect("renamed bolt rules");
    let mut art = ArtRegistry::from_ini(&IniFile::from_str("[CUSTOMBOLT]\nLayer=ground\n"));
    art.bind_anim_frame_count_for_test("CUSTOMBOLT", 10);
    rules.replace_art_registry_for_test(art);
    assert_eq!(rules.general.weather_con_bolts, ["CUSTOMBOLT"]);

    let mut sim = Simulation::with_seed(1);
    strike(&mut sim, &rules, (5, 5), None);
    let custom = sim.interner.intern("CUSTOMBOLT");
    assert!(
        sim.anims().any(|(_, anim)| anim.type_id() == custom),
        "the production strike must construct the renamed bolt"
    );
}

/// A wall the strike destroys publishes its navigation and radar changes
/// inline.
#[test]
fn a_strike_destroying_a_wall_publishes_navigation_and_radar_inline() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=IonWH\n\
         [OverlayTypes]\n0=TESTWALL\n\
         [General]\nLightningDamage=100\nLightningWarhead=IonWH\n\
         [IonWH]\nCellSpread=0\nWall=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [TESTWALL]\nWall=yes\nArmor=concrete\nStrength=1\n",
    );
    let art = IniFile::from_str("[TESTWALL]\nDamageLevels=2\n");
    let rules = RuleSet::from_ini(&ini).expect("lightning wall rules");
    let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let wall_id = registry.id_for_name("TESTWALL").expect("test wall id");

    let mut terrain = test_grid(12, 12, crate::map::resolved_terrain::test_flat_cell);
    let mut overlays = OverlayGrid::new(12, 12);
    overlays.place_overlay(5, 5, wall_id, 0);
    assert!(crate::sim::overlay_grid::recalc_overlay_passability(
        &mut overlays,
        &mut terrain,
        &registry,
        5,
        5,
    ));
    let _ = overlays.take_dirty_cells();

    let mut sim = Simulation::with_seed(1);
    sim.map.overlay_grid = Some(overlays);
    sim.map.resolved_terrain = Some(terrain);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert!(!sim.path_grid().unwrap().is_walkable(5, 5));
    let ground_zone = |sim: &Simulation| {
        sim.map
            .zone_grid
            .as_ref()
            .and_then(|zones| zones.map_for(crate::rules::locomotor_type::MovementZone::Normal))
            .expect("normal zone map")
            .zone_at(5, 5, MovementLayer::Ground)
    };
    assert_eq!(
        ground_zone(&sim),
        crate::sim::pathfinding::test_support::ZONE_INVALID
    );

    strike(&mut sim, &rules, (5, 5), Some(&registry));

    assert_eq!(
        sim.map.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_id,
        None
    );
    assert!(sim.path_grid().unwrap().is_walkable(5, 5));
    assert_ne!(
        ground_zone(&sim),
        crate::sim::pathfinding::test_support::ZONE_INVALID
    );
    assert_eq!(
        sim.dirty_cells.radar(),
        vec![
            (5, 5),
            (5, 3),
            (6, 4),
            (4, 4),
            (5, 4),
            (4, 6),
            (3, 5),
            (4, 5),
            (6, 6),
            (5, 7),
            (5, 6),
            (7, 5),
            (6, 5),
        ]
    );
    assert_eq!(sim.dirty_cells.radar_generation(), 13);
    assert_eq!(
        sim.dirty_cells.tactical_for_test(),
        vec![
            (5, 5),
            (5, 3),
            (6, 4),
            (5, 5),
            (4, 4),
            (5, 4),
            (4, 4),
            (5, 5),
            (4, 6),
            (3, 5),
            (4, 5),
            (5, 5),
            (6, 6),
            (5, 7),
            (4, 6),
            (5, 6),
            (6, 4),
            (7, 5),
            (6, 6),
            (5, 5),
            (6, 5),
        ]
    );
}

/// The strike damages a building in the cell and its damage state follows.
#[test]
fn a_strike_damages_a_building() {
    let rules = registry_only_warhead_rules();
    let mut sim = Simulation::with_seed(1);
    let mut building = GameEntity::test_default_of_category(
        10,
        "GAPOWR",
        "Soviet",
        5,
        5,
        EntityCategory::Structure,
    );
    building.set_owner_for_test(sim.interner.intern("Soviet"));
    building.set_type_ref_for_test(sim.interner.intern("GAPOWR"));
    sim.substrate.entities.insert(building);
    let (_, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(10).unwrap();
    *hot.health_mut() = Health::new(150);
    let status = hot.status_mut();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);

    strike(&mut sim, &rules, (5, 5), None);

    let (building, core) = sim
        .substrate
        .entities
        .get_with_core(10)
        .expect("building remains");
    assert_eq!(core.health().current(), 50);
    assert!(matches!(
        core.health().compare_ratio(
            sim.interner
                .object_type(building.type_ref(), &rules)
                .unwrap()
                .strength,
            rules.general.condition_yellow,
        ),
        crate::util::native_x87::MaskedX87Ordering::Less
            | crate::util::native_x87::MaskedX87Ordering::Equal
    ));
}

/// Retail rules with the storm's SHP frame counts bound (`WCCLOUD1..3`,
/// `WCLBOLT1..3`, `EXPLOLB`) and `WCLBOLT1.SHP`'s height (108x370), which
/// sets the clouds' height.
pub(crate) fn retail_rules() -> Option<RuleSet> {
    let mut rules = retail_rules_binding(&[
        ("WCCLOUD1", 59),
        ("WCCLOUD2", 60),
        ("WCCLOUD3", 60),
        ("WCLBOLT1", 3),
        ("WCLBOLT2", 3),
        ("WCLBOLT3", 3),
        ("EXPLOLB", 31),
    ])?;
    rules.bind_anim_shp_height_for_test("WCLBOLT1", 370);
    Some(rules)
}

/// SW_LightningStorm::Initialize (10072C50) and LoadFromINI (10072CF0) over
/// two layers: the defaults, the keys, the Find-only anim lists (an unknown
/// name is skipped, `<default>` returns to the `[General]` list), the
/// handler's Flags and messages, and BuildingTypeExt `LightningRod.Modifier`
/// beside TechnoType `LightningRod=`.
#[test]
fn ares_storm_reads_its_handler_keys_over_layers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::superweapon_targeting::HouseMask;
    use crate::rules::superweapon_type::AresSuperWeaponMessage as M;
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=CLOUD\n1=BOLT\n2=BANG\n[CLOUD]\nRate=1\n[BOLT]\nRate=1\n[BANG]\nRate=1\n\
         [BuildingTypes]\n0=ROD\n[ROD]\nLightningRod=yes\nLightningRod.Modifier=0.5\n\
         [SuperWeaponTypes]\n0=Storm\n1=Plain\n\
         [Storm]\nType=LightningStorm\nAction=Nuke\nLightning.Duration=90\n\
         Lightning.HitDelay=4\nLightning.ScatterCount=3\nLightning.CloudHeight=600\n\
         Lightning.DebrisMax=6\nLightning.PrintText=no\nLightning.IgnoreLightningRod=yes\n\
         Lightning.BoltExplosion=BANG\nLightning.RadarOutageAffects=all\n\
         Lightning.Clouds=CLOUD,NOSUCH\nLightning.Bolts=BOLT\n\
         [Plain]\nType=LightningStorm\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[Storm]\nLightning.Bolts=<default>\nLightning.BoltExplosion=none\n\
             Lightning.Separation=0\n",
        ),
    );
    let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(rules.object("NOSUCH").is_none(), "Find never allocates");
    let storm = rules.super_weapon("Storm").unwrap();
    assert_eq!(
        (
            storm.action.as_deref(),
            storm.pre_click,
            storm.post_click,
            storm.pre_dependent
        ),
        (Some("LightningStorm"), false, false, -1)
    );
    let messages = storm.ares_messages();
    assert_eq!(
        [M::Launch, M::Activate, M::Abort].map(|message| messages.label(message)),
        [
            "TXT_LIGHTNING_STORM_APPROACHING",
            "TXT_LIGHTNING_STORM",
            "Msg:LightningStormActive"
        ]
    );
    let read = rules
        .super_weapon_metadata("Storm")
        .unwrap()
        .launch()
        .lightning()
        .clone();
    assert_eq!(
        (
            read.duration,
            read.hit_delay,
            read.scatter_count,
            read.cloud_height,
            read.separation,
            read.print_text,
            read.ignore_lightning_rod,
        ),
        (Some(90), Some(4), 3, 600, Some(0), Some(false), true)
    );
    assert_eq!(
        (read.debris_min, read.debris_max, read.radar_outage_affects),
        (2, 6, HouseMask::ALL)
    );
    assert_eq!(read.bolt_explosion, Some(None), "an explicit none");
    assert_eq!(read.clouds, Some(vec!["CLOUD".to_owned()]));
    assert_eq!(read.bolts, None, "<default> unsets the list");
    let plain = rules
        .super_weapon_metadata("Plain")
        .unwrap()
        .launch()
        .lightning()
        .clone();
    assert_eq!(
        (
            plain.scatter_count,
            plain.cloud_height,
            plain.debris_min,
            plain.debris_max,
            plain.radar_outage_affects,
            plain.clouds,
        ),
        (1, -1, 2, 4, HouseMask::ENEMIES, None),
        "Initialize's values"
    );
    let rod = rules.object("ROD").unwrap().building_type_ext();
    assert_eq!(
        (rod.lightning_rod, rod.lightning_rod_modifier.bits()),
        (true, 0.5_f64.to_bits())
    );
}

/// A world for VERA's `LightningStormMaxConcurrent=` set to `cap`: storms
/// that start at once and rage the fixture's 180 frames, a cloud over the
/// cell every frame and no scatter, and two allied live houses.
fn concurrency_world(cap: i32) -> (RuleSet, Simulation, Vec<InternedId>) {
    let rules = fixture_rules_with_general(
        &format!(
            "LightningStormMaxConcurrent={cap}\nLightningDeferment=0\n\
             LightningHitDelay=1\nLightningScatterDelay=1000\n"
        ),
        "[SuperWeaponTypes]\n0=LightningStormSpecial\n\
         [LightningStormSpecial]\nType=LightningStorm\n",
    );
    let houses = [serde_json::json!([3, false]), serde_json::json!([3, false])];
    let (sim, ids) = fixture_world(&rules, 7, 1000, (60, 60), &[], &houses, Some(0));
    (rules, sim, ids)
}

/// Launches `house`'s charged storm at `cell` through Fire_SW.
fn fire_storm(sim: &mut Simulation, rules: &RuleSet, house: InternedId, cell: (u16, u16)) -> bool {
    let sw_type = charge_super(sim, house, STORM);
    sim.fire_super_weapon(
        rules,
        house,
        sw_type,
        cell,
        None,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    )
}

fn process_frame(sim: &mut Simulation, rules: &RuleSet, frame: u32) {
    sim.session.set_binary_frame_for_test(frame);
    let _ = lightning_storm::process(
        sim,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
}

/// With `LightningStormMaxConcurrent=2` two launches start two storms, each
/// gathering its cloud over its own cell; a third is refused with the retail
/// cue and changes nothing.
#[test]
fn lightning_storm_max_concurrent_runs_two_storms() {
    let (rules, mut sim, ids) = concurrency_world(2);
    assert!(fire_storm(&mut sim, &rules, ids[0], (10, 10)));
    assert!(fire_storm(&mut sim, &rules, ids[1], (30, 30)));
    let before = sim.lightning_storm.clone();
    let _ = sim.take_sound_events_for_test();
    assert!(!fire_storm(&mut sim, &rules, ids[0], (50, 50)));
    assert_eq!(sim.lightning_storm, before, "over the cap nothing changes");
    assert!(
        sim.take_sound_events_for_test()
            .iter()
            .any(|event| matches!(
                event,
                SimSoundEvent::LightningStormRefused { owner } if *owner == ids[0]
            ))
    );

    process_frame(&mut sim, &rules, 1001);
    let cloud_cells = |storm: &LightningStorm| -> Vec<(i16, i16)> {
        storm
            .clouds_for_test()
            .0
            .iter()
            .filter_map(|&anim| {
                let at = crate::sim::anim_class::anim_world_coords(
                    sim.substrate.anims.get(anim)?,
                    &sim.substrate.entities,
                    sim.map.resolved_terrain.as_ref(),
                );
                Some(((at.x / 256) as i16, (at.y / 256) as i16))
            })
            .collect()
    };
    let more = sim.lightning_storm.more_for_test();
    assert_eq!(more.len(), 1);
    assert_eq!(more[0].globals_for_test().6, Some(ids[1]));
    assert_eq!(cloud_cells(&sim.lightning_storm), [(10, 10)]);
    assert_eq!(cloud_cells(&more[0]), [(30, 30)]);
}

/// Each storm ends on its own once its duration has passed and no cloud
/// remains; the finished extra instance is dropped and the freed capacity
/// starts the next storm on the retail globals.
#[test]
fn lightning_storm_instances_end_on_their_own() {
    let (rules, mut sim, ids) = concurrency_world(2);
    assert!(fire_storm(&mut sim, &rules, ids[0], (10, 10)));
    assert!(fire_storm(&mut sim, &rules, ids[1], (30, 30)));

    process_frame(&mut sim, &rules, 1181);
    assert!(sim.lightning_storm.globals_for_test().1, "the first's end");
    assert!(sim.lightning_storm.more_for_test()[0].globals_for_test().1);
    assert_eq!(sim.lightning_storm.count_occupied(), 2);

    process_frame(&mut sim, &rules, 1182);
    assert!(!lightning_storm::raging(&sim.lightning_storm));
    assert!(sim.lightning_storm.more_for_test().is_empty());

    assert!(fire_storm(&mut sim, &rules, ids[0], (50, 50)));
    assert_eq!(sim.lightning_storm.globals_for_test().5, (50, 50));
    assert!(sim.lightning_storm.more_for_test().is_empty());
}

/// `LightningStormMaxConcurrent=` through the production reader: absent it
/// is 1, the retail game, and a value is clamped to `1..=20`.
#[test]
fn lightning_storm_max_concurrent_reads_and_clamps() {
    assert_eq!(fixture_rules().general.lightning_storm_max_concurrent, 1);
    for (raw, expected) in [("0", 1), ("20", 20), ("21", 20)] {
        let rules = fixture_rules_with_general(&format!("LightningStormMaxConcurrent={raw}\n"), "");
        assert_eq!(
            rules.general.lightning_storm_max_concurrent, expected,
            "{raw}"
        );
    }
}
