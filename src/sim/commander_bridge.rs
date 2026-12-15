// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Thin bridge in `vera20k-sim` for VERA AI's commander (`vera20k-sim-commander`).
//!
//! Owns the composition-root slots (`CommanderDriverSlot`,
//! `CommanderProfilesSlot`, `KillWitnesses`), kill-witness accounting run
//! during the object pass, and the small `player_can_build` / `is_refinery`
//! checks used by `ai_unit_choice`. All commander planning and army logic
//! lives above `vera20k-sim` in `vera20k-sim-commander`.
//!
//! The commander reads the match through public state and the questions
//! below, which keep the engine routines they ask crate-private.

use std::any::Any;

use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::base_plan::BasePlanNode;
use crate::sim::commander_state::{Mode, PROGRESS_CELLS, distance_sq};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::production::{ProductionState, buildable_by_player, find_factory};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::{FrameEffects, Simulation, TypeTechLevels};

/// Tick entry point provided by `vera20k-sim-commander`.
pub type CommanderTickFn = fn(&mut Simulation, &RuleSet, &mut FrameEffects<'_>) -> bool;

/// Owner slot holding the attached VERA AI commander driver. Never serialized
/// or hashed; `Clone` preserves the attached driver function pointer.
#[derive(Clone, Copy, Default)]
pub(crate) struct CommanderDriverSlot {
    tick: Option<CommanderTickFn>,
    /// A commander without a driver was reported for this world.
    reported: bool,
    /// A test runs this world's commanders idle on purpose
    /// ([`Simulation::run_commanders_idle_for_test`]).
    #[cfg(any(test, feature = "test-support"))]
    idle_on_purpose: bool,
}

impl CommanderDriverSlot {
    /// Attach the VERA AI commander tick driver.
    pub(crate) fn attach(&mut self, tick: CommanderTickFn) {
        self.tick = Some(tick);
    }

    /// Return the attached tick driver, if any.
    #[inline]
    pub(crate) fn tick_fn(&self) -> Option<CommanderTickFn> {
        self.tick
    }

    /// Whether a missing driver is still to be reported for this world;
    /// true once.
    pub(crate) fn report_missing(&mut self) -> bool {
        !std::mem::replace(&mut self.reported, true)
    }

    /// Whether a test runs this world's commanders idle on purpose.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn idle_on_purpose(&self) -> bool {
        self.idle_on_purpose
    }

    /// Runs this world's commanders idle on purpose
    /// ([`Simulation::run_commanders_idle_for_test`]).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn run_idle_for_test(&mut self) {
        self.idle_on_purpose = true;
    }
}

/// Opaque owner slot for the commanders' cached `ProfilesCache`, kept between
/// thinks. Never serialized or hashed; a cloned world starts empty so the
/// presentation copy keeps no cache.
#[derive(Default)]
pub struct CommanderProfilesSlot {
    inner: Option<Box<dyn Any + Send + Sync>>,
}

impl Clone for CommanderProfilesSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl CommanderProfilesSlot {
    /// Borrow the stored cache as `T`, initializing with `init` if empty or of
    /// a different type.
    pub fn get_or_insert_with<T: 'static + Send + Sync>(
        &mut self,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        let needs_init = !self.inner.as_deref().is_some_and(|boxed| boxed.is::<T>());
        if needs_init {
            self.inner = Some(Box::new(init()));
        }
        self.inner
            .as_deref_mut()
            .and_then(|boxed| boxed.downcast_mut::<T>())
            .expect("just initialized CommanderProfilesSlot")
    }

    /// Borrow the stored cache as `T`, if present.
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.inner
            .as_deref()
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }
}

/// Whether `owner`'s VERA AI commander drops its paratroopers itself
/// (`ParaDrops=`): the House AI then leaves them (`superweapon::ai_fire`).
/// Not while a module holds the house's Forces or SuperWeapons.
pub fn commander_drops_paradrops(
    houses: &Houses,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    houses.get(&owner).is_some_and(|house| {
        house.plays_commander()
            && house
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.para_drops)
    }) && !crate::sim::ext_modules::module_claims(
        houses,
        ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    ) && !crate::sim::ext_modules::module_claims(
        houses,
        ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
    )
}

/// Whether the commander drops the superweapon `name` itself: a free
/// paradrop launched at the cell it picks. A paid or draining one, or one
/// Ares aims by its own AI targeting, stays the House AI's.
pub fn commander_takes_paradrop(rules: &RuleSet, name: &str) -> bool {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let ext = rules.ares_form() || rules.phobos();
    rules.super_weapon(name).is_some_and(|sw| {
        matches!(
            sw.kind,
            SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop
        ) && !sw.use_charge_drain
            && !(ext && (sw.money_amount != 0 || rules.super_weapon_uses_ai_targeting(name)))
    })
}

/// Whether `building` counts as a refinery in VERA AI rules.
#[inline]
pub fn is_refinery(rules: &RuleSet, building: &ObjectType) -> bool {
    building.refinery || rules.build_refinery_types.contains(&building.id)
}

/// `house`'s fire in percent of a house whose `Firepower=` and `ROF=` are 1:
/// its damage (`HouseClass+0x188`) over the delay between its shots
/// (`+0x1A8`), as its difficulty and country set them. 100 for a value
/// that cannot scale a shot.
pub fn house_fire_percent(house: &crate::sim::house_state::HouseState) -> i64 {
    let firepower = f64::from_bits(house.firepower_bias().bits());
    let rof = f64::from_bits(house.rof_bias().bits());
    if !(firepower.is_finite() && rof.is_finite() && rof > 0.0 && firepower >= 0.0) {
        return 100;
    }
    ((100.0 * firepower / rof).round() as i64).clamp(1, 10_000)
}

/// Best unserved ore value at an admissible refinery site for `owner`, at
/// least `min_value` (`crate::sim::ai_base_building::refinery_ore_site_and_value`).
pub fn refinery_field_best_value(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    building: &ObjectType,
    min_value: i64,
) -> Option<i64> {
    crate::sim::ai_base_building::refinery_ore_site_and_value(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.house_alliances,
        &sim.houses,
        &sim.map,
        rules,
        owner,
        building,
        min_value,
    )
    .map(|(_, value)| value)
}

/// Pre-collected factory roster for one house, reused across repeated
/// [`player_can_build_with_roster`] checks within a commander think.
pub struct PlayerBuildRoster<'a> {
    owner: InternedId,
    player_rules: bool,
    roster: Option<crate::sim::production::FactoryRoster<'a>>,
}

impl<'a> PlayerBuildRoster<'a> {
    pub fn of(sim: &'a Simulation, rules: &'a RuleSet, owner: InternedId) -> Self {
        let player_rules = sim
            .houses()
            .get(&owner)
            .is_some_and(|house| house.commander_uses_player_rules(sim.session().rule_policy()));
        let roster = crate::sim::production::FactoryRoster::of(
            sim.entities(),
            sim.interner(),
            sim.houses(),
            rules,
            owner,
        );
        Self {
            owner,
            player_rules,
            roster,
        }
    }

    pub fn can_build(&self, sim: &Simulation, rules: &RuleSet, object: &ObjectType) -> bool {
        let Some(roster) = self.roster.as_ref() else {
            return false;
        };
        if self.player_rules {
            return crate::sim::production::player_factory_for_new_order_among(
                sim.entities(),
                sim.interner(),
                sim.type_tech_levels(),
                sim.production(),
                sim.session(),
                sim.debug_tools(),
                sim.houses(),
                sim.trigger_runtime(),
                sim.ext_modules(),
                rules,
                self.owner,
                roster,
                object,
            )
            .is_some();
        }
        buildable_by_player(
            sim.entities(),
            sim.interner(),
            sim.type_tech_levels(),
            sim.production(),
            sim.session(),
            sim.debug_tools(),
            sim.houses(),
            sim.trigger_runtime(),
            sim.ext_modules(),
            rules,
            self.owner,
            object,
        ) && crate::sim::production::find_factory_among(
            sim.entities(),
            sim.interner(),
            sim.type_tech_levels(),
            sim.production(),
            sim.session(),
            sim.debug_tools(),
            sim.houses(),
            sim.trigger_runtime(),
            sim.ext_modules(),
            rules,
            self.owner,
            roster,
            object,
            false,
            false,
            false,
        )
        .is_some()
    }
}

/// VERA improvement (docs/en/vera-ai.md, `RefineriesPerField=`): whether a
/// refinery of type `building` that `owner` builds would go by ore worth at
/// least `min_value` that no refinery of it serves yet
/// ([`crate::sim::ai_base_building::refinery_ore_site`]). `false` for a house
/// without `RefineryAtOre=`.
pub fn refinery_field_open(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    building: &ObjectType,
    min_value: i64,
) -> bool {
    refinery_field_best_value(sim, rules, owner, building, min_value).is_some()
}

/// A player-rules commander needs an online producer and permission to start
/// another copy. Historical commanders keep their recorded prerequisite and
/// factory checks, including the sidebar's treatment of a type at its limit.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs matching production::player_factory_for_new_order"
)]
pub fn player_can_build(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> bool {
    if houses
        .get(&owner)
        .is_some_and(|house| house.commander_uses_player_rules(session.rule_policy()))
    {
        return crate::sim::production::player_factory_for_new_order(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            object,
        )
        .is_some();
    }
    buildable_by_player(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        object,
    ) && find_factory(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        object,
        false,
        false,
        false,
    )
    .is_some()
}

/// Where a Construction Yard of `owner` would place a Naval Yard now
/// (`HouseClass__AI_FindBasePlacement @ 0x005060B0`, naval branch).
pub fn naval_base_placement(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    crate::sim::naval_base_placement::find_naval_base_placement(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules,
        owner,
    )
}

/// The cell nearest `seed` where a floating object of `width` by `height`
/// cells fits: the engine's plain nearby-cell search (bridges allowed, no
/// occupancy test, no target cell) for `SpeedType::Float` in
/// `MovementZone::Normal`.
pub fn nearby_floating_cell(
    sim: &Simulation,
    seed: (i32, i32),
    width: i32,
    height: i32,
) -> Option<(u16, u16)> {
    crate::sim::find_nearby_cell::nearby_passable_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Float,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(width, height),
        ),
    )
}

/// `owner`'s building standing on base plan `node`: one of the node's type
/// whose top-left cell is the node's (`BaseClass @ 0x0042E820`).
pub fn base_node_building(sim: &Simulation, owner: InternedId, node: &BasePlanNode) -> Option<u64> {
    crate::sim::ai_base_building::node_building(&sim.substrate, owner, node)
}

impl Simulation {
    /// The commanders' profile cache, kept between thinks.
    pub fn commander_profiles_mut(&mut self) -> &mut CommanderProfilesSlot {
        &mut self.commander_profiles
    }

    /// `owner`'s saved VERA AI commander state, which the commander updates
    /// after a think; `None` for a house that does not play VERA AI.
    pub fn vera_commander_mut(
        &mut self,
        owner: InternedId,
    ) -> Option<&mut crate::sim::commander_state::CommanderState> {
        self.houses.get_mut(&owner)?.vera_commander_mut()
    }

    /// The VERA commander's dice for one think: one draw of the scenario
    /// random stream (`ScenarioClass::Random`), which the AI's choices share
    /// with the triggers. The commander is the only other crate that draws
    /// from it.
    pub fn draw_commander_dice_seed(&mut self) -> u32 {
        self.scenario_rng.next_u32()
    }

    /// VERA AI's commander lets `owner` choose naval buildings again, once
    /// a Construction Yard can place a Naval Yard.
    pub fn allow_naval_production(&mut self, owner: InternedId) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.ai_production_mut().allow_naval();
        }
    }

    /// VERA AI's commander gives `owner`'s unbuilt base plan nodes of the
    /// types `wanted` admits whose sites failed `tries` times or more
    /// another try: they start counting again.
    pub fn forgive_failed_base_sites(
        &mut self,
        owner: InternedId,
        tries: i32,
        wanted: impl Fn(i32) -> bool,
    ) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.base_plan_mut().forgive_failed_sites(tries, wanted);
        }
    }

    /// VERA AI's commander has `owner`'s base plan build BuildingType
    /// `wanted` next: the first node of that type not standing, at or after
    /// the first open node (neither filled nor standing), moves to that open
    /// node's place, or a new node goes there. Nothing changes without an
    /// open node.
    pub fn bring_base_building_forward(&mut self, owner: InternedId, wanted: i32) {
        let view: &Simulation = self;
        let Some(house) = view.houses.get(&owner) else {
            return;
        };
        let stands = |node: &BasePlanNode| base_node_building(view, owner, node).is_some();
        let nodes = house.base_plan().nodes();
        let Some(open) = nodes.iter().position(|node| !node.filled && !stands(node)) else {
            return;
        };
        let at = nodes
            .iter()
            .enumerate()
            .skip(open)
            .find(|(_, node)| node.type_or_control == wanted && !stands(node))
            .map(|(index, _)| index);
        if at == Some(open) {
            return;
        }
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        match at {
            Some(at) => house.base_plan_mut().move_ahead(at, open),
            None => house.base_plan_mut().insert(
                open,
                BasePlanNode {
                    type_or_control: wanted,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            ),
        }
    }
}

/// Whether one of the commander's own structures counts for Short Game.
pub fn sustains_base(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    sim.entities().get(id).is_some_and(|entity| {
        entity.category() == crate::map::entities::EntityCategory::Structure
            && entity.tracking_facts().sustains_base(rules.ares_form())
    })
}

/// Whether `entity` deploys where it stands, as a simple deployer.
pub fn deploys_in_place(sim: &Simulation, entity: &GameEntity, rules: &RuleSet) -> bool {
    crate::sim::unit_simple_deploy::is_simple_deployer(&sim.interner, entity, rules)
}

/// An occupied `building`'s weapon reach in cells: half its foundation's
/// shorter side plus `[CombatDamage] OccupyWeaponRange=`, or under Red
/// Alert 2 rules, which have no such key, its Primary weapon's Range.
pub fn occupied_reach_cells(building: &ObjectType, rules: &RuleSet) -> i32 {
    crate::sim::combat::combat_weapon::occupied_reach_cells(building, rules)
}

/// Whether `infantry_id` may enter `building_id` as an occupant
/// (`BuildingClass::CanBeOccupiedBy`).
pub fn occupant_can_enter(
    sim: &Simulation,
    rules: &RuleSet,
    building_id: u64,
    infantry_id: u64,
) -> bool {
    crate::sim::passenger::building_can_be_occupied_by(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        rules,
        building_id,
        infantry_id,
    )
}

/// Whether map building `building` of type `object` passes between the
/// civilian house and its first occupant's house.
pub fn garrison_passes_ownership(
    sim: &Simulation,
    building: &GameEntity,
    object: &ObjectType,
) -> bool {
    crate::sim::passenger::uses_civilian_garrison_ownership(&sim.type_tech_levels, building, object)
}

/// The match's civilian-side house: the first house, in house order, whose
/// country is of the `Civilian` side.
pub fn civilian_house(sim: &Simulation, rules: &RuleSet) -> Option<InternedId> {
    crate::sim::world::civilian_side_house(&sim.interner, &sim.houses, rules)
}

/// Whether `viewer` can see `entity` itself once its cell is in sight: a
/// computer house tracks sight from its own units and has no client shroud
/// plane.
pub fn object_visible_on_known_cell(
    sim: &Simulation,
    entity: &GameEntity,
    rules: &RuleSet,
    viewer: InternedId,
) -> bool {
    crate::sim::world::object_visible_on_known_cell(
        &sim.interner,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        entity,
        rules,
        viewer,
    )
}

/// The circle a hostile gap generator shrouds on a computer house's map.
#[derive(Debug, Clone, Copy)]
pub struct HostileGap(crate::sim::vision::GapGeneratorSource);

impl HostileGap {
    /// Whether the circle covers cell (`x`, `y`).
    pub fn covers(self, x: i32, y: i32) -> bool {
        self.0.covers(x, y)
    }
}

/// The live gap `entity` shrouds on `viewer`'s map when it is hostile to
/// `viewer`: the operating state, centre and radius a player's map uses.
pub fn hostile_gap(
    sim: &Simulation,
    entity: &GameEntity,
    viewer: InternedId,
    rules: &RuleSet,
) -> Option<HostileGap> {
    sim.hostile_gap_for_viewer(entity, viewer, rules)
        .map(HostileGap)
}

/// Whether object `id` belongs to a team (`FootClass+0x5D4`).
pub fn in_team(sim: &Simulation, id: u64) -> bool {
    sim.team_script_vm.team_of(id).is_some()
}

/// Whether infantry `entity` is playing its deploy action (`DO_DEPLOY`).
pub fn infantry_deploying(entity: &GameEntity) -> bool {
    entity
        .mission_leaf
        .as_infantry()
        .is_some_and(|leaf| leaf.doing() == crate::sim::movement::infantry_action::DO_DEPLOY)
}

/// An enemy object's terminal death that active VERA AI commanders can
/// fairly see as itself on a cell they know ([`kill_seen_by_commanders`]).
/// Each of them credits it if one of its objects has the cell in sight, or
/// its un-gapped Spy Satellite shows it ([`credit_witnessed_kills`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WitnessedKill {
    victim: u64,
    cell: (u16, u16),
    cost: i64,
    building: bool,
    /// The commanders that see the death, in house order.
    witnesses: Vec<InternedId>,
    /// How many commander objects had fallen in the pass when it died
    /// ([`KillWitnesses::fall`]); those that fell after it saw it.
    fallen_before: usize,
}

/// An active commander's object with a `Sight=` that died in the object
/// pass, where it fell: it saw the deaths the pass kept before its own.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FallenSight {
    owner: InternedId,
    cell: (u16, u16),
    sight: i32,
}

/// The deaths the live object pass leaves for its end (VERA-only,
/// sim-scale). A commander credits a death that one of its objects has in
/// sight; asking that as each death happened walked every object of the
/// match once per death. The pass asks for all of its deaths together as it
/// ends, in one walk, from where the objects then stand
/// (`Simulation::advance_live_object_pass`), and from where the commanders'
/// objects that died in the pass after a death fell. Who saw the dead object
/// as itself is still decided as it dies. Outside the pass a death is
/// credited as it happens. Never saved or hashed: the pass ends with none.
#[derive(Debug, Clone, Default)]
pub struct KillWitnesses {
    batching: bool,
    kills: Vec<WitnessedKill>,
    fallen: Vec<FallenSight>,
}

impl KillWitnesses {
    /// Keep the deaths from here until [`Self::take`].
    pub(crate) fn begin(&mut self) {
        debug_assert!(
            !self.batching && self.kills.is_empty() && self.fallen.is_empty(),
            "one pass keeps deaths at a time"
        );
        self.batching = true;
    }

    /// Stop keeping deaths, and hand over those kept and the commanders'
    /// objects that fell among them.
    pub(crate) fn take(&mut self) -> (Vec<WitnessedKill>, Vec<FallenSight>) {
        self.batching = false;
        (
            std::mem::take(&mut self.kills),
            std::mem::take(&mut self.fallen),
        )
    }

    /// Keep `kill` for the end of the pass, or hand it back outside one.
    pub(crate) fn keep(&mut self, mut kill: WitnessedKill) -> Option<WitnessedKill> {
        if !self.batching {
            return Some(kill);
        }
        kill.fallen_before = self.fallen.len();
        self.kills.push(kill);
        None
    }

    /// Inside the pass, keep where `victim` falls if it is an active
    /// commander's object outside limbo with a `Sight=`: it saw the deaths
    /// kept before its own, though the pass's end no longer finds it.
    pub(crate) fn fall(
        &mut self,
        entities: &EntityStore,
        interner: &StringInterner,
        houses: &Houses,
        rules: &RuleSet,
        victim: u64,
    ) {
        if !self.batching {
            return;
        }
        let Some((victim, status)) = entities.get_with_status(victim) else {
            return;
        };
        let owner = victim.owner();
        if status.in_limbo()
            || !houses
                .get(&owner)
                .is_some_and(|house| !house.is_defeated() && house.plays_commander())
        {
            return;
        }
        let sight = interner
            .object_type(victim.type_ref(), rules)
            .map_or(0, |ty| ty.sight.max(0));
        if sight > 0 {
            self.fallen.push(FallenSight {
                owner,
                cell: (victim.position.rx(), victim.position.ry()),
                sight,
            });
        }
    }
}

/// An enemy object's actual terminal death, at the moment it occurs, as the
/// active VERA AI commanders that can fairly see it see it (cloak, submerge
/// and disguise respected): none for Original AI, VERA Normal/Easy, sales,
/// morphs (`MCV`/`SMIN`), or mind-control owner changes.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs so record_kill does not hand the whole Simulation"
)]
pub(crate) fn kill_seen_by_commanders(
    entities: &EntityStore,
    interner: &StringInterner,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    houses: &Houses,
    rules: &RuleSet,
    victim_id: u64,
) -> Option<WitnessedKill> {
    use crate::map::entities::EntityCategory;

    let commanders: Vec<InternedId> = houses
        .order()
        .iter()
        .copied()
        .filter(|id| {
            houses
                .get(id)
                .is_some_and(|house| !house.is_defeated() && house.plays_commander())
        })
        .collect();
    if commanders.is_empty() {
        return None;
    }
    let (victim, status) = entities.get_with_status(victim_id)?;
    if status.in_limbo()
        || victim.tracking_facts().dont_score()
        || (victim.category() == EntityCategory::Structure && victim.building_loss_index() == -1)
    {
        return None;
    }
    let victim_ty = interner.object_type(victim.type_ref(), rules)?;
    if victim_ty.insignificant || victim_ty.wall {
        return None;
    }
    let cost = i64::from(victim_ty.cost.max(0));
    if cost <= 0 {
        return None;
    }
    let victim_owner = victim.owner();
    if houses
        .get(&victim_owner)
        .is_none_or(|house| house.multiplay_passive())
    {
        return None;
    }
    // The commanders that may witness the death: enemies of its owner that
    // see its cell and see it as itself. Nothing below writes what these
    // read: a witness changes only its own memory and army.
    let witnesses: Vec<InternedId> = commanders
        .into_iter()
        .filter(|&owner| {
            victim_owner != owner
                && !house_alliances.is_allied(interner, owner, victim_owner)
                && crate::sim::world::object_visible_on_known_cell(
                    interner,
                    session,
                    fog,
                    house_alliances,
                    victim,
                    rules,
                    owner,
                )
                && !victim.is_disguised_to(owner, Some(fog), Some(house_alliances), interner)
        })
        .collect();
    (!witnesses.is_empty()).then(|| WitnessedKill {
        victim: victim_id,
        cell: (victim.position.rx(), victim.position.ry()),
        cost,
        building: victim.category() == EntityCategory::Structure,
        witnesses,
        fallen_before: 0,
    })
}

/// Each witness of each of `kills`, in order, credits the death when one of
/// its live objects outside limbo has the cell within its `Sight=`, or one
/// of its `fallen` that fell after the death had it within its own, or,
/// with fog of war off, its Spy Satellite shows the cell outside an enemy's
/// gap. A credited death leaves its memory, counts as destroyed, and moves
/// its advancing wave's progress on when it fell near the wave.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs so record_kill does not hand the whole Simulation"
)]
pub(crate) fn credit_witnessed_kills(
    entities: &EntityStore,
    interner: &StringInterner,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &ScenarioSession,
    houses: &mut Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &crate::sim::power_system::PowerStates,
    rules: &RuleSet,
    kills: &[WitnessedKill],
    fallen: &[FallenSight],
) {
    use crate::map::entities::EntityCategory;

    let frame = session.binary_frame();
    let fog_of_war = session.game_options().fog_of_war;
    // One death asks one walk of the witnesses' objects; several share one
    // walk and its buckets ([`SightIndex`]).
    let index = match kills {
        [] => return,
        [_] => None,
        _ => Some(SightIndex::of(entities, interner, rules, kills)),
    };
    // Lazy-collected live gap-generator structures for Spy Satellite checks,
    // scanned at most once per pass instead of once per (kill × witness).
    let mut gap_structures: Option<Vec<&GameEntity>> = None;
    for kill in kills {
        let death_cell = kill.cell;
        let unit_sees = match &index {
            Some(index) => kill
                .witnesses
                .iter()
                .map(|&owner| index.sees(owner, death_cell))
                .collect(),
            None => witnesses_with_sight(entities, interner, rules, &kill.witnesses, death_cell),
        };
        let fell_after = fallen.get(kill.fallen_before..).unwrap_or_default();
        for (&owner, &unit_sees) in kill.witnesses.iter().zip(&unit_sees) {
            let unit_sees = unit_sees
                || fell_after.iter().any(|source| {
                    source.owner == owner
                        && sight_reaches(source.cell, death_cell, source.sight, rules.ares())
                });
            // Without an object of its own that sees the death, a commander
            // still sees it by its spy satellite, which shows the map when
            // fog of war is off, unless an enemy's gap covers the cell.
            let satellite = !fog_of_war
                && houses
                    .get(&owner)
                    .is_some_and(|house| house.spy_sat_active());
            if !unit_sees {
                if !satellite {
                    continue;
                }
                let gaps = gap_structures.get_or_insert_with(|| {
                    entities
                        .live_slots()
                        .filter(|slot| {
                            slot.category() == EntityCategory::Structure
                                && !slot.status().in_limbo()
                                && slot.hot().is_alive()
                        })
                        .filter_map(|slot| slot.entity())
                        .filter(|entity| {
                            interner
                                .object_type(entity.type_ref(), rules)
                                .is_some_and(|ty| ty.gap_generator)
                        })
                        .collect()
                });
                let gapped = gaps.iter().any(|&entity| {
                    entity.owner() != owner
                        && crate::sim::world::hostile_gap_for_viewer(
                            entities,
                            interner,
                            house_alliances,
                            power_states,
                            resolved_terrain,
                            frame,
                            entity,
                            owner,
                            rules,
                        )
                        .is_some_and(|gap| {
                            gap.covers(i32::from(death_cell.0), i32::from(death_cell.1))
                        })
                });
                if gapped {
                    continue;
                }
            }
            let near_wave = houses
                .get(&owner)
                .and_then(|house| house.vera_commander())
                .is_some_and(|commander| {
                    commander.army.mode == Mode::Advance && {
                        let (mut sx, mut sy, mut n) = (0i64, 0i64, 0i64);
                        for &id in &commander.army.wave {
                            if let Some((unit, core)) = entities.get_with_core(id)
                                && core.is_alive()
                                && !core.status().in_limbo()
                                && unit.owner() == owner
                            {
                                sx += i64::from(unit.position.rx());
                                sy += i64::from(unit.position.ry());
                                n += 1;
                            }
                        }
                        n > 0 && {
                            let center = ((sx / n) as u16, (sy / n) as u16);
                            distance_sq(death_cell, center) <= PROGRESS_CELLS * PROGRESS_CELLS
                        }
                    }
                });
            if let Some(commander) = houses
                .get_mut(&owner)
                .and_then(|house| house.vera_commander_mut())
            {
                commander.memory.objects.remove(&kill.victim);
                commander.memory.destroyed += kill.cost;
                if !kill.building {
                    commander.memory.destroyed_units += kill.cost;
                }
                if near_wave {
                    commander.army.progress_frame = frame;
                    commander.army.progress_destroyed = commander.memory.destroyed;
                }
            }
        }
    }
}

/// Test a flat sight footprint without visiting every cell. Ares rings
/// advance on the longer axis plus half the shorter axis, then apply
/// the reveal walk's distance cut.
#[inline]
pub fn sight_reaches(source: (u16, u16), cell: (u16, u16), radius: i32, ares: bool) -> bool {
    if !ares {
        return distance_sq(source, cell) <= radius.saturating_mul(radius);
    }
    let radius = i32::from(crate::sim::vision::sight_radius(radius, true));
    let dx = i32::from(source.0.abs_diff(cell.0));
    let dy = i32::from(source.1.abs_diff(cell.1));
    radius > 0
        && dx.max(dy) + dx.min(dy) / 2 <= radius
        && distance_sq(source, cell) < (radius + 1).pow(2)
}

/// Where the witnesses of several deaths have objects that see, from one
/// walk of their objects: each witness's live objects outside limbo with a
/// `Sight=`, in buckets of [`SightIndex::BUCKET`] cells a side. A cell asks
/// the witness's sources in its own bucket and the eight around it, and its
/// sources that see further than a bucket's side one by one, so it answers
/// as a walk of the witness's objects does.
struct SightIndex {
    ares: bool,
    /// The witnesses, sorted, each with its buckets (`rows[by][bx]`) and its
    /// far-seeing sources.
    owners: Vec<(InternedId, SightBuckets)>,
}

#[derive(Default)]
struct SightBuckets {
    rows: Vec<Vec<Vec<((u16, u16), i32)>>>,
    far: Vec<((u16, u16), i32)>,
}

impl SightIndex {
    const BUCKET: u16 = 16;

    fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        kills: &[WitnessedKill],
    ) -> Self {
        let mut owners: Vec<InternedId> = kills
            .iter()
            .flat_map(|kill| kill.witnesses.iter().copied())
            .collect();
        owners.sort_unstable();
        owners.dedup();
        let position = |owner: InternedId| owners.binary_search(&owner).ok();
        let sources = entities.par_filter_map_of_owners(
            |owner| position(owner).is_some(),
            |id, entity| {
                if entities
                    .core_of(id)
                    .is_none_or(|core| !core.is_alive() || core.status().in_limbo())
                {
                    return None;
                }
                let sight = interner
                    .object_type(entity.type_ref(), rules)
                    .map_or(0, |ty| ty.sight.max(0));
                if sight <= 0 {
                    return None;
                }
                Some((
                    position(entity.owner())?,
                    (entity.position.rx(), entity.position.ry()),
                    sight,
                ))
            },
        );
        let mut buckets: Vec<SightBuckets> = std::iter::repeat_with(SightBuckets::default)
            .take(owners.len())
            .collect();
        for (owner, cell, sight) in sources {
            let buckets = &mut buckets[owner];
            if sight > i32::from(Self::BUCKET) {
                buckets.far.push((cell, sight));
                continue;
            }
            let (bx, by) = (
                usize::from(cell.0 / Self::BUCKET),
                usize::from(cell.1 / Self::BUCKET),
            );
            if buckets.rows.len() <= by {
                buckets.rows.resize_with(by + 1, Vec::new);
            }
            let row = &mut buckets.rows[by];
            if row.len() <= bx {
                row.resize_with(bx + 1, Vec::new);
            }
            row[bx].push((cell, sight));
        }
        Self {
            ares: rules.ares(),
            owners: owners.into_iter().zip(buckets).collect(),
        }
    }

    /// Whether one of `owner`'s sources has `cell` within its sight.
    fn sees(&self, owner: InternedId, cell: (u16, u16)) -> bool {
        let Ok(found) = self
            .owners
            .binary_search_by_key(&owner, |&(owner, _)| owner)
        else {
            return false;
        };
        let buckets = &self.owners[found].1;
        let reaches =
            |&(source, sight): &((u16, u16), i32)| sight_reaches(source, cell, sight, self.ares);
        let (bx, by) = (
            usize::from(cell.0 / Self::BUCKET),
            usize::from(cell.1 / Self::BUCKET),
        );
        buckets
            .rows
            .iter()
            .take(by + 2)
            .skip(by.saturating_sub(1))
            .any(|row| {
                row.iter()
                    .take(bx + 2)
                    .skip(bx.saturating_sub(1))
                    .flatten()
                    .any(reaches)
            })
            || buckets.far.iter().any(reaches)
    }
}

/// For each of `witnesses`, in its order, whether it has a live object
/// outside limbo whose `Sight=` reaches `death_cell`.
///
/// One walk of the objects answers every witness, and the worker pool shares
/// it (VERA-only, sim-scale; answers unchanged): a kill in the scale battle
/// has some 27 witnesses, a walk of its 23,000 objects for each of them took
/// a quarter of the simulation thread's frame, and one walk on that thread
/// alone still took a twelfth. Whether a witness sees does not depend on
/// which of its objects is found first, so neither does the answer.
fn witnesses_with_sight(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    witnesses: &[InternedId],
    death_cell: (u16, u16),
) -> Vec<bool> {
    let mut by_owner: Vec<(InternedId, usize)> = witnesses
        .iter()
        .enumerate()
        .map(|(index, &owner)| (owner, index))
        .collect();
    by_owner.sort_unstable();
    debug_assert!(
        by_owner.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "a house witnesses a death once"
    );
    let witness = |owner: InternedId| {
        by_owner
            .binary_search_by_key(&owner, |&(owner, _)| owner)
            .ok()
            .map(|found| by_owner[found].1)
    };
    let seeing = entities.par_filter_map_of_owners(
        |owner| witness(owner).is_some(),
        |id, entity| {
            if entities
                .core_of(id)
                .is_none_or(|core| !core.is_alive() || core.status().in_limbo())
            {
                return None;
            }
            let sight = interner
                .object_type(entity.type_ref(), rules)
                .map_or(0, |ty| ty.sight.max(0));
            let reaches = sight > 0
                && sight_reaches(
                    (entity.position.rx(), entity.position.ry()),
                    death_cell,
                    sight,
                    rules.ares(),
                );
            reaches.then(|| witness(entity.owner())).flatten()
        },
    );
    let mut sees = vec![false; witnesses.len()];
    for index in seeing {
        sees[index] = true;
    }
    sees
}

/// Setups and readings the commander's tests use; sim keeps the routines
/// behind them crate-private in other builds.
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use crate::rules::object_type::ObjectType;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::{KillCallback, KillSource};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::intern::InternedId;
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::world::{FrameEffects, Simulation, UninitContext};

    /// Infantry's deploy action (`DO_DEPLOY`).
    pub const DO_DEPLOY: i32 = crate::sim::movement::infantry_action::DO_DEPLOY;
    /// Infantry's deployed action (`DO_DEPLOYED`).
    pub const DO_DEPLOYED: i32 = crate::sim::movement::infantry_action::DO_DEPLOYED;

    /// Records `victim`'s kill as the warhead kill path does.
    pub fn record_kill(
        sim: &mut Simulation,
        victim: u64,
        source: KillSource,
        callback: KillCallback,
        lethal_warhead: i32,
        context: UninitContext<'_>,
    ) {
        sim.record_the_kill_by_warhead(victim, source, callback, lethal_warhead, context);
    }

    /// Gives `owner` superweapon `instance` of type `id`.
    pub fn insert_super_weapon(
        sim: &mut Simulation,
        owner: InternedId,
        id: InternedId,
        instance: SuperWeaponInstance,
    ) {
        sim.super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(id, instance);
    }

    /// Runs `owner`'s AI strategy update with no overlay registry.
    pub fn update_strategy(
        sim: &mut Simulation,
        rules: &RuleSet,
        owner: InternedId,
        effects: &mut FrameEffects<'_>,
    ) {
        crate::sim::house_strategy::update_strategy(sim, rules, owner, None, effects);
    }

    /// Where `owner`'s AI would place ordinary building `ty` (`0x00505F80`).
    pub fn base_building_site(
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
    ) -> (i16, i16) {
        crate::sim::ai_base_site::find_base_building_site(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.base_reservations,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            owner,
            ty,
            crate::sim::ai_base_site::SiteKey::Ordinary,
        )
    }

    /// Puts full ore on each of `cells` of a 64-cell arena whose rules carry
    /// [`crate::sim::tiberium::test_support::tiberium_rules_text`], as a
    /// map's ore lies.
    pub fn place_ore(sim: &mut Simulation, cells: impl IntoIterator<Item = (u16, u16)>) {
        for cell in cells {
            crate::sim::tiberium::test_support::place_tiberium_on_map(
                sim,
                cell,
                crate::sim::miner::ResourceType::Ore,
                11,
            );
        }
    }

    /// Sets the house's AI production mode, building choice and naval switch.
    pub fn set_ai_production(
        house: &mut HouseState,
        mode: i32,
        building_choice: i32,
        naval_allowed: bool,
    ) {
        house
            .ai_production_mut()
            .set_for_test(mode, building_choice, naval_allowed);
    }

    /// Stops the house choosing naval buildings.
    pub fn forbid_naval(house: &mut HouseState) {
        house.ai_production_mut().forbid_naval();
    }

    /// Sets what the house has spent.
    pub fn set_spent(house: &mut HouseState, spent: i32) {
        house.economy_mut().set_spent_for_test(spent);
    }

    /// Sets the house's base center.
    pub fn set_base_center(house: &mut HouseState, cell: (u16, u16)) {
        house.set_base_center(cell);
    }

    /// Anchors the house's base plan at `cell`.
    pub fn anchor_base_plan(house: &mut HouseState, cell: (u16, u16)) {
        house.anchor_base_plan(cell);
    }

    /// How many of `owner`'s superweapons of type `sw` one House AI
    /// superweapon pass (`AI_TryFireSW`) sends down its tail arm.
    pub fn house_ai_tail_arms(
        sim: &mut Simulation,
        rules: &RuleSet,
        owner: InternedId,
        sw: InternedId,
    ) -> usize {
        use crate::sim::superweapon::ai_fire::{AI_FIRE_LOG, AiFireEvent, try_fire};
        AI_FIRE_LOG.set(Some(Vec::new()));
        try_fire(sim, rules, owner, None, &mut Default::default());
        AI_FIRE_LOG
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|event| matches!(event, AiFireEvent::TailArm(_, id) if *id == sw))
            .count()
    }

    /// Puts `node` at `at` in `house`'s base plan.
    pub fn insert_base_plan_node(
        house: &mut HouseState,
        at: usize,
        node: crate::sim::base_plan::BasePlanNode,
    ) {
        house.base_plan_mut().insert(at, node);
    }

    /// Cuts `owner`'s power output for `frames` frames from now, as a Spy
    /// in a power plant does.
    pub fn start_blackout(sim: &mut Simulation, owner: InternedId, frames: i32) {
        let frame = sim.session().binary_frame();
        if let Some(power) = sim.power_states_mut_for_test().get_mut(&owner) {
            power.start_blackout(frame, frames);
        }
    }

    /// Settles whether the house is a passive multiplayer house.
    pub fn resolve_multiplay_passive(
        house: &mut HouseState,
        rules: &RuleSet,
        country: Option<&str>,
    ) {
        house.resolve_multiplay_passive(rules, country);
    }

    /// Keeps the house's team AI on.
    pub fn keep_team_ai(house: &mut HouseState) {
        house.keep_team_ai();
    }

    /// Whether `entity` is in a chrono warp.
    pub fn in_chrono_warp(entity: &GameEntity) -> bool {
        entity.chrono_warp().is_some()
    }

    /// Puts `entity` at world `xy`.
    pub fn put_world_xy(entity: &mut GameEntity, xy: [i32; 2]) {
        entity.position.put_world_xy(xy);
    }

    /// Sells building `entity` without a sale loss.
    pub fn suppress_building_sale_loss(entity: &mut GameEntity) {
        entity.suppress_building_sale_loss();
    }

    /// Asks aircraft `entity` to land for its deploy.
    pub fn request_landing_for_deploy(entity: &mut GameEntity) {
        entity.request_landing_for_deploy();
    }

    /// Clears aircraft `entity`'s landing for a deploy.
    pub fn clear_landing_for_deploy(entity: &mut GameEntity) {
        entity.clear_landing_for_deploy();
    }

    /// Sets unit `entity`'s raw deployed state.
    pub fn set_unit_deployed(entity: &mut GameEntity, raw: u8) {
        entity.mission_leaf.set_unit_deployed(raw);
    }

    /// Puts `entity` inside transport `transport_id`.
    pub fn set_inside_transport(entity: &mut GameEntity, transport_id: u64, open_topped: bool) {
        entity
            .passenger_role_mut()
            .set_inside_transport(transport_id, open_topped);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn extended_sight_agrees_for_spawned_scout_and_witnesses() {
        use crate::sim::arena_fixture::{OPEN_PLAYFIELD, clear_ground_ini, rival_arena_with_size};

        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=SCOUT\n[SCOUT]\nStrength=100\nSight=30\nSpeed=7\nOwner=Americans\n",
        ))
        .unwrap();
        rules.set_ares_for_test(true);
        let mut sim = rival_arena_with_size(&rules, 7, 128);
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 64,
            ..OPEN_PLAYFIELD
        }));
        sim.set_playfield_size_height_for_test(Some(64));
        sim.fog = crate::sim::vision::FogState::new(128, 128);
        let owner = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(owner));
        let id = sim
            .spawn_object("SCOUT", "Americans", 63, 63, 0, &rules)
            .unwrap();
        let coverage = &sim.fog.sight_admissions_for_test()[&(id, owner)];
        assert_eq!(coverage.radius, 30);
        assert_eq!(coverage.cells.len(), 2521);
        let cells = [
            ((93, 63), true),
            ((93, 64), true),
            ((94, 63), false),
            ((85, 83), false),
        ];
        let kills = cells.map(|(cell, _)| WitnessedKill {
            victim: 0,
            cell,
            cost: 1,
            building: false,
            witnesses: vec![owner],
            fallen_before: 0,
        });
        let index = SightIndex::of(&sim.substrate.entities, &sim.interner, &rules, &kills);
        for (cell, visible) in cells {
            assert_eq!(coverage.cells.contains(&cell), visible);
            assert_eq!(sim.fog.is_cell_visible(owner, cell.0, cell.1), visible);
            assert_eq!(index.sees(owner, cell), visible);
            assert_eq!(
                witnesses_with_sight(
                    &sim.substrate.entities,
                    &sim.interner,
                    &rules,
                    &[owner],
                    cell
                ),
                [visible]
            );
        }
        assert!(!sight_reaches((0, 0), (257, 0), i32::MAX, true));
    }

    /// `witnesses_with_sight`'s one walk, and a [`SightIndex`] of several
    /// deaths' witnesses, answer each witness as a walk of the objects for that
    /// witness alone did: a live object of its own outside limbo whose `Sight=`
    /// reaches the death cell, and nothing else. The index finds sources across
    /// its buckets' edges and corners, and those that see further than a bucket.
    #[test]
    fn sight_walks_and_indexes_answer_as_a_walk_per_witness() {
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [VehicleTypes]\n0=MTNK\n1=BLND\n2=SPYV\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nSight=8\nOwner=Americans,Russians\n\
         [BLND]\nStrength=300\nCost=700\nSpeed=7\nSight=0\nOwner=Americans,Russians\n\
         [SPYV]\nStrength=300\nCost=700\nSpeed=7\nSight=20\nOwner=Americans,Russians\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 91, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let russians = sim.interner.get("Russians").unwrap();
        let americans = sim.interner.get("Americans").unwrap();

        // Russians: a tank eight cells north of (30, 30), its Sight= reaching it
        // exactly, and a blind tank beside it. Americans: a dead tank and a tank
        // in limbo beside (30, 30), a blind tank on it, and a live tank nine
        // cells east.
        let _ = sim
            .spawn_object("MTNK", "Russians", 30, 22, 0, &rules)
            .unwrap();
        let _ = sim
            .spawn_object("BLND", "Russians", 31, 30, 0, &rules)
            .unwrap();
        let dead = sim
            .spawn_object("MTNK", "Americans", 29, 30, 0, &rules)
            .unwrap();
        let limbo = sim
            .spawn_object("MTNK", "Americans", 30, 31, 0, &rules)
            .unwrap();
        let _ = sim
            .spawn_object("BLND", "Americans", 30, 30, 0, &rules)
            .unwrap();
        let far = sim
            .spawn_object("MTNK", "Americans", 39, 30, 0, &rules)
            .unwrap();
        // For the index: an American that sees 20 cells, further than its
        // buckets' side, and a Russian tank by the corner of four buckets.
        let _ = sim
            .spawn_object("SPYV", "Americans", 10, 55, 0, &rules)
            .unwrap();
        let _ = sim
            .spawn_object("MTNK", "Russians", 33, 47, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .health_mut_for_test(dead)
            .unwrap()
            .set_for_test(0);
        sim.substrate
            .entities
            .status_mut_for_test(limbo)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);

        let sees_alone = |sim: &Simulation, owner: InternedId, cell: (u16, u16)| {
            sim.substrate.entities.iter_with_core().any(|(_, entity, core)| {
                if !core.is_alive() || core.status().in_limbo() || entity.owner() != owner {
                    return false;
                }
                let sight = sim
                    .interner
                    .object_type(entity.type_ref(), &rules)
                    .map_or(0, |ty| ty.sight.max(0));
                sight > 0
                    && distance_sq((entity.position.rx(), entity.position.ry()), cell)
                        <= sight * sight
            })
        };
        let cells = [
            (30, 30),
            (39, 30),
            (47, 30),
            (30, 22),
            (5, 5),
            (25, 45),
            (30, 55),
            (31, 55),
            (29, 49),
            (40, 47),
            (0, 0),
            (63, 63),
        ];
        let check = |sim: &Simulation| {
            for witnesses in [
                vec![russians, americans],
                vec![americans, russians],
                vec![americans],
                vec![russians],
            ] {
                // One index for every cell's death, as at a pass's end.
                let kills: Vec<WitnessedKill> = cells
                    .iter()
                    .map(|&cell| WitnessedKill {
                        victim: 0,
                        cell,
                        cost: 1,
                        building: false,
                        witnesses: witnesses.clone(),
                        fallen_before: 0,
                    })
                    .collect();
                let index = SightIndex::of(&sim.substrate.entities, &sim.interner, &rules, &kills);
                for cell in cells {
                    let sees = witnesses_with_sight(
                        &sim.substrate.entities,
                        &sim.interner,
                        &rules,
                        &witnesses,
                        cell,
                    );
                    let alone: Vec<bool> = witnesses
                        .iter()
                        .map(|&owner| sees_alone(sim, owner, cell))
                        .collect();
                    assert_eq!(sees, alone, "cell {cell:?}, witnesses {witnesses:?}");
                    let indexed: Vec<bool> = witnesses
                        .iter()
                        .map(|&owner| index.sees(owner, cell))
                        .collect();
                    assert_eq!(
                        indexed, alone,
                        "indexed: cell {cell:?}, witnesses {witnesses:?}"
                    );
                }
                for owner in [russians, americans] {
                    if !witnesses.contains(&owner) {
                        assert!(
                            cells.iter().all(|&cell| !index.sees(owner, cell)),
                            "the index answers for its witnesses only"
                        );
                    }
                }
            }
        };
        let both = |sim: &Simulation, cell| {
            witnesses_with_sight(
                &sim.substrate.entities,
                &sim.interner,
                &rules,
                &[americans, russians],
                cell,
            )
        };
        check(&sim);
        // The cases are the ones meant: only the far tank sees for the
        // Americans, at its own cell and eight cells east, and the Russians'
        // tank sees (30, 30) at its Sight='s edge. The far-seeing American sees
        // (30, 55) at its edge and not a cell further, and the Russian tank by
        // the buckets' corner sees across it.
        assert_eq!(both(&sim, (39, 30)), vec![true, false]);
        assert_eq!(both(&sim, (47, 30)), vec![true, false]);
        assert_eq!(both(&sim, (30, 30)), vec![false, true]);
        assert_eq!(both(&sim, (30, 55)), vec![true, false]);
        assert_eq!(both(&sim, (31, 55)), vec![false, false]);
        assert_eq!(both(&sim, (29, 49)), vec![true, true]);
        assert_eq!(both(&sim, (40, 47)), vec![false, true]);
        sim.substrate
            .entities
            .health_mut_for_test(far)
            .unwrap()
            .set_for_test(0);
        check(&sim);
        assert_eq!(both(&sim, (39, 30)), vec![false, false]);
        assert_eq!(both(&sim, (30, 30)), vec![false, true]);
    }

    /// Three commanders witness the same deaths, each by its own lights: one by an
    /// object of its own in sight, one by its spy satellite unless an enemy's gap
    /// covers the cell, and one with neither not at all.
    #[test]
    fn witness_kill_answers_each_commander_by_its_own_sight() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
        use crate::sim::combat::{KillCallback, KillSource};
        use crate::sim::house_state::{HouseDifficulty, HouseState};
        use crate::sim::world::UninitContext;

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n2=Confederation\n3=Africans\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Confederation]\nSide=Nod\n[Africans]\nSide=Nod\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nSight=8\n\
         Owner=Americans,Russians,Confederation,Africans\n\
         [BuildingTypes]\n0=GAGAP\n\
         [GAGAP]\nStrength=600\nCost=1000\nSight=5\nPower=-100\nOwner=Americans\n\
         GapGenerator=yes\nGapRadiusInCells=8\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 73, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        for name in ["Confederation", "Africans"] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(id, 1, None, false, 0, 10));
        }
        let [sighted, satellite, blind] =
            ["Russians", "Confederation", "Africans"].map(|name| sim.interner.get(name).unwrap());
        for owner in [sighted, satellite, blind] {
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
            assert!(house.plays_commander());
        }
        sim.houses
            .get_mut(&satellite)
            .unwrap()
            .set_spy_sat_active_for_test(true);
        // The Russians' tank sees (52, 50) at its Sight='s edge, inside the
        // Americans' gap; (10, 55) is far from it and from the gap.
        let watcher = sim
            .spawn_object("MTNK", "Russians", 52, 42, 0, &rules)
            .unwrap();
        let _ = sim
            .spawn_object("GAGAP", "Americans", 50, 50, 0, &rules)
            .unwrap();
        let destroyed = |sim: &Simulation| {
            [sighted, satellite, blind].map(|owner| {
                sim.houses[&owner]
                    .vera_commander()
                    .unwrap()
                    .memory
                    .destroyed
            })
        };
        let kill = |sim: &mut Simulation, cell: (u16, u16), frame: u32| {
            let tank = sim
                .spawn_object("MTNK", "Americans", cell.0, cell.1, 0, &rules)
                .unwrap();
            sim.session.set_binary_frame_for_test(frame);
            sim.record_the_kill_by_warhead(
                tank,
                KillSource::Techno(None),
                KillCallback::Terminal,
                -1,
                UninitContext::new(&rules),
            );
            sim.substrate.entities.remove(tank);
        };

        kill(&mut sim, (52, 50), 100);
        assert_eq!(
            destroyed(&sim),
            [700, 0, 0],
            "in the gap: only the commander whose tank sees the death counts it"
        );
        kill(&mut sim, (10, 55), 110);
        assert_eq!(
            destroyed(&sim),
            [700, 700, 0],
            "out of sight and gap: only the commander with a spy satellite counts it"
        );
        // Inside the object pass two such deaths, on cells beside those, wait
        // for its end, and then count as they did one at a time, from one walk
        // of the witnesses' objects.
        sim.kill_witnesses.begin();
        kill(&mut sim, (52, 49), 120);
        kill(&mut sim, (11, 55), 130);
        assert_eq!(
            destroyed(&sim),
            [700, 700, 0],
            "nothing counts before the end"
        );
        let (kills, fallen) = sim.kill_witnesses.take();
        assert_eq!(kills.len(), 2);
        assert!(fallen.is_empty());
        credit_witnessed_kills(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.session,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            &rules,
            &kills,
            &fallen,
        );
        assert_eq!(destroyed(&sim), [1400, 1400, 0]);
        kill(&mut sim, (52, 48), 140);
        assert_eq!(
            destroyed(&sim),
            [2100, 1400, 0],
            "after the pass a death counts as it happens"
        );
        // The Russians' tank sees a death in the pass and then falls itself: it
        // saw that death from where it fell, and not the one after its own.
        sim.kill_witnesses.begin();
        kill(&mut sim, (52, 47), 150);
        sim.session.set_binary_frame_for_test(155);
        sim.record_the_kill_by_warhead(
            watcher,
            KillSource::Techno(None),
            KillCallback::Terminal,
            -1,
            UninitContext::new(&rules),
        );
        sim.substrate.entities.remove(watcher);
        kill(&mut sim, (52, 46), 160);
        let (kills, fallen) = sim.kill_witnesses.take();
        assert_eq!(fallen.len(), 1, "the Russians' tank fell in the pass");
        credit_witnessed_kills(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.session,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            &rules,
            &kills,
            &fallen,
        );
        assert_eq!(
            destroyed(&sim)[0],
            2800,
            "the fallen tank saw the death before its own and not the one after"
        );
    }
}
