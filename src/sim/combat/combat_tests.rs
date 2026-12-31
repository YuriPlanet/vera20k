//! Tests for the combat system — weapon firing, damage, and entity death.
//!
//! Extracted from combat.rs to keep it under the 400-line limit.

use std::collections::BTreeMap;

use super::*;

/// Fixture input for an ordinary weapon-backed constructor plus SetWeapon.
/// Production callers provide these independent fields at their native sites.
pub(crate) fn payload_from_weapon(
    damage: i32,
    warhead: crate::sim::intern::InternedId,
    weapon: crate::sim::intern::InternedId,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
) -> crate::sim::projectile::ProjectilePayload {
    let kind = rules.weapon(interner.resolve(weapon));
    let projectile = kind
        .and_then(|kind| kind.projectile.as_deref())
        .map(|id| interner.intern(id));
    crate::sim::projectile::ProjectilePayload::new(
        damage,
        warhead,
        projectile,
        kind.is_some_and(|kind| kind.bright),
    )
    .with_installed_weapon(kind.map(|_| weapon))
}
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{InternedId, test_intern, test_interner};
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerState;
use crate::sim::projectile::ProjectileDetonationReason;
use crate::sim::rng::SimRng;
use crate::sim::vision::FogState;
use crate::util::save_codec;

#[path = "building_damage_sound_tests.rs"]
mod building_damage_sound_tests;
#[path = "infantry_fire_facing_tests.rs"]
mod infantry_fire_facing_tests;
#[path = "voice_feedback_tests.rs"]
mod voice_feedback_tests;

/// Establish the supplied fixture's Cell lists through shared Mark, in
/// ascending fixture ID order. Acquisition no longer synthesizes these lists.
fn mark_fixture_entities(store: &mut EntityStore) -> OccupancyGrid {
    let mut sim = crate::sim::world::Simulation::new();
    sim.interner = test_interner();
    sim.substrate.entities = std::mem::take(store);
    let ids: Vec<_> = sim
        .substrate
        .entities
        .values()
        .map(GameEntity::stable_id)
        .collect();
    for id in ids {
        sim.add_entity_occupancy(id);
    }
    *store = sim.substrate.entities;
    sim.substrate.occupancy
}

/// Build a minimal RuleSet for combat testing.
fn test_rules() -> RuleSet {
    let ini_str: &str = "\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n\n\
[E1]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=M60\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
[GAPOWR]\nStrength=750\nArmor=wood\n\n\
[M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
[105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
[SA]\nTiberium=yes\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n\n\
[AP]\nTiberium=yes\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n";
    let ini: IniFile = IniFile::from_str(ini_str);
    RuleSet::from_ini(&ini).expect("test rules should parse")
}

mod announcements_tests;
mod damage_commit_tests;
mod damage_response_tests;
mod death_effects_tests;
mod fire_path_tests;
mod neutral_retaliation_tests;
mod overlays_tests;
mod projectiles_tests;
mod radiation_tests;
mod rank_and_multipliers_tests;
mod retaliation_tests;
mod shrapnel_tests;

fn infantry_fire_frame_rules() -> RuleSet {
    infantry_fire_frame_rules_with("")
}

/// [`infantry_fire_frame_rules`] with `patch` loaded over its rules INI.
fn infantry_fire_frame_rules_with(patch: &str) -> RuleSet {
    let mut rules_ini: IniFile = IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n1=E2\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[E1]\nStrength=125\nArmor=flak\nSpeed=4\nImage=GI\nPrimary=M60\nSecondary=Para\nDeployFire=yes\n\n\
[E2]\nStrength=125\nArmor=flak\nSpeed=4\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
[M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nReport=GIAttack\nOccupantAnim=UCFLASH\n\n\
[Para]\nDamage=40\nROF=15\nRange=5\nWarhead=AP\nReport=GIAttackDeployed\nOccupantAnim=UCFLASH\n\n\
[SA]\nVerses=100%,100%,100%,90%,70%,0%,100%,25%,25%,0%,0%\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    );
    rules_ini.merge(&IniFile::from_str(patch));
    // Supplied reader-built records make native action admission explicit.
    // SecondaryFire/SecondaryProne are authored controls, not stock GI ART.
    let art_ini = IniFile::from_str(
        "[GI]\nSequence=GISequence\nCrawls=yes\nFireUp=2\nFireProne=3\nSecondaryFire=4\nSecondaryProne=5\n\
         [GISequence]\nReady=0,1,1\nGuard=0,1,1\nProne=86,1,6\nWalk=8,6,6\nFireUp=164,6,6\n\
         FireProne=212,6,6\nDie1=56,15,0\nDeployed=292,1,0\nDeployedFire=292,6,0\n\
         SecondaryFire=164,6,6\nSecondaryProne=212,6,6\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
        .expect("infantry rules should parse");
    let art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    rules.install_art_data(art);
    rules
}

/// Point every fixture attacker at its own target.
///
/// `GameEntity::test_default` spawns facing north (0) with no turret, and the
/// fixture rules author no `Turret=`, so every fixture attacker is a TURRETLESS
/// vehicle. Under the native body gate — `UnitClass::GetFireError @ 0x00740FD0`
/// step 17, which compares the HULL `+0x388` when `Turret=` is unset — such a
/// unit spends its first ticks turning through `Fire_At_Target @ 0x00736DF0`
/// case 2 instead of shooting. Tests whose subject is damage, RNG consumption or
/// resolution ordering pre-align here so they still observe the shot on the
/// single tick they run; the turn-to-fire behaviour itself is covered by
/// `combat_turret_facing_tests`.
fn align_attackers_to_targets(store: &mut EntityStore) {
    for id in store.keys_sorted() {
        let desired = {
            let Some((slot, entity)) = store.get_in_hot_slot(id) else {
                continue;
            };
            let Some(attack) = store.attack_target_at(slot).target() else {
                continue;
            };
            // Author this phase fixture's guaranteed Techno/Cell aim through
            //the existing pure coordinate and facing kernels. This helper
            //does not stand in for the production Object target resolver.
            let coords = match attack {
                TargetKind::Entity(target) => store
                    .get(target)
                    .map(crate::sim::combat::attack_target::target_coords),
                TargetKind::Cell(rx, ry) => Some(cell_center_coords(rx, ry)),
            };
            let Some((rx, ry, sub_x, sub_y)) = coords else {
                continue;
            };
            crate::sim::movement::turret::facing_toward_lepton(
                entity.position.rx(),
                entity.position.ry(),
                entity.position.sub_x(),
                entity.position.sub_y(),
                rx,
                ry,
                sub_x,
                sub_y,
            )
        };
        if let Some((entity, body_facing)) = store.get_mut_with_body_facing(id) {
            body_facing.snap(desired & 0xFF00, 0);
            if let Some(ref mut barrel) = entity.barrel_facing {
                barrel.snap(desired, 0);
            }
        }
    }
}

/// Test-only pair of a [`GameEntity`] and its [`HotRow`] so fixtures can
/// configure both cold entity fields (via [`std::ops::DerefMut`]) and hot SoA
/// columns (`health`, `mission`) before calling [`insert_live`] or [`insert_marked`].
pub(super) struct TestEntity {
    pub(super) entity: GameEntity,
    pub(super) hot: crate::sim::entity_store::HotRow,
}

impl TestEntity {
    pub(super) fn into_pair(self) -> (GameEntity, crate::sim::entity_store::HotRow) {
        (self.entity, self.hot)
    }
}

impl std::ops::Deref for TestEntity {
    type Target = GameEntity;

    fn deref(&self) -> &GameEntity {
        &self.entity
    }
}

impl std::ops::DerefMut for TestEntity {
    fn deref_mut(&mut self) -> &mut GameEntity {
        &mut self.entity
    }
}

impl From<GameEntity> for TestEntity {
    fn from(entity: GameEntity) -> Self {
        Self {
            entity,
            hot: crate::sim::entity_store::HotRow::constructed(0, 100),
        }
    }
}

fn insert_live(store: &mut EntityStore, entity: impl Into<TestEntity>) -> u64 {
    let pair = entity.into();
    let id = store.insert_pair((pair.entity, pair.hot));
    store
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    id
}

fn insert_live_with_passenger_role(
    store: &mut EntityStore,
    entity: impl Into<TestEntity>,
    role: crate::sim::passenger_state::PassengerRole,
) -> u64 {
    let pair = entity.into();
    let id = store.insert_with_hot_and_passenger_role_for_test(pair.entity, pair.hot, role);
    store
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    id
}

fn insert_marked(store: &mut EntityStore, entity: impl Into<TestEntity>) -> u64 {
    let id = insert_live(store, entity);
    store
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    id
}

fn insert_marked_with_passenger_role(
    store: &mut EntityStore,
    entity: impl Into<TestEntity>,
    role: crate::sim::passenger_state::PassengerRole,
) -> u64 {
    let id = insert_live_with_passenger_role(store, entity, role);
    store
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    id
}

fn make_entity(id: u64, type_ref: &str, rx: u16, ry: u16, hp: i32) -> TestEntity {
    TestEntity {
        entity: GameEntity::test_default(id, type_ref, "Test", rx, ry),
        hot: crate::sim::entity_store::HotRow::constructed(0, hp),
    }
}

fn make_entity_owned(
    id: u64,
    type_ref: &str,
    rx: u16,
    ry: u16,
    hp: i32,
    owner: &str,
) -> TestEntity {
    TestEntity {
        entity: GameEntity::test_default(id, type_ref, owner, rx, ry),
        hot: crate::sim::entity_store::HotRow::constructed(0, hp),
    }
}

/// [`make_entity`] carrying `owner` and `type_ref` from the test's own
/// interner, to be inserted via [`insert_marked`].
fn marked_entity(
    id: u64,
    type_name: &str,
    rx: u16,
    ry: u16,
    hp: i32,
    owner: InternedId,
    type_ref: InternedId,
) -> TestEntity {
    let mut entity = make_entity(id, type_name, rx, ry, hp);
    entity.set_owner_for_test(owner);
    entity.set_type_ref_for_test(type_ref);
    entity
}

/// One [`tick_combat`] pass at `current_tick` on empty cell lists: a 100 ms
/// tick in binary frame 0.
fn tick(
    store: &mut EntityStore,
    rules: &RuleSet,
    interner: &mut StringInterner,
    current_tick: u64,
    scenario_rng: &mut SimRng,
) -> CombatTickResult {
    tick_combat(
        store,
        &mut OccupancyGrid::new(),
        rules,
        interner,
        current_tick,
        100,
        0,
        scenario_rng,
    )
}

/// [`tick`] at tick 0 over the given map layers, in the given live object
/// order.
fn tick_with_map(
    store: &mut EntityStore,
    rules: &RuleSet,
    interner: &mut StringInterner,
    overlays: Option<&mut OverlayGrid>,
    registry: Option<&OverlayTypeRegistry>,
    terrain: Option<&mut crate::map::resolved_terrain::ResolvedTerrainGrid>,
    live_order: &[u64],
    scenario_rng: &mut SimRng,
) -> CombatTickResult {
    tick_combat_with_fog(
        store,
        &mut OccupancyGrid::new(),
        rules,
        interner,
        None,
        &BTreeMap::new(),
        None,
        overlays,
        registry,
        terrain,
        0,
        100,
        0,
        live_order,
        None,
        scenario_rng,
    )
}

/// One [`tick_combat_with_fog_and_main_rng`] pass in binary `frame` (also its
/// tick) that lands `detonations`, with rule handles resolved as sim init
/// does and no fog, power, sound, map layers, House order or hooks.
fn tick_detonations(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    rules: &RuleSet,
    interner: &mut StringInterner,
    houses: &mut crate::sim::houses::Houses,
    alliances: &HouseAllianceMap,
    frame: u32,
    live_order: &[u64],
    detonations: &[ProjectileDetonation],
    scenario_rng: &mut SimRng,
    main_rng: &mut SimRng,
) -> CombatTickResult {
    let handles = crate::sim::type_handle_table::ResolvedRuleHandles::resolve(rules, interner);
    tick_combat_with_fog_and_main_rng(
        entities,
        occupancy,
        rules,
        interner,
        Some(handles),
        None,
        &BTreeMap::new(),
        houses,
        alliances,
        None,
        None,
        None,
        None,
        u64::from(frame),
        100,
        frame,
        live_order,
        detonations,
        None,
        scenario_rng,
        main_rng,
        None,
    )
}

/// [`emit_projectile_detonations`] of `detonations` on empty cell lists, with
/// rule handles resolved as sim init does and no map layers or alliances:
/// what they emitted.
fn emit_detonations(
    detonations: &[ProjectileDetonation],
    entities: &mut EntityStore,
    rules: &RuleSet,
    interner: &mut StringInterner,
    scenario_no_damage: bool,
    scenario_rng: &mut SimRng,
    mut hooks: Option<&mut FixtureTrace>,
) -> CombatEmit {
    let handles = crate::sim::type_handle_table::ResolvedRuleHandles::resolve(rules, interner);
    let mut emitted = CombatEmit::default();
    emit_projectile_detonations(
        detonations,
        entities,
        &OccupancyGrid::new(),
        rules,
        interner,
        Some(handles),
        None,
        None,
        None,
        None,
        None,
        None,
        scenario_no_damage,
        &HouseAllianceMap::new(),
        scenario_rng,
        &mut hooks,
        &mut emitted,
    );
    emitted
}

/// [`commit_damage_events`] on empty cell lists with no map layers, sound or
/// alliances, from Main seed 5 and Scenario seed 7.
fn commit_hits(
    events: &[EntityDamageEvent],
    entities: &mut EntityStore,
    rules: &RuleSet,
    interner: &mut StringInterner,
    houses: &mut crate::sim::houses::Houses,
    current_tick: u64,
    mut hooks: Option<&mut FixtureTrace>,
) {
    let _ = commit_damage_events(
        events,
        entities,
        &mut OccupancyGrid::new(),
        rules,
        interner,
        houses,
        &HouseAllianceMap::new(),
        &mut SimRng::new(5),
        &mut SimRng::new(7),
        &mut Vec::new(),
        None,
        None,
        None,
        current_tick,
        &mut hooks,
        &mut None,
    );
}

/// Put `mission` on `current` with `suspended` behind it; its queue, handler
/// state and dispatch timer at rest.
fn set_mission(
    mission: &mut crate::sim::mission::MissionCom,
    current: MissionType,
    suspended: MissionId,
) {
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(current),
        suspended,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
}

/// Computer houses with no country or credits at tech level 10, each on the
/// side its position in `owners` gives.
fn computer_houses(owners: &[InternedId]) -> crate::sim::houses::Houses {
    let mut houses = crate::sim::houses::Houses::default();
    register_computer_houses(&mut houses, owners);
    houses
}

/// Register [`computer_houses`] in `owners` order.
fn register_computer_houses(houses: &mut crate::sim::houses::Houses, owners: &[InternedId]) {
    for (side, &owner) in owners.iter().enumerate() {
        houses.register(HouseState::new(owner, side as u8, None, false, 0, 10));
    }
}

fn make_infantry_entity(id: u64, type_ref: &str, rx: u16, ry: u16, hp: i32) -> TestEntity {
    let mut e = make_entity(id, type_ref, rx, ry, hp);
    e.set_category_for_test(EntityCategory::Infantry);
    e.mission_leaf =
        crate::sim::mission::leaf::MissionLeafState::for_entity_category(EntityCategory::Infantry);
    e.set_is_voxel_for_test(false);
    e.infantry = Some(crate::sim::infantry::InfantryRuntime::new());
    e
}

fn make_structure_entity(
    id: u64,
    type_ref: &str,
    rx: u16,
    ry: u16,
    current: i32,
    _max: i32,
) -> TestEntity {
    let mut entity = make_entity(id, type_ref, rx, ry, current);
    entity.set_category_for_test(EntityCategory::Structure);
    entity.set_is_voxel_for_test(false);
    entity
}

/// `damage_events` holds each killing call's record; an infantryman's death
/// arm reads its warhead's InfDeath.
fn run_combat_death_handoff(
    entities: &mut EntityStore,
    rules: &RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
    dead_entities: &[u64],
    damage_events: &[EntityDamageEvent],
) -> DeathEffects {
    let mut occupancy = OccupancyGrid::new();
    let mut houses = crate::sim::houses::Houses::default();
    let mut main_rng = SimRng::new(0);
    let mut scenario_rng = SimRng::new(0);
    let mut handled_deaths = Vec::new();
    let handles = crate::sim::type_handle_table::ResolvedRuleHandles::resolve(rules, interner);
    handle_entity_deaths(
        entities,
        &mut occupancy,
        rules,
        interner,
        Some(handles),
        &mut houses,
        &HouseAllianceMap::new(),
        &mut main_rng,
        &mut scenario_rng,
        &mut handled_deaths,
        dead_entities,
        damage_events,
        None,
        None,
        None,
        &mut None,
        false,
        0,
        &mut None,
        &mut None,
    )
}

/// A receiver-only visit does not advance the AI's absolute Stage clock.
fn set_infantry_stage(store: &mut EntityStore, id: u64, stage: i32) {
    store.set_native_stage_value(id, stage);
}

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::overlay_grid::{OverlayGrid, WallPointerTarget};
use crate::sim::world::Simulation;

/// The app loader publishes the canonical AnimType read receipt through this
/// owner before combat. These phase fixtures supply no ART/SHP, so registered
/// AnimList types retain real constructor-only End0 state; they still create
/// AnimClass objects. Do not fabricate spawn observations or loaded frames.
fn initialize_fixture_anim_types(rules: &mut RuleSet) {
    rules.install_art_data(crate::rules::art_data::ArtRegistry::empty());
}

#[cfg(not(feature = "phobos"))]
fn constructed_anim_coord(
    anim: &super::receiver_fixture::ConstructedAnimObservation,
) -> (u16, u16, SimFixed, SimFixed) {
    let p = anim.world_coord;
    (
        p.x.div_euclid(256) as u16,
        p.y.div_euclid(256) as u16,
        SimFixed::from_num(p.x.rem_euclid(256)),
        SimFixed::from_num(p.y.rem_euclid(256)),
    )
}

fn flat_level_zero_terrain(
    width: u16,
    height: u16,
) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(width, height, |rx, ry| {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            filled_clear: true,
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_clear_cell(rx, ry)
        }
    })
}

/// NPatch #2968 (NPExt bug-fix changelog item 65): damage landing exactly on
/// `strength >> 1` classifies as the yellow crossing, so the global
/// `[AudioVisual] BuildingDamageSound` plays. Native Object5F5390 answers
/// Damaged for the exact boundary (`post < yellow`) and Building442230's
/// result table never reaches the cue.
#[test]
fn npatch_building_hit_landing_exactly_on_yellow_plays_the_damage_cue() {
    let ini = IniFile::from_str(
        "\
[General]\nFlightLevel=500\n\n\
[AudioVisual]\nBuildingDamageSound=BuildingDamaged\nConditionRed=25%\n\n\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n\n\
[E1]\nStrength=100\nArmor=none\n\n\
[MTNK]\nStrength=300\nArmor=none\nSpeed=6\nPrimary=Plain\n\n\
[GAPOWR]\nStrength=100\nArmor=none\n\n\
[Plain]\nDamage=10\nROF=20\nRange=6\nWarhead=PlainWH\n\n\
[PlainWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut rules = RuleSet::from_ini(&ini).expect("building damage-sound rules parse");
    rules.bind_type_sound_references(
        &ini,
        &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=BuildingDamaged\n",
        )),
    );
    rules.set_npatch_for_test(true);
    // Authored receiver inputs exercise the integration; these values are not
    // claimed as executed native receiver goldens.
    let coordinate = crate::sim::components::DriveCoord {
        x: 1057,
        y: 1859,
        z: 42,
    };
    let cues = |sounds: &[SimSoundEvent]| -> Vec<crate::sim::components::DriveCoord> {
        sounds
            .iter()
            .filter_map(|sound| match sound {
                SimSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags: 0,
                } if sound_id.name_in(&rules) == "BuildingDamaged" => Some(*coordinate),
                _ => None,
            })
            .collect()
    };
    let hit = |damage: i32| -> (Vec<SimSoundEvent>, i32) {
        let mut entities = EntityStore::new();
        let attacker = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        insert_live(&mut entities, attacker);
        entities
            .status_mut_for_test(1)
            .unwrap()
            .set_in_playfield_for_test(true);
        let mut victim = GameEntity::test_default(2, "GAPOWR", "Soviet", 4, 7);
        victim.set_category_for_test(EntityCategory::Structure);
        victim.position.put_location(coordinate);
        insert_live(&mut entities, victim);
        entities
            .status_mut_for_test(2)
            .unwrap()
            .set_in_playfield_for_test(true);

        let mut interner = test_interner();
        let allies = interner.intern("Americans");
        let soviet = interner.intern("Soviet");
        let warhead_ref = interner.intern("PlainWH");

        let mut houses = computer_houses(&[soviet, allies]);
        let mut occupancy = OccupancyGrid::new();
        let mut main_rng = SimRng::new(11);
        let mut scenario_rng = SimRng::new(13);
        let mut handled_deaths = Vec::new();
        let mut hooks = None;
        let mut collected: Vec<SimSoundEvent> = Vec::new();
        let mut sound_sink: Option<&mut Vec<SimSoundEvent>> = Some(&mut collected);

        let records = [EntityDamageEvent::direct_receiver(
            2,
            damage,
            0,
            1,
            Some(allies),
            warhead_ref,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        )];
        let _ = commit_damage_events(
            &records,
            &mut entities,
            &mut occupancy,
            &rules,
            &mut interner,
            &mut houses,
            &HouseAllianceMap::new(),
            &mut main_rng,
            &mut scenario_rng,
            &mut handled_deaths,
            None,
            None,
            None,
            100,
            &mut hooks,
            &mut sound_sink,
        );
        let hp = entities.health(2).map_or(0, Health::current);
        (collected, hp)
    };

    // 100 -> 50 lands exactly on `strength >> 1` = 50: the crossing cue.
    let (sounds, hp) = hit(50);
    assert_eq!(hp, 50);
    assert_eq!(cues(&sounds), [coordinate]);

    // 100 -> 51 stays Damaged: silent in npatch as in native.
    let (sounds, hp) = hit(49);
    assert_eq!(hp, 51);
    assert!(cues(&sounds).is_empty());
}

#[test]
fn phobos_combat_light_chance_draws_one_main_random_double_per_warhead_flash() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[Warheads]\n0=ALWAYS\n1=NEVER\n2=HALF\n\
         [ALWAYS]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NEVER]\nCombatLightChance=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [HALF]\nCombatLightChance=0.5\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    assert!(rules.phobos());
    let always = rules.warhead("ALWAYS").unwrap();
    let never = rules.warhead("NEVER").unwrap();
    let half = rules.warhead("HALF").unwrap();
    let mut rng = SimRng::new(0);

    // A null warhead does not draw; a warhead draws even at the default 1.0.
    let before = rng.native_state_hex();
    assert!(CombatLightRequest::phobos_flash_chance_passes(
        true, None, &mut rng
    ));
    assert_eq!(rng.native_state_hex(), before, "null warhead draw");
    assert!(CombatLightRequest::phobos_flash_chance_passes(
        false,
        Some(always),
        &mut rng,
    ));
    assert_eq!(rng.native_state_hex(), before, "Phobos off draw");
    assert!(CombatLightRequest::phobos_flash_chance_passes(
        true,
        Some(always),
        &mut rng,
    ));
    assert_ne!(rng.native_state_hex(), before, "default chance 1.0 draws");

    let after_always = rng.native_state_hex();
    assert!(!CombatLightRequest::phobos_flash_chance_passes(
        true,
        Some(never),
        &mut rng,
    ));
    assert_ne!(rng.native_state_hex(), after_always, "chance 0 still draws");

    let mut expected = SimRng::new(0);
    let mut rng = SimRng::new(0);
    let mut seen = [false; 2];
    for _ in 0..32 {
        let roll = expected.random_double();
        let should_pass = !(0.5_f64 < roll);
        assert_eq!(
            CombatLightRequest::phobos_flash_chance_passes(true, Some(half), &mut rng),
            should_pass
        );
        seen[usize::from(should_pass)] = true;
    }
    assert_eq!(seen, [true, true], "chance 0.5 yields both outcomes");
    assert_eq!(rng.native_state_hex(), expected.native_state_hex());
}

#[test]
fn hunter_seeker_light_chance_draws_after_damage_follow_ups() {
    use crate::sim::combat::TargetKind;
    use crate::sim::world::{DamageNote, Simulation};

    let rules_for = |chance: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n\
             [CombatDamage]\nC4Warhead=HSWH\n\
             [AircraftTypes]\n0=TEST\n[VehicleTypes]\n0=PREY\n\
             [TEST]\nHunterSeeker=yes\nStrength=100\nSpeed=10\nPrimary=HSW\n\
             DieSound=TESTDIE\n\
             Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
             [PREY]\nStrength=100\nSpeed=4\nDieSound=TESTDIE\n\
             [HSW]\nDamage=200\nROF=20\nRange=5\nWarhead=HSWH\n\
             [HSWH]\nCombatLightChance={chance}\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .unwrap()
    };
    let seed = 0x1234_5678;
    let fixture = |rules: &RuleSet| {
        let mut sim = Simulation::new();
        let hunter = sim.spawn_object("TEST", "A", 10, 10, 0, rules).unwrap();
        let prey = sim.spawn_object("PREY", "B", 20, 10, 0, rules).unwrap();
        let (_, target) = sim
            .substrate
            .entities
            .get_mut_with_attack_target(hunter)
            .unwrap();
        target.set_for_test(Some(TargetKind::Entity(prey)));
        sim.main_rng = SimRng::new(seed);
        sim.interner.intern("HSWH");
        (sim, hunter, prey)
    };

    for (chance, emits) in [("1.0", true), ("0", false)] {
        let rules = rules_for(chance);
        assert!(rules.phobos(), "Phobos=yes opens the switch");
        let (mut sim, hunter, _) = fixture(&rules);
        crate::sim::hunter_seeker::ares_hunter_seeker_detonate(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &mut sim.interner,
            sim.map.resolved_terrain.as_ref(),
            hunter,
            &rules,
        );
        sim.apply_call_follow_ups_for_test(&rules);
        assert_eq!(
            sim.combat_light_requests.len(),
            usize::from(emits),
            "chance {chance} emit result after the damage notes"
        );
        let combined = sim.main_rng.native_state_hex();

        let (mut control, hunter, prey) = fixture(&rules);
        let warhead = control.interner.intern("HSWH");
        let flags = ReceiverCallFlags {
            ignore_defenses: true,
            arg6: true,
        };
        for (victim, attacker) in [(prey, hunter), (hunter, RAD_NO_ATTACKER)] {
            control
                .substrate
                .call_follow_ups
                .damage(DamageNote::Object(EntityDamageEvent::direct_receiver(
                    victim, 200, 0, attacker, None, warhead, flags,
                )));
        }
        control.apply_call_follow_ups_for_test(&rules);
        assert!(control.combat_light_requests.is_empty());
        let mut expected = control.main_rng.clone();
        expected.random_double();
        assert_eq!(
            combined,
            expected.native_state_hex(),
            "the chance {chance} flash draw follows the queued damage commits"
        );
    }
}