//! World host of the aircraft Mission_Guard and Mission_AreaGuard
//! (`aircraft::guard_mission`): the dock search, the computer house's
//! bridge-deck target search (`HouseClass @ 0x00500300`) and the Foot bodies
//! both tail into.

use super::ObjectAiCtx;
use super::mission_handlers;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::aircraft_find_docking_bay;
use crate::sim::aircraft::guard_mission::{self, GuardFacts, GuardHost};
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::air_movement;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::world::Simulation;
use crate::sim::world::house_base::house_outside_zones;
use crate::sim::world::sim_house_ownership::owner_is_human;

/// The cell-spread band `0x00500300` walks: its literal 0x171 entries
/// (`0x0050033A`), the count table's radius 11.
const BRIDGE_TARGET_SPREAD_BAND: usize = 11;

/// GetHeight below which a vehicle is no bridge target (`0x0050040B`,
/// `-0x15 < height`).
const BRIDGE_TARGET_MIN_HEIGHT: i32 = -20;

impl Simulation {
    /// `AircraftClass::Mission_Guard @ 0x0041A5C0` on aircraft `id`, for
    /// Guard and Sticky alike.
    pub(crate) fn aircraft_mission_guard(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> i32 {
        let facts = aircraft_guard_facts(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        if facts.height > 0 && self.flight_panel(id, rules).is_some() {
            let mut host = WorldGuard {
                sim: self,
                id,
                rules,
                ctx: ctx.reborrow(),
            };
            host.hold_flight(false);
            return 1;
        }
        guard_mission::guard_visit(
            &facts,
            &mut WorldGuard {
                sim: self,
                id,
                rules,
                ctx: ctx.reborrow(),
            },
        )
    }

    /// `AircraftClass::Mission_AreaGuard @ 0x0041A940` on aircraft `id`.
    pub(crate) fn aircraft_mission_area_guard(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> i32 {
        let facts = aircraft_guard_facts(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        if facts.height > 0 && self.flight_panel(id, rules).is_some() {
            let mut host = WorldGuard {
                sim: self,
                id,
                rules,
                ctx: ctx.reborrow(),
            };
            host.hold_flight(facts.ammo > 0);
            return 1;
        }
        guard_mission::area_guard_visit(
            &facts,
            &mut WorldGuard {
                sim: self,
                id,
                rules,
                ctx: ctx.reborrow(),
            },
        )
    }
}

fn aircraft_guard_facts(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> GuardFacts {
    let (entity, status) = entities.get_with_status(id).expect("aircraft dispatch");
    let object = interner.object_type(entity.type_ref(), rules);
    GuardFacts {
        height: air_movement::current_fly_height(entity, status.on_bridge(), terrain),
        flight_level: air_movement::type_flight_level(entity, Some((rules, interner))),
        team: teams.team_of(id).is_some(),
        nav_com: entity.navigation.nav_com().is_some(),
        weapon: object.is_some_and(|object| {
            crate::sim::combat::combat_weapon::own_primary_named(entity, object, rules)
        }),
        armed: object.is_some_and(|object| {
            crate::sim::combat::combat_weapon::is_armed(entity, object, entities, rules, interner)
        }),
        ammo: entity.ammo().map_or(-1, |ammo| ammo.current()),
        type_ammo: object.map_or(0, |object| object.ammo),
        human: owner_is_human(session, houses, entity.owner()),
        extended: object.is_some_and(|object| {
            object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
        }),
        airstrike: entity.seldom.airstrike.is_linked(),
        loaner: entity.is_mission_only(),
    }
}

/// Phobos `AircraftClass_Update_UnlandableDamage` (`0x414DA8`,
/// `Ext/Aircraft/Hooks.cpp`): an airborne `AirportBound=` aircraft without a
/// dock loses `ExtendedAircraftMissions.UnlandDamage` every four frames, or
/// crashes at once when the value is negative and extended missions are on.
/// Extended missions first pull an Area Guard aircraft back to its archive
/// when its target leaves the guard radius, and a dock heading exits the
/// aimless hover instead of taking the damage.
pub(crate) fn aircraft_unlandable_damage(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) {
    let Some((entity, core)) = sim.substrate.entities.get_with_core(id) else {
        return;
    };
    if core.health().current() <= 0
        || core.status().is_dying()
        || entity.seldom.airstrike.is_linked()
        || entity.is_mission_only()
    {
        return;
    }
    let Some(object) = sim.interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !object.airport_bound {
        return;
    }
    let extended = object.extended_aircraft_missions(rules.general.extended_aircraft_missions);
    let damage = object
        .extended_aircraft_unland_damage(rules.general.extended_aircraft_missions_unland_damage);
    // `0x414F2A..0x414FB3`: an Area Guard aircraft whose target left
    // `GetGuardRange(1) * 1.1` drops it and heads back to the archive.
    let archive_pull = if extended {
        entity.archive_target().and_then(|archive| {
            if core.attack_target().target().is_none()
                || entity.mission_leaf.foot_firing_sequence_latch() != 0
                || entity
                    .mission_leaf
                    .as_aircraft()
                    .is_some_and(|leaf| leaf.action_latch() != 0)
            {
                return None;
            }
            let range = crate::sim::combat::threat_range::threat_range_leptons(
                object,
                1,
                crate::sim::combat::threat_range::guard_weapon_range(
                    entity,
                    object,
                    &sim.substrate.entities,
                    rules,
                    &sim.interner,
                ),
                Some(MissionType::AreaGuard),
            )
            .wrapping_mul(11)
                / 10;
            let archive = NavTargetRef::from(archive);
            let at = crate::sim::movement::navcom::nav_target_coordinate(
                archive,
                Some(id),
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                Some((rules, &sim.interner)),
            )
            .ok()?;
            let here = crate::sim::movement::ground_pose::object_get_coords(
                entity,
                core.status().on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            );
            (crate::util::native_x87::distance_3d_leptons(
                [here.x, here.y, here.z],
                [at.x, at.y, at.z],
            ) > range)
                .then_some(archive)
        })
    } else {
        None
    };
    if let Some(archive) = archive_pull {
        sim.assign_target_represented(id, None, rules, &mut ctx.effects)
            .expect("unlandable Area Guard aircraft");
        sim.assign_aircraft_destination(id, Some(archive), rules, &mut ctx.effects);
    }
    if extended {
        // `0x414F3C`: `TryNearestDockBuilding(&Type->Dock, 0, 0)` every
        // update, not only when damage falls due. It revalidates a cached dock
        // with CAN_LOAD and searches again when the dock no longer answers.
        aircraft_find_docking_bay(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            id,
            rules,
        );
    }
    let Some((entity, core, mission)) = sim.substrate.entities.get_with_core_and_mission(id) else {
        return;
    };
    let dock_heading = entity.ammo().and_then(|ammo| ammo.dock()).is_some();
    let area_guard = mission.current().known() == Some(MissionType::AreaGuard);
    let mission_status = mission.handler_state() != 0;
    let airborne = air_movement::current_fly_height(
        entity,
        core.status().on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    ) > 0;
    // `0x414FB6`: a dock heading exits Area Guard's hover and returns to the
    // airport; no UnlandDamage applies on that frame.
    if dock_heading {
        if area_guard && mission_status {
            if let Some(aircraft) = sim.substrate.entities.get_mut(id) {
                aircraft.set_archive_target(None);
            }
            crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, &mut ctx.effects);
        }
        return;
    }
    if damage == 0 {
        return;
    }
    if !airborne {
        return;
    }
    // Phobos `0x414DA8`: a negative UnlandDamage crashes at once, outside the
    // positive damage's four-frame gate.
    if damage < 0 {
        if extended {
            // `0x414F9F`: Crash, not an immediate uninit, so the crash
            // locomotion cannot pick a circular path.
            sim.foot_crash(id, None, rules, &mut ctx.effects);
        }
        return;
    }
    if !extended && entity.mission_leaf.foot_idle_entry_latch() == 0 {
        // `0x414F47`: the stock path first looks for a free dock and skips the
        // damage when one exists. Foot+0x6B3 (`unknown_bool_6B3`, VERA's
        // `Foot+6B3` idle-entry latch) suppresses that query. This check
        // precedes the four-frame gate.
        let dock = aircraft_find_docking_bay(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            id,
            rules,
        );
        if dock.is_some() {
            return;
        }
    }
    // `0x414F??`: `(CurrentFrame - LastFireBulletFrame + UniqueID) & 3`.
    let last_fire = sim
        .substrate
        .entities
        .last_fire_frame(id)
        .map_or(-1, |frame| frame.frame()) as u32;
    if sim
        .session
        .binary_frame()
        .wrapping_sub(last_fire)
        .wrapping_add(id as u32)
        & 3
        != 0
    {
        return;
    }
    let warhead = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        id,
        damage,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        warhead,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    sim.commit_direct_damage_receiver(rules, ctx.overlay_registry, event, &mut ctx.effects);
}

/// wrong) for `house` at `coord`: over the cell-spread table's 369 cells
/// around the cell of `coord` (`/256` toward zero, 16-bit sums), the
/// first vehicle on each cell's bridge-deck list (`CellClass::
/// FindFirstUnit(1) @ 0x0047EBA0`, `+0xE8`), out of limbo, owned by a
/// house neither `house` nor its ally, outside every zone of its own
/// house ([`Self::house_outside_zones`]), at GetHeight above -21 and not
/// cloaked (`+0x220 != 2`). The nearest by `ftol(Sqrt_Approx)` of the 3D
/// distance between `coord` and its GetCoords wins, a later one on a
/// strictly smaller distance or while the best distance is still 0.
pub(crate) fn house_nearest_bridge_unit(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    house: InternedId,
    coord: [i32; 3],
    ra2: bool,
) -> Option<u64> {
    let center = ((coord[0] / 256) as i16, (coord[1] / 256) as i16);
    let mut best = None;
    let mut best_distance = 0;
    for &(dx, dy) in crate::sim::combat::cell_spread::sweep(BRIDGE_TARGET_SPREAD_BAND) {
        let (x, y) = (center.0.wrapping_add(dx), center.1.wrapping_add(dy));
        let Some(unit_id) = occupancy.first_category_on_layer(
            x as u16,
            y as u16,
            MovementLayer::Bridge,
            EntityCategory::Unit,
            entities,
        ) else {
            continue;
        };
        let (unit, status) = entities.get_with_status(unit_id).expect("listed unit");
        if status.in_limbo() {
            continue;
        }
        let owner = unit.owner();
        if crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            house,
            owner,
        ) {
            continue;
        }
        let there =
            crate::sim::movement::ground_pose::object_get_coords(unit, status.on_bridge(), terrain);
        let there = [there.x, there.y, there.z];
        if !house_outside_zones(houses, terrain, owner, there, ra2)
            || air_movement::current_fly_height(unit, status.on_bridge(), terrain)
                < BRIDGE_TARGET_MIN_HEIGHT
            || entities
                .cloak(unit_id)
                .is_some_and(|cloak| cloak.is_fully_cloaked())
        {
            continue;
        }
        let distance = crate::util::native_x87::distance_3d_leptons(coord, there);
        if best_distance == 0 || distance < best_distance {
            best = Some(unit_id);
            best_distance = distance;
        }
    }
    best
}

/// A Mission_Guard or Mission_AreaGuard visit's world.
struct WorldGuard<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    ctx: ObjectAiCtx<'a>,
}

impl WorldGuard<'_> {
    fn entity(&self) -> &crate::sim::game_entity::GameEntity {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("aircraft dispatch")
    }

    fn hold_flight(&mut self, scan: bool) {
        // The command already set its destination. A final orbit update
        // before the new mission commences would replace the approach.
        self.set_transition_ready();
        if let Some(next) = self
            .sim
            .substrate
            .entities
            .mission(self.id)
            .and_then(|mission| mission.queued().known())
        {
            if next == MissionType::Enter {
                self.clear_archive();
            }
            return;
        }
        let station = self
            .archive_target()
            .filter(|at| matches!(at, TargetKind::Cell(..)))
            .unwrap_or_else(|| {
                let e = self.entity();
                let here = TargetKind::Cell(e.position.rx(), e.position.ry());
                if let Some(plane) = self.sim.substrate.entities.get_mut(self.id) {
                    plane.set_archive_target(Some(here));
                }
                here
            });
        if scan && self.area_target_around(station) {
            self.queue(MissionType::Attack);
            return;
        }
        // The flight controller steers once per movement tick. Modules
        // with just the loadout variables retain the original hold.
        if !crate::sim::world::fuel::has_flight_controls(self.sim.ext_modules.vars()) {
            self.hover_archive(station);
        }
        // A holding turn must never lock out a new player order.
        if let Some(plane) = self.sim.substrate.entities.get_mut(self.id) {
            plane.mission_leaf.set_aircraft_action_latch(false);
        }
    }

    /// The mission `+0xAC` that `MissionClass::Get_MissionControl @ 0x005B3A00`
    /// indexes for the Rate.
    fn current(&self) -> MissionType {
        self.sim
            .substrate
            .entities
            .mission(self.id)
            .expect("aircraft dispatch")
            .current()
            .known()
            .expect("a dispatched mission")
    }
}

impl GuardHost for WorldGuard<'_> {
    /// `+0x6D4 = 1`, `Mission_Guard @ 0x0041A5C0`'s stores (`0x0041A605`, `0x0041A69F`).
    fn set_transition_ready(&mut self) {
        let entity = self.sim.substrate.entities.get_mut(self.id).unwrap();
        entity.mission_leaf.set_aircraft_transition_ready(1);
    }

    fn queue(&mut self, mission: MissionType) {
        crate::sim::mission::authority::queue_mission(
            &mut self.sim.substrate.entities,
            self.id,
            mission,
        );
    }

    fn rate(&mut self) -> i32 {
        self.rules.mission_control.rate_frames(self.current())
    }

    /// `MapClass::Get_CellClass_At_Coord @ 0x00565730` on the Location
    /// (`0x0041A666`), the shared dummy cell off the map.
    fn assign_own_cell(&mut self) {
        let coord =
            crate::sim::movement::ground_pose::position_world_coord(&self.entity().position);
        let (x, y) = self.sim.map.resolved_terrain.as_ref().map_or_else(
            || crate::sim::movement::coord_cell(coord),
            |terrain| {
                let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                cells.coord(cells.lookup_world(coord.x, coord.y))
            },
        );
        self.sim.assign_aircraft_destination(
            self.id,
            Some(NavTargetRef::cell(x as u16, y as u16)),
            self.rules,
            &mut self.ctx.effects,
        );
    }

    fn enter_idle_mode(&mut self) {
        crate::sim::aircraft::enter_idle_mode_for(
            self.sim,
            self.id,
            self.rules,
            &mut self.ctx.effects,
        );
    }

    fn in_radio_contact(&mut self) -> bool {
        !self.entity().seldom.radio_contacts.is_empty()
    }

    fn find_dock(&mut self) -> Option<u64> {
        aircraft_find_docking_bay(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.production,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.house_alliances,
            &mut self.sim.lifecycle_test_events,
            &self.sim.houses,
            self.sim.map.zone_grid.as_ref(),
            self.sim.map.resolved_terrain.as_ref(),
            &self.sim.ares_tunnels,
            self.id,
            self.rules,
        )
    }

    fn assign_dock(&mut self, dock: u64) {
        self.sim.assign_aircraft_destination(
            self.id,
            Some(NavTargetRef::object(dock)),
            self.rules,
            &mut self.ctx.effects,
        );
    }

    fn clear_target(&mut self) {
        self.sim
            .assign_target_represented(
                self.id,
                None,
                self.rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("aircraft dispatch");
    }

    /// `Mission_Guard @ 0x0041A5C0`'s contact 0: a Building whose type is
    /// `UnitReload=` (`+0x16AA`, `0x0041A73F`).
    fn contact_reloads(&mut self) -> bool {
        let Some(contact) = self.entity().seldom.radio_contacts.slot(0) else {
            return false;
        };
        self.sim
            .substrate
            .entities
            .get(contact)
            .filter(|building| building.category().is_structure())
            .and_then(|building| self.sim.object_type(building.type_ref(), self.rules))
            .is_some_and(|object| object.unit_reload)
    }

    /// TarCom `+0x2B4`, as `Mission_Guard @ 0x0041A5C0` reads it (`0x0041A822`).
    fn target(&mut self) -> bool {
        crate::sim::combat::target_present(
            self.sim.substrate.entities.attack_target_of(self.id),
            &self.sim.substrate.entities,
            &self.sim.terrain_objects,
        )
    }

    fn attack_bridge_unit(&mut self) {
        let entity = self.entity();
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let Some(unit) = house_nearest_bridge_unit(
            &self.sim.substrate.occupancy,
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.house_alliances,
            &self.sim.houses,
            self.sim.map.resolved_terrain.as_ref(),
            entity.owner(),
            [coord.x, coord.y, coord.z],
            self.rules.ra2(),
        ) else {
            return;
        };
        self.sim
            .assign_target_represented(
                self.id,
                Some(TargetKind::Entity(unit)),
                self.rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("aircraft dispatch");
        self.queue(MissionType::Attack);
    }

    fn in_air(&mut self) -> bool {
        let (entity, status) = self
            .sim
            .substrate
            .entities
            .get_with_status(self.id)
            .expect("aircraft dispatch");
        air_movement::is_high_flying(
            entity,
            status,
            self.sim.map.resolved_terrain.as_ref(),
            Some((self.rules, &self.sim.interner)),
        )
    }

    fn jitter(&mut self) -> i32 {
        self.sim.scenario_rng.next_range_u32_inclusive(
            0,
            crate::sim::mission::authority::RATE_EPILOGUE_JITTER_MAX_FRAMES,
        ) as i32
    }

    fn foot_guard(&mut self) -> i32 {
        let mission = self.current();
        mission_handlers::evaluate_foot_guard_cadence(
            self.sim,
            self.rules,
            self.id,
            mission,
            &mut self.ctx,
        )
        .delay()
    }

    fn foot_area_guard(&mut self) -> i32 {
        mission_handlers::evaluate_foot_area_guard(self.sim, self.id, self.rules, &mut self.ctx)
            .delay()
    }

    fn archive_target(&mut self) -> Option<TargetKind> {
        self.entity().archive_target()
    }

    /// Phobos' `enterIdleMode` answers `DockNowHeadingTo != nullptr` after
    /// `EnterIdleMode(false, true)`; the native pointer is Aircraft `+0x6CC`,
    /// VERA's [`TechnoAmmo::dock`](crate::sim::ammo::TechnoAmmo::dock).
    fn enter_idle_mode_result(&mut self) -> bool {
        crate::sim::aircraft::enter_idle_mode_for(
            self.sim,
            self.id,
            self.rules,
            &mut self.ctx.effects,
        );
        self.entity().ammo().and_then(|ammo| ammo.dock()).is_some()
    }

    fn alive(&mut self) -> bool {
        self.sim.substrate.entities.is_alive(self.id)
    }

    fn health(&mut self) -> i32 {
        self.sim
            .substrate
            .entities
            .health(self.id)
            .map_or(0, |hp| hp.current())
    }

    fn mission_status(&mut self) -> bool {
        self.sim
            .substrate
            .entities
            .mission(self.id)
            .is_some_and(|mission| mission.handler_state() != 0)
    }

    fn mark_hovering(&mut self) {
        if let Some(mission) = self.sim.substrate.entities.mission_mut(self.id) {
            mission.set_handler_state(1);
        }
    }

    fn clear_archive(&mut self) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity.set_archive_target(None);
        }
    }

    /// `TargetAndEstimateDamage(coords, ThreatType::Area)`: the Area Guard
    /// mask scanned around the archive instead of the aircraft's own Location.
    /// Phobos gates it on `!TargetingTimer.HasTimeLeft()` (`0x41A96C`), the
    /// native `TechnoClass+0x180/+0x188` timer behind
    /// [`PassiveScan::timer`](crate::sim::world::techno_ai::target_scan::PassiveScan::timer).
    fn area_target_around(&mut self, archive: TargetKind) -> bool {
        let now = self.sim.session.binary_frame();
        if self
            .sim
            .substrate
            .entities
            .passive_scan(self.id)
            .is_some_and(|scan| !scan.timer().due(now))
        {
            return false;
        }
        let Ok(coords) = crate::sim::movement::navcom::nav_target_coordinate(
            NavTargetRef::from(archive),
            Some(self.id),
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            Some((self.rules, &self.sim.interner)),
        ) else {
            return false;
        };
        let outcome = {
            // `TechnoClass::TargetAndEstimateDamage` is Retaliate_And_Scan:
            // it stamps the scan, draws the delay, arms Techno+0x180/+0x188
            // (`0x70982C`) and commits the pick. Calling greatest_threat
            // directly skipped the timer, so every update rescanned once the
            // old timer expired.
            let mut ctx = self.ctx.reborrow();
            super::target_scan::scan(
                self.sim,
                self.id,
                self.rules,
                crate::sim::combat::threat_range::ScanMission::AreaGuard,
                &mut ctx,
                Some([coords.x, coords.y, coords.z]),
            )
        };
        outcome
    }

    fn assign_archive(&mut self, archive: TargetKind) {
        self.sim.assign_aircraft_destination(
            self.id,
            Some(NavTargetRef::from(archive)),
            self.rules,
            &mut self.ctx.effects,
        );
    }

    /// Phobos `hoverOverArchive` (`0x41A8D4..0x41A967`): fly a sideways
    /// offset from the archive, its sign alternating with frame+id, four
    /// times the offset away from the aircraft. `Locomotor::Move_To` gets the
    /// point directly; the NavCom stays untouched.
    fn hover_archive(&mut self, archive: TargetKind) {
        let Ok(archive) = crate::sim::movement::navcom::nav_target_coordinate(
            NavTargetRef::from(archive),
            Some(self.id),
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            Some((self.rules, &self.sim.interner)),
        ) else {
            self.foot_area_guard();
            return;
        };
        let (location, rot, speed) = {
            let Some((entity, core)) = self.sim.substrate.entities.get_with_core(self.id) else {
                return;
            };
            let Some(object) = self.sim.interner.object_type(entity.type_ref(), self.rules) else {
                return;
            };
            let location =
                crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let rot = f64::from(core.body_facing().rot_per_frame() as i16) * std::f64::consts::TAU
                / 65536.0;
            let speed = f64::from(object.speed);
            (location, rot, speed)
        };
        let turning_radius = if rot.abs() > 1e-10 {
            speed / rot.abs()
        } else {
            0.0
        };
        let dx = f64::from(location.x) - f64::from(archive.x);
        let dy = f64::from(location.y) - f64::from(archive.y);
        let distance = (dx * dx + dy * dy).sqrt().max(1.0);
        let is_locked = distance < turning_radius;
        let sign = if self
            .sim
            .substrate
            .entities
            .last_fire_frame(self.id)
            .map_or(-1, |frame| frame.frame())
            .wrapping_add(self.id as i64)
            & 1
            == 1
        {
            turning_radius
        } else {
            -turning_radius
        };
        let ratio = sign / distance;
        let x = ((f64::from(archive.x) - ratio * dy) as i32 - location.x)
            .wrapping_mul(4)
            .wrapping_add(location.x);
        let y = ((f64::from(archive.y) + ratio * dx) as i32 - location.y)
            .wrapping_mul(4)
            .wrapping_add(location.y);
        crate::sim::world::fly_orders::aircraft_locomotor_move_to(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.sound_events,
            &self.sim.houses,
            self.sim.map.zone_grid.as_ref(),
            &self.sim.map.path_grid,
            &self.sim.map.resolved_terrain,
            self.sim.map.overlay_grid.as_ref(),
            self.id,
            crate::sim::components::DriveCoord { x, y, z: archive.z },
            self.rules,
        );
        // `0x41A95B`: `IsLocked` (`Aircraft+0x6D2`) is the hover's lock flag.
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity.mission_leaf.set_aircraft_action_latch(is_locked);
        }
    }
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::game_entity::GameEntity;

    /// Phobos `0x414DA8`: negative UnlandDamage crashes on the same update,
    /// before the four-frame damage gate. A positive value under the same
    /// parity would only take damage when the gate happens to line up.
    #[test]
    fn negative_unland_damage_crashes_outside_the_four_frame_gate() {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nExtendedAircraftMissions=yes\n\
                 ExtendedAircraftMissions.UnlandDamage=-1\n\
                 [AircraftTypes]\n0=ORCA\n\
                 [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\n\
                 ExtendedAircraftMissions=yes\n\
                 ExtendedAircraftMissions.UnlandDamage=-1\n",
            ),
            &IniFile::from_str(""),
        )
        .expect("unlandable aircraft rules");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(""),
        ));
        let mut sim = Simulation::new();
        let type_ref = sim.interner.intern("ORCA");
        let mut aircraft = GameEntity::test_default_of_category(
            1,
            "ORCA",
            "Americans",
            10,
            10,
            crate::map::entities::EntityCategory::Aircraft,
        );
        aircraft.set_type_ref_for_test(type_ref);
        aircraft.install_ammo_for_test(Some(TechnoAmmo::new(1)));
        aircraft.position.set_exact_z_leptons_for_test(Some(1000));
        sim.substrate.entities.insert(aircraft);
        // Frame 3 with UniqueID 1 and no LastFireBulletFrame gives
        // (3 - 0xFFFFFFFF + 1) & 3 == 1: the positive branch would skip this
        // update, the negative branch may not.
        sim.session.set_binary_frame_for_test(3);
        aircraft_unlandable_damage(&mut sim, 1, &rules, &mut ObjectAiCtx::default());
        assert!(
            sim.substrate
                .entities
                .get(1)
                .is_some_and(|entity| entity.crash.is_crashing()),
            "a negative UnlandDamage crashes at once"
        );
    }

    /// `0x0041BBD0`: a cached dock is only kept when its `Receive_Radio(0x0F,
    /// me)` answers ROGER. If it refuses, the cache is cleared and the type's
    /// `Dock=` scan must pick another dock; the former no-validation shortcut
    /// kept the stale dock and skipped UnlandDamage.
    #[test]
    fn cached_dock_is_revalidated_and_replaced_after_a_refused_can_load() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::ammo::TechnoAmmo;
        use crate::sim::combat::Health;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::house_state::HouseState;
        use crate::sim::radio::Contacts;

        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nExtendedAircraftMissions=yes\n\
                 [AircraftTypes]\n0=ORCA\n\
                 [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\nDock=GAAIRC\n\
                 ExtendedAircraftMissions=yes\nExtendedAircraftMissions.UnlandDamage=0\n\
                 [BuildingTypes]\n0=GAAIRC\n\
                 [GAAIRC]\nStrength=100\nHelipad=yes\nNumberOfDocks=1\n",
            ),
            &IniFile::from_str(""),
        )
        .expect("revalidation rules");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(""),
        ));
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let orca = sim.interner.intern("ORCA");
        let gaairc = sim.interner.intern("GAAIRC");

        let (mut aircraft, mut hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            owner,
            Health::new(150),
            orca,
            EntityCategory::Aircraft,
            0,
            5,
            true,
        );
        let lifecycle = hot.status_mut_for_test().lifecycle_mut_for_test();
        lifecycle.set_object_alive_for_test(true);
        lifecycle.set_in_limbo_for_test(false);
        aircraft.install_ammo_for_test(Some(TechnoAmmo::new(1)));
        aircraft.position.set_exact_z_leptons_for_test(Some(1000));
        sim.substrate
            .entities
            .insert_with_hot_for_test(aircraft, hot);
        sim.substrate.set_aircraft_dock(1, Some(2));

        for (id, rx) in [(2_u64, 5_u16), (3_u64, 15_u16)] {
            let (mut dock, mut hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                10,
                0,
                0,
                owner,
                Health::new(100),
                gaairc,
                EntityCategory::Structure,
                0,
                5,
                true,
            );
            let lifecycle = hot.status_mut_for_test().lifecycle_mut_for_test();
            lifecycle.set_object_alive_for_test(true);
            lifecycle.set_in_limbo_for_test(false);
            dock.seldom.type_facts.set_foundation_for_test("2x2".into());
            dock.position.set_exact_z_leptons_for_test(Some(0));
            dock.set_building_online_for_test(true);
            *dock.seldom.radio_contacts = Contacts::with_capacity(1);
            sim.substrate.entities.insert_with_hot_for_test(dock, hot);
        }
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(99)
            .unwrap();
        let house = sim
            .houses
            .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, true, 0, 1));
        house
            .base_projection_mut()
            .replace_buildings_for_test(vec![2, 3]);
        house
            .tracking_mut_for_test()
            .set_owned_for_test(EntityCategory::Structure, gaairc, 2);

        aircraft_unlandable_damage(&mut sim, 1, &rules, &mut ObjectAiCtx::default());
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .ammo()
                .and_then(|ammo| ammo.dock()),
            Some(3),
            "the stale dock must be replaced by the next dock that answers CAN_LOAD"
        );
    }

    /// `0x414F47` (`!extendedMissions && !unknown_bool_6B3`): the stock
    /// UnlandDamage dock query is suppressed while the inherited Foot+6B3
    /// idle-entry latch is set, so a live dock must not prevent the damage.
    #[test]
    fn stock_unland_damage_ignores_a_dock_while_the_idle_entry_latch_is_set() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::ammo::TechnoAmmo;
        use crate::sim::combat::Health;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::house_state::HouseState;
        use crate::sim::radio::Contacts;

        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nExtendedAircraftMissions=no\n\
                 ExtendedAircraftMissions.UnlandDamage=1\n\
                 [AircraftTypes]\n0=ORCA\n\
                 [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\nDock=GAAIRC\n\
                 [BuildingTypes]\n0=GAAIRC\n\
                 [GAAIRC]\nStrength=100\nHelipad=yes\nNumberOfDocks=1\n",
            ),
            &IniFile::from_str(""),
        )
        .expect("stock latch rules");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(""),
        ));
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let orca = sim.interner.intern("ORCA");
        let gaairc = sim.interner.intern("GAAIRC");

        let (mut aircraft, mut hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            owner,
            Health::new(150),
            orca,
            EntityCategory::Aircraft,
            0,
            5,
            true,
        );
        let lifecycle = hot.status_mut_for_test().lifecycle_mut_for_test();
        lifecycle.set_object_alive_for_test(true);
        lifecycle.set_in_limbo_for_test(false);
        aircraft.install_ammo_for_test(Some(TechnoAmmo::new(1)));
        aircraft.mission_leaf.set_foot_idle_entry_latch(1);
        aircraft.position.set_exact_z_leptons_for_test(Some(1000));
        sim.substrate
            .entities
            .insert_with_hot_for_test(aircraft, hot);

        let (mut dock, mut hot) = GameEntity::new_at_frame_zero_for_test(
            2,
            5,
            10,
            0,
            0,
            owner,
            Health::new(100),
            gaairc,
            EntityCategory::Structure,
            0,
            5,
            true,
        );
        let lifecycle = hot.status_mut_for_test().lifecycle_mut_for_test();
        lifecycle.set_object_alive_for_test(true);
        lifecycle.set_in_limbo_for_test(false);
        dock.seldom.type_facts.set_foundation_for_test("2x2".into());
        dock.position.set_exact_z_leptons_for_test(Some(0));
        dock.set_building_online_for_test(true);
        *dock.seldom.radio_contacts = Contacts::with_capacity(1);
        sim.substrate.entities.insert_with_hot_for_test(dock, hot);
        let house = sim
            .houses
            .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, true, 0, 1));
        house
            .base_projection_mut()
            .replace_buildings_for_test(vec![2]);
        house
            .tracking_mut_for_test()
            .set_owned_for_test(EntityCategory::Structure, gaairc, 1);
        sim.session.set_binary_frame_for_test(3);

        aircraft_unlandable_damage(&mut sim, 1, &rules, &mut ObjectAiCtx::default());
        assert!(
            sim.substrate
                .entities
                .health(1)
                .is_some_and(|hp| hp.current() < 150),
            "Foot+6B3 must suppress the stock dock query and let the damage land"
        );
    }

    /// `0x70982C`: TargetAndEstimateDamage stamps and arms the targeting
    /// timer. The old Area Guard path called greatest_threat directly and
    /// left the timer expired, so it rescanned every update.
    #[test]
    fn area_guard_scan_arms_the_targeting_timer() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::game_entity::GameEntity;

        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nGuardAreaTargetingDelay=36\n\
                 [AircraftTypes]\n0=ORCA\n\
                 [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\n\
                 [BuildingTypes]\n0=TESTBUILD\n\
                 [TESTBUILD]\nStrength=500\n",
            ),
            &IniFile::from_str(""),
        )
        .expect("guard rules");
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(""),
        ));
        let mut sim = Simulation::new();
        let aircraft_type = sim.interner.intern("ORCA");
        let building_type = sim.interner.intern("TESTBUILD");
        let mut aircraft = GameEntity::test_default_of_category(
            1,
            "ORCA",
            "Americans",
            5,
            5,
            EntityCategory::Aircraft,
        );
        aircraft.set_type_ref_for_test(aircraft_type);
        aircraft.position.set_exact_z_leptons_for_test(Some(1000));
        let mut archive = GameEntity::test_default_of_category(
            2,
            "TESTBUILD",
            "Russians",
            10,
            10,
            EntityCategory::Structure,
        );
        archive.set_type_ref_for_test(building_type);
        sim.substrate.entities.insert(aircraft);
        sim.substrate.entities.insert(archive);
        sim.session.set_binary_frame_for_test(100);
        if let Some(scan) = sim.substrate.entities.passive_scan_mut_for_test(1) {
            scan.timer_mut_for_test().clear();
        }
        let mut guard = WorldGuard {
            sim: &mut sim,
            id: 1,
            rules: &rules,
            ctx: ObjectAiCtx::default(),
        };
        let found = guard.area_target_around(TargetKind::Entity(2));
        assert!(!found, "the fixture has no acquirable target");
        drop(guard);
        assert!(
            !sim.substrate
                .entities
                .passive_scan(1)
                .unwrap()
                .timer()
                .due(100),
            "the scan armed the timer at 100"
        );
        let after_first_scan = sim.scenario_rng.state();
        let mut guard = WorldGuard {
            sim: &mut sim,
            id: 1,
            rules: &rules,
            ctx: ObjectAiCtx::default(),
        };
        assert!(
            !guard.area_target_around(TargetKind::Entity(2)),
            "the armed timer suppresses a second scan"
        );
        drop(guard);
        assert_eq!(
            sim.scenario_rng.state(),
            after_first_scan,
            "the suppressed scan draws no jitter"
        );
    }
}
