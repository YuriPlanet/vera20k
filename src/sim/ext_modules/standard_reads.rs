//! Host-selected `StandardPlayer` read view for a bot seat.
//!
//! Unlike [`super::client_reads`], which is the presentation's per-client view,
//! this gate is fixed to the seat's simulation vision. It never reads client
//! unit-fog caches. The seat sees its own objects and state, public house/type
//! and global data, whatever simulation vision shows it (allies, disguise,
//! cloak, explored cells and shroud gaps), and nothing that belongs only to the
//! simulation (modifiers, triggers, tags, bot metadata, private variables).

use vera20k_wasm_ext::{
    Clause, ClauseSubject, FindPage, Invalid, NAME_TECHNO_TYPE, Op, Query, SCOPE_OBJECTS, Status,
    Visibility, property_id, property_name,
};

use super::client_reads::{
    HIDDEN, OWN_CELL, PUBLIC_CELL, PUBLIC_HOUSE, SEEN_OBJECT, SEEN_PROJECTILE, SIM_CELL, SIM_HOUSE,
    SIM_OBJECT, SIM_PROJECTILE, SIM_SCOPES,
};
use super::vars::FIRST_DECLARED_VAR;
use super::{
    ReadGate, Reader, Ref, View, decode_ref, house_ref, techno_type, type_ref,
};
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::HotStatus;
use crate::sim::game_entity::{GameEntity, GameEntityRuntime};
use crate::sim::intern::InternedId;
use crate::sim::projectile::Projectile;
use crate::sim::world::{Simulation, object_seen_by};

/// A seat's read-only view of the simulation for one host call.
#[derive(Clone, Copy)]
pub(super) struct StandardSeatView<'a> {
    sim: &'a Simulation,
    rules: &'a RuleSet,
    pub(super) index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    Unseen,
    AsItself,
    Disguised { worn: Option<u32>, house: usize },
}

impl<'a> StandardSeatView<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        rules: &'a RuleSet,
        index: usize,
    ) -> Option<Self> {
        sim.houses().order().get(index)?;
        Some(Self { sim, rules, index })
    }

    fn house(&self) -> InternedId {
        self.sim.houses().order()[self.index]
    }

    pub(super) fn own_view(&self) -> View {
        View {
            house: Some(self.index),
            object: None,
            placing: None,
        }
    }

    fn reader(&self) -> Reader<'_> {
        Reader {
            playfield_bounds: self.sim.playfield_bounds(),
            object_placement_scope_depth: self.sim.object_placement_scope_depth(),
            occupancy: self.sim.occupancy(),
            raw_occupation: self.sim.raw_cell_occupation(),
            entities: self.sim.entities(),
            spawn_managers: self.sim.spawn_managers(),
            miners: self.sim.miners(),
            bombs: self.sim.bombs(),
            voxel_anims: self.sim.voxel_anims(),
            interner: self.sim.interner(),
            type_tech_levels: self.sim.type_tech_levels(),
            production: self.sim.production(),
            terrain_objects: self.sim.terrain_objects(),
            session: self.sim.session(),
            debug_tools: self.sim.debug_tools(),
            fog: self.sim.fog(),
            alliances: self.sim.house_alliances(),
            projectiles: self.sim.projectiles(),
            logic: self.sim.logic(),
            active_wave_links: self.sim.active_wave_links(),
            teams: self.sim.team_script_vm(),
            houses: self.sim.houses(),
            resolved_terrain: self.sim.resolved_terrain(),
            overlay_grid: self.sim.overlay_grid(),
            zone_grid: self.sim.zone_grid(),
            power_states: self.sim.power_states(),
            super_weapons: self.sim.super_weapons(),
            lightning_storm: self.sim.lightning_storm(),
            triggers: self.sim.trigger_runtime(),
            ext_modules: self.sim.ext_modules(),
            rules: self.rules,
            overlay_registry: Some(self.rules.overlay_registry()),
            gate: None,
        }
    }

    fn cell_in_sight(&self, x: u16, y: u16) -> bool {
        self.sim
            .fog()
            .simulation_sight(self.house())
            .shows_objects_at(
                x,
                y,
                self.sim.effective_fog_of_war(Some(self.house())),
                self.sim.resolved_terrain(),
            )
    }

    fn cell_listed(&self, x: u16, y: u16) -> bool {
        // Map geometry is public. `Revealed` is the per-seat exploration
        // question; it and the other own viewpoint cell properties are
        // gated per property in `cell_read` (dynamic state stays hidden
        // unless the cell is in simulation sight).
        self.sim
            .resolved_terrain()
            .is_none_or(|terrain| terrain.cell(x, y).is_some())
    }

    fn mutually_allied(&self, a: InternedId, b: InternedId) -> bool {
        let alliances = self.sim.house_alliances();
        alliances.is_allied(self.sim.interner(), a, b)
            && alliances.is_allied(self.sim.interner(), b, a)
    }

    fn sight(&self, entity: &GameEntity, status: HotStatus) -> Sight {
        let viewer = self.house();
        if !object_seen_by(
            self.sim.interner(),
            self.sim.session(),
            self.sim.houses(),
            self.sim.fog().simulation_sight(viewer),
            self.sim.house_alliances(),
            self.sim.resolved_terrain(),
            self.rules,
            entity,
            status,
        ) {
            return Sight::Unseen;
        }
        let disguised = matches!(entity.category(), EntityCategory::Infantry | EntityCategory::Unit)
            && entity.is_disguised_to(
                viewer,
                Some(self.sim.fog()),
                Some(self.sim.house_alliances()),
                self.sim.interner(),
            );
        if !disguised {
            return Sight::AsItself;
        }
        let Some(house) = entity
            .disguise_house(true, Some(viewer), false)
            .and_then(|house| self.sim.houses().index_of(house))
        else {
            return Sight::Unseen;
        };
        match self.sim.forced_disguise_type(entity.stable_id(), self.rules) {
            None => Sight::Disguised { worn: None, house },
            Some(worn) => match self.sim.interner().type_handle(worn, self.rules) {
                Some(handle) => Sight::Disguised {
                    worn: Some(handle.0),
                    house,
                },
                None => Sight::Unseen,
            },
        }
    }

    fn object_exists(&self, entity: &GameEntity, status: HotStatus) -> bool {
        self.house() == entity.owner() || self.sight(entity, status) != Sight::Unseen
    }

    fn projectile_exists(&self, projectile: &Projectile) -> bool {
        let owner = self
            .sim
            .entities()
            .get(projectile.source_id())
            .map(GameEntity::owner);
        if let Some(owner) = owner
            && (owner == self.house()
                || self
                    .sim
                    .house_alliances()
                    .is_allied(self.sim.interner(), self.house(), owner))
        {
            return true;
        }
        let position = projectile.position();
        match (
            u16::try_from(position.x / 256),
            u16::try_from(position.y / 256),
        ) {
            (Ok(x), Ok(y)) => self.cell_in_sight(x, y),
            _ => false,
        }
    }

    pub(super) fn sees_object_id(&self, id: u64) -> bool {
        match self.sim.entities().get_with_status(id) {
            Some((entity, status)) => self.object_exists(entity, status),
            None => self
                .sim
                .projectiles()
                .get(id)
                .is_some_and(|projectile| self.projectile_exists(projectile)),
        }
    }

    pub(super) fn sees_object(&self, reference: i64) -> bool {
        match decode_ref(reference) {
            Ok(Some(Ref::Object(id))) => self.sees_object_id(id),
            _ => false,
        }
    }

    /// A direct `get`, or a filter clause read for this seat.
    pub(super) fn get(&self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        self.read_gated(reference, prop, self.own_view())
    }

    pub(super) fn read_gated(
        &self,
        reference: i64,
        prop: i32,
        at: View,
    ) -> Result<(i64, Status), Invalid> {
        let reader = self.reader();
        let name = property_name(prop).unwrap_or_default();
        let Some(target) = decode_ref(reference)? else {
            return Ok((0, Status::Gone));
        };
        let sim = self.sim;
        Ok(match target {
            Ref::Object(id) => {
                if let Some((entity, status)) = sim.entities().get_with_status(id) {
                    return self.object_read(entity, status, reference, prop, name, at);
                }
                if let Some(projectile) = sim.projectiles().get(id) {
                    let own = sim
                        .entities()
                        .get(projectile.source_id())
                        .is_some_and(|source| source.owner() == self.house());
                    if !own && !self.projectile_exists(projectile) {
                        return Ok((0, Status::Gone));
                    }
                    return Ok(
                        if SIM_PROJECTILE.contains(&name)
                            || !own && !SEEN_PROJECTILE.contains(&name)
                        {
                            HIDDEN
                        } else {
                            reader.read_in(reference, prop, at)?
                        },
                    );
                }
                // Module trigger/modifier handles share this reference space.
                // StandardPlayer treats every non-entity/non-projectile object
                // reference as absent, without an existence-revealing HIDDEN.
                (0, Status::Gone)
            }
            Ref::House(index) => {
                if sim.houses().order().get(index).is_none() {
                    (0, Status::Gone)
                } else if PUBLIC_HOUSE.contains(&name) {
                    reader.read_in(reference, prop, at)?
                } else if SIM_HOUSE.contains(&name) || self.index != index {
                    HIDDEN
                } else if let Some(answer) = self.factory_read(None, name) {
                    answer
                } else {
                    reader.read_in(reference, prop, at)?
                }
            }
            Ref::SuperWeapon { house, .. } if house == self.index => {
                reader.read_in(reference, prop, at)?
            }
            Ref::SuperWeapon { .. } => HIDDEN,
            Ref::Type { kind: NAME_TECHNO_TYPE, id } if name == "BuildCost" => {
                // Cost is quoted for the authenticated seat, not a guest's
                // requested viewpoint. It uses the same native owner
                // calculation as production; no payment or refund occurs.
                let object = i32::try_from(id).ok().and_then(|id| techno_type(self.rules, id));
                object.map_or((0, Status::NotFound), |object| {
                    (i64::from(sim.cost_of(self.house(), object, self.rules)), Status::Ok)
                })
            }
            Ref::Type { .. } | Ref::Global => reader.read_in(reference, prop, at)?,
            Ref::Cell { x, y } => self.cell_read((x, y), reference, prop, name, at)?,
            Ref::Waypoint(number) => match reader.waypoint_cell(number) {
                Some(cell) => self.cell_read(cell, reference, prop, name, at)?,
                None => (0, Status::NotFound),
            },
        })
    }

    fn object_read(
        &self,
        entity: &GameEntity,
        status: HotStatus,
        reference: i64,
        prop: i32,
        name: &str,
        at: View,
    ) -> Result<(i64, Status), Invalid> {
        let own = self.house() == entity.owner();
        let seen = if own {
            Sight::AsItself
        } else {
            self.sight(entity, status)
        };
        if seen == Sight::Unseen {
            return Ok((0, Status::Gone));
        }
        if name == "VisibleBombAttachment" {
            // Do not read the raw registry or local/campaign player mask.
            // This is exactly one house's last native visibility sample
            // on an already observable, active carrier. Absent and
            // non-visible attachments both produce zero. No planter,
            // fuse, weapon or true disguise identity is exposed.
            let visible = status.is_active() && crate::sim::bomb::bomb_seen_by(
                self.sim.entities(), self.sim.bombs(), self.sim.houses(),
                entity.stable_id(), self.house(),
            );
            return Ok((i64::from(visible), Status::Ok));
        }
        if name == "CanEnter" {
            // The entry click of the query's own viewpoint object.
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            return Ok(self
                .sim
                .module_entry_context(self.house(), actor, entity.stable_id(), self.rules)
                .map_or((0, Status::Gone), |enters| (i64::from(enters), Status::Ok)));
        }
        if own
            && status.is_active()
            && entity.category() == EntityCategory::Structure
            && let Some(answer) = self.factory_read(Some(entity.stable_id()), name)
        {
            return Ok(answer);
        }
        if name == "Selected" || name == "ControlGroup" {
            return Ok(HIDDEN);
        }
        // `Relation` is a viewpoint property of the owner the seat sees.
        // For a disguised object that is the disguise's house, so the answer
        // cannot reveal the actual owner behind it.
        if name == "Relation" {
            let owner = match seen {
                Sight::AsItself => entity.owner(),
                Sight::Disguised { house, .. } => self
                    .sim
                    .houses()
                    .order()
                    .get(house)
                    .copied()
                    .unwrap_or_else(|| entity.owner()),
                Sight::Unseen => return Ok((0, Status::Gone)),
            };
            return Ok(self.reader().relation(owner, at));
        }
        // `Visible` is a public viewpoint question about a currently seen
        // object (the host reader answers it through `simulation_sight`);
        // every other non-owner property follows the normal seen allowlist.
        if SIM_OBJECT.contains(&name)
            || !own && name != "Visible" && !SEEN_OBJECT.contains(&name)
        {
            return Ok(HIDDEN);
        }
        let reader = self.reader();
        if name == "NearbyEnemyCount" {
            let count = reader.nearby_enemy_count(entity, |other, other_status| {
                match self.sight(other, other_status) {
                    Sight::Unseen => None,
                    Sight::AsItself => Some(other.owner()),
                    Sight::Disguised { house, .. } => {
                        self.sim.houses().order().get(house).copied()
                    }
                }
            });
            return Ok((count, Status::Ok));
        }
        let Sight::Disguised { worn, house } = seen else {
            return reader.read_in(reference, prop, at);
        };
        let worn = worn.map(|id| type_ref(NAME_TECHNO_TYPE, id));
        Ok(match (name, worn) {
            ("ImageOverride", _) => (0, Status::Ok),
            ("Owner", _) => (house_ref(house), Status::Ok),
            ("Type", Some(worn)) => (worn, Status::Ok),
            ("Category" | "Strength", Some(worn)) => reader.read_in(worn, prop, at)?,
            ("Health", Some(worn)) => {
                let percent = property_id("HealthPercent")
                    .map_or(Ok((0, Status::Unsupported)), |p| {
                        reader.read_in(reference, p, at)
                    })?;
                let strength = property_id("Strength").map_or(Ok((0, Status::Unsupported)), |p| {
                    reader.read_in(worn, p, at)
                })?;
                match (percent, strength) {
                    ((percent, Status::Ok), (strength, Status::Ok)) => {
                        (percent * strength / 100, Status::Ok)
                    }
                    ((_, Status::Ok), (_, status)) | ((_, status), _) => (0, status),
                }
            }
            _ => reader.read_in(reference, prop, at)?,
        })
    }

    /// The seat's exact production records: its house's, or with `building`
    /// that building's. The three kinds of record never stand in for each
    /// other. `None` for a name read elsewhere.
    fn factory_read(&self, building: Option<u64>, name: &str) -> Option<(i64, Status)> {
        use crate::sim::production::FactoryHolder;
        let (sim, owner) = (self.sim, self.house());
        let production = sim.production();
        let yes = |value: bool| Some((i64::from(value), Status::Ok));
        match (name, building) {
            ("PerFactoryQueues", None) => return yes(self.rules.general.per_factory_queues),
            ("UsesPerFactoryQueues", None) => {
                return yes(sim.uses_per_factory_commands(self.rules, owner));
            }
            ("IsPrimaryFactory", Some(id)) => return yes(production.is_primary_factory(id)),
            _ => {}
        }
        let (holder, category, field) = if let Some(field) = name.strip_prefix("NativeFactory.") {
            (FactoryHolder::Building(building?), None, field)
        } else {
            let (kind, field) = name.strip_prefix("Factory.")?.split_once('.')?;
            let category = super::props::factory_category(kind)?;
            let holder = match building {
                Some(id) => FactoryHolder::PlayerBuilding(id, category),
                // The house's own four are the ones any module reads.
                None if matches!(field, "Type" | "Progress" | "Ready" | "Queued") => return None,
                None => FactoryHolder::House(owner, category),
            };
            (holder, Some(category), field)
        };
        if field == "Waiting" {
            // Demands for this building alone; a shared one is not counted.
            let id = building?;
            let count = production.demands().iter().filter(|demand| {
                demand.owner() == owner && Some(demand.category()) == category
                    && demand.scope() == [id]
            });
            return Some((count.count() as i64, Status::Ok));
        }
        let factory = production.factories().factory(holder).filter(|factory| {
            factory.owner() == owner && category.is_none_or(|kind| factory.category() == kind)
        });
        if field == "Exists" {
            return yes(factory.is_some());
        }
        let Some(factory) = factory else {
            return Some((0, Status::NotFound));
        };
        let view = factory.view();
        match field {
            "Generation" => Some(
                i64::try_from(view.construction_order())
                    .map_or((0, Status::Unsupported), |order| (order, Status::Ok)),
            ),
            "BalanceOwed" => Some((i64::from(factory.balance()), Status::Ok)),
            "Suspended" => yes(factory.suspended()),
            "OnHold" => yes(factory.on_hold()),
            _ => Some(self.reader().factory_field(&view, field)),
        }
    }

    fn cell_read(
        &self,
        (x, y): (u16, u16),
        reference: i64,
        prop: i32,
        name: &str,
        at: View,
    ) -> Result<(i64, Status), Invalid> {
        let reader = self.reader();
        if PUBLIC_CELL.contains(&name) || name.starts_with("Zone.") {
            return reader.read_in(reference, prop, at);
        }
        let on_map = self
            .sim
            .resolved_terrain()
            .is_none_or(|terrain| terrain.cell(x, y).is_some());
        if !on_map {
            return Ok((0, Status::NotFound));
        }
        let readable = if SIM_CELL.contains(&name) {
            false
        } else if OWN_CELL.contains(&name) {
            true
        } else {
            self.cell_in_sight(x, y)
        };
        if readable {
            reader.read_in(reference, prop, at)
        } else {
            Ok(HIDDEN)
        }
    }

    pub(super) fn var_get(&self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        let answer = self.reader().read_var(scope, var)?;
        let sim = self.sim;
        let visibility = if var < FIRST_DECLARED_VAR {
            Visibility::Private
        } else {
            sim.ext_modules()
                .vars()
                .visibility(var)
                .unwrap_or(Visibility::Private)
        };
        let me = self.house();
        let shared = |holder: InternedId| {
            me == holder || visibility != Visibility::Private && self.mutually_allied(me, holder)
        };
        let readable = match decode_ref(scope)? {
            Some(Ref::House(index)) => {
                visibility == Visibility::Public
                    || sim
                        .houses()
                        .order()
                        .get(index)
                        .is_some_and(|&house| shared(house))
            }
            Some(Ref::Object(id)) => {
                let Some((entity, status)) = sim.entities().get_with_status(id) else {
                    return Ok((0, Status::Gone));
                };
                // Public describes the value, not the existence of its holder.
                // Hidden and absent object references must both answer Gone.
                if !self.object_exists(entity, status) {
                    return Ok((0, Status::Gone));
                }
                visibility == Visibility::Public
                    || shared(entity.owner())
                    || visibility == Visibility::InSight
            }
            _ => visibility == Visibility::Public,
        };
        Ok(if readable { answer } else { HIDDEN })
    }

    pub(super) fn find(
        &self,
        query: &Query,
        cap: usize,
    ) -> Result<(FindPage, Status), Invalid> {
        if SIM_SCOPES.contains(&query.scope) {
            return Ok((FindPage::default(), Status::Refused));
        }
        let mut query = query.clone();
        // An own object may stand as the viewpoint; anything else reads for
        // the seat's house.
        let own_object = matches!(decode_ref(query.viewpoint), Ok(Some(Ref::Object(id)))
            if self.sim.entities().get_with_status(id).is_some_and(|(entity, status)|
                entity.owner() == self.house() && status.is_active()));
        if !own_object {
            query.viewpoint = house_ref(self.index);
        }
        if query.scope == SCOPE_OBJECTS && seen_filters(self, &mut query)?.is_some() {
            return Ok((FindPage::default(), Status::Gone));
        }
        let mut reader = self.reader();
        reader.gate = Some(self);
        reader.find(&query, cap)
    }
}

impl ReadGate for StandardSeatView<'_> {
    fn lists(&self, reference: i64) -> bool {
        match decode_ref(reference) {
            Ok(Some(Ref::Object(_))) => self.sees_object(reference),
            Ok(Some(Ref::Cell { x, y })) => self.cell_listed(x, y),
            Ok(Some(Ref::SuperWeapon { house, .. })) => self.index == house,
            _ => false,
        }
    }

    fn clause_read(&self, reference: i64, prop: i32, view: View) -> Result<(i64, Status), Invalid> {
        self.read_gated(reference, prop, view)
    }

    fn clause_var(&self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        self.var_get(scope, var)
    }
}

/// Turn an objects query's `owner` and `type` into clauses read through the
/// seat gate, as the client query is rewritten. `Some` at the caller means the
/// owner house reference is gone (an empty page, `Gone`).
fn seen_filters(
    view: &StandardSeatView<'_>,
    query: &mut Query,
) -> Result<Option<()>, Invalid> {
    if query.type_ref != 0 {
        let techno = match decode_ref(query.type_ref)? {
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            }) => i32::try_from(id).is_ok_and(|id| techno_type(view.rules, id).is_some()),
            _ => false,
        };
        if !techno {
            return Err(Invalid(format!(
                "{:#x} is not a TechnoType for an Objects query",
                query.type_ref
            )));
        }
    }
    match decode_ref(query.owner)? {
        None => {}
        Some(Ref::House(index)) if index < view.sim.houses().order().len() => {}
        Some(Ref::House(_)) => return Ok(Some(())),
        Some(_) => {
            return Err(Invalid(format!(
                "{:#x} is not a house reference",
                query.owner
            )));
        }
    }
    let clause = |name: &str, value: i64| {
        property_id(name).map(|prop| Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        })
    };
    let mut clauses: Vec<Clause> = [("Owner", query.owner), ("Type", query.type_ref)]
        .into_iter()
        .filter(|&(_, value)| value != 0)
        .filter_map(|(name, value)| clause(name, value))
        .collect();
    clauses.append(&mut query.clauses);
    query.clauses = clauses;
    query.owner = 0;
    query.type_ref = 0;
    Ok(None)
}

#[cfg(all(test, tests_sim_ext))]
#[path = "standard_reads_tests.rs"]
mod tests;
