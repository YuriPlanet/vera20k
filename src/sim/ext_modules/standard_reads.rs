//! Host-selected `StandardPlayer` read view for a bot seat.
//!
//! Unlike [`super::client_reads`], which is the presentation's per-client view,
//! this gate is fixed to the seat's simulation vision. It never reads client
//! unit-fog caches. The seat sees its own objects and state, public house/type
//! and global data, whatever simulation vision shows it (allies, disguise,
//! cloak, explored cells and shroud gaps), and nothing that belongs only to the
//! simulation (modifiers, triggers, tags, bot metadata, private variables).

use vera20k_wasm_ext::{
    Clause, ClauseSubject, FindPage, Invalid, NAME_SUPER_WEAPON, NAME_TECHNO_TYPE, NAME_WARHEAD, Op, Query, SCOPE_OBJECTS, Status,
    Visibility, property_id, property_name,
};

use super::client_reads::{
    HIDDEN, OWN_CELL, PUBLIC_CELL, PUBLIC_HOUSE, SEEN_OBJECT, SEEN_PROJECTILE, SIM_CELL, SIM_HOUSE,
    SIM_OBJECT, SIM_PROJECTILE, SIM_SCOPES,
};
use super::vars::FIRST_DECLARED_VAR;
use super::{
    ReadGate, Reader, Ref, View, cell_ref, decode_ref, house_ref, techno_type, type_ref,
};
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::HotStatus;
use crate::sim::game_entity::{GameEntity, GameEntityRuntime};
use crate::sim::intern::InternedId;
use crate::sim::projectile::Projectile;
use crate::sim::teams::{TeamRoster, TeamView};
use crate::sim::world::{Simulation, entity_object_type, object_seen_by};
use std::cell::OnceCell;
use std::collections::BTreeMap;

/// A seat's read-only view of the simulation for one host call.
#[derive(Clone, Copy)]
pub(super) struct StandardSeatView<'a> {
    sim: &'a Simulation,
    rules: &'a RuleSet,
    pub(super) index: usize,
    batch: Option<&'a BatchReadIndex>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    Unseen,
    AsItself,
    Disguised { worn: Option<u32>, house: usize },
}

impl Sight {
    /// The house a disguise is reported as, if its index still names a
    /// registered house. A broken disguise index is never the real owner.
    fn disguised_house(self, sim: &Simulation) -> Option<InternedId> {
        match self {
            Sight::Disguised { house, .. } => sim.houses().order().get(house).copied(),
            _ => None,
        }
    }

    /// This sight with an invalid disguise house reduced to `Unseen`, so
    /// every read and listing fails closed instead of falling back to the
    /// real owner.
    fn normalized(self, sim: &Simulation) -> Self {
        match self {
            Sight::Disguised { .. } if self.disguised_house(sim).is_none() => Sight::Unseen,
            other => other,
        }
    }
}
/// Public incoming-shot projection row for one own target. Mirrors native
/// `IncomingShot` fields after this seat's public projectile/source/impact gate.
#[derive(Clone, Copy)]
struct IncomingShotRow {
    projectile_id: u64,
    source_id: u64,
    aim: (i32, i32),
    frames: u32,
    homing: bool,
    warhead_ref: Option<i64>,
    damage: i32,
}

/// For one immutable seat query or one synchronous StandardPlayer callback.
/// No frame-global or persisted cache. The optional callback binding rejects a
/// different frame/seat/house; a different Host has a fresh index. Bounded by
/// number of distinct *lawful* keys, not raw hidden
/// candidates. If the bound is exceeded, use the exact streaming read instead
/// of interpreting a truncated index as an empty result.
const MAX_BATCH_KEYS: usize = 4096;

#[derive(Default)]
pub struct BatchReadIndex {
    scope: OnceCell<(u32, usize, InternedId)>,
    rules_digest: OnceCell<i64>,
    incoming: OnceCell<Option<BTreeMap<u64, IncomingShotSummary>>>,
    gas: OnceCell<Option<BTreeMap<(u16, u16), i32>>>,
    psychic_sites: OnceCell<Vec<(crate::sim::components::DriveCoord, i32)>>,
}

impl BatchReadIndex {
    fn accepts(&self, view: &StandardSeatView<'_>) -> bool {
        let scope = (view.sim.session().binary_frame(), view.index, view.house());
        *self.scope.get_or_init(|| scope) == scope
    }

    #[cfg(test)]
    pub(super) fn initialized(&self) -> (bool, bool, bool) {
        (self.incoming.get().is_some(), self.gas.get().is_some(),
            self.rules_digest.get().is_some())
    }
}

#[derive(Clone, Copy, Default)]
struct IncomingShotSummary {
    count: usize,
    primary: Option<IncomingShotRow>,
}

impl IncomingShotSummary {
    fn push(&mut self, row: IncomingShotRow) {
        self.count += 1;
        if self.primary.is_none_or(|first|
            (row.frames, row.projectile_id) < (first.frames, first.projectile_id))
        {
            self.primary = Some(row);
        }
    }
}

/// Native `own_repair_bay_available(actor, bay)` predicate for one own bay:
/// own, live, out-of-limbo, healthy `UnitRepair=` structure, not
/// constructing/Selling, with radio slot 0 free or already assigned to this
/// actor. Shared by the own-actor availability and visit-availability queries.
fn repair_bay_available_for(
    sim: &Simulation,
    rules: &RuleSet,
    house: InternedId,
    actor: u64,
    bay_id: u64,
    bay: &GameEntity,
) -> bool {
    if bay.owner() != house
        || !sim.entities().is_alive(bay_id)
        || sim.entities().in_limbo(bay_id)
    {
        return false;
    }
    let Some(hot) = sim.entities().hot_of(bay_id) else {
        return false;
    };
    if hot.health().current() <= 0 {
        return false;
    }
    let Some(object) = entity_object_type(sim.interner(), bay, rules) else {
        return false;
    };
    if !object.unit_repair
        || bay.in_construction_bstate()
        || matches!(
            hot.mission().effective().known(),
            Some(crate::sim::mission::MissionType::Selling)
        )
    {
        return false;
    }
    bay.seldom
        .radio_contacts
        .slot(0)
        .is_none_or(|assigned| assigned == actor)
}
/// Native local entry admission for a bunker / repair bay: the actor's
/// current cell must have the sender building as its first ground building
/// (FootClass IsOccupied ROGER), and the building's CAN_LOAD receiver must
/// ask the occupancy question (`CanLoad::AskOccupied`). Units standing on a
/// free cell are not local entries even though their CAN_LOAD click query is
/// Roger; units on a different own site's cell do not select this sender.
fn load_here_for(
    sim: &Simulation,
    rules: &RuleSet,
    actor: u64,
    sender: u64,
) -> bool {
    crate::sim::radio::receive::can_load_here_query(
        sim.occupancy(), sim.entities(), sim.interner(), sim.house_alliances(),
        sim.ares_tunnels(), sender, actor, rules,
    )
}
impl<'a> StandardSeatView<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        rules: &'a RuleSet,
        index: usize,
    ) -> Option<Self> {
        sim.houses().order().get(index)?;
        Some(Self { sim, rules, index, batch: None })
    }

    /// Attach only a Host-owned, callback-local cache. Refuse reuse with a
    /// changed seat/house/frame, leaving the same exact streaming read path.
    pub(super) fn with_callback_batch(mut self, batch: Option<&'a BatchReadIndex>) -> Self {
        self.batch = batch.filter(|cache| cache.accepts(&self));
        self
    }

    fn house(&self) -> InternedId {
        self.sim.houses().order()[self.index]
    }

    pub(super) fn own_view(&self) -> View {
        View {
            house: Some(self.index),
            object: None,
            placing: None,
            super_weapon: None,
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
            path_grid: self.sim.path_grid(),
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

    /// Whether the seat's house sees objects at this cell, as a player in its
    /// seat would: current sight with Fog of War on, explored ground with it
    /// off.
    ///
    /// Never `FogState::is_cell_visible` here: it adds the longer sight this
    /// machine draws for its own player, so the answer would differ between
    /// the machines of a network game.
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
            self.sim.entities().cloak(entity.stable_id()),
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
        // A pending-delete row (begin_uninit cleared object_alive) is not a
        // live object for any seat, including its own house. Own objects
        // still bypass fog and disguise, but never the liveness gate; own
        // in-limbo objects stay readable (OnMap distinguishes them).
        status.is_object_alive()
            && (self.house() == entity.owner()
                || self.sight(entity, status).normalized(self.sim) != Sight::Unseen)
    }

    /// The owner this seat's sight reports for `entity`: the real owner
    /// undisguised, the registered worn house for a disguise, and `None`
    /// for an unseen object or a disguise whose house index is invalid.
    /// Never the real owner of a broken disguise.
    fn sight_owner(&self, entity: &GameEntity, seen: Sight) -> Option<InternedId> {
        match seen.normalized(self.sim) {
            Sight::AsItself => Some(entity.owner()),
            Sight::Disguised { .. } => seen.disguised_house(self.sim),
            Sight::Unseen => None,
        }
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
                // ACL_RESTRICTED old ABI properties: MapId is a Trigger/Tag
                // map ID; Script/Cursor/Succeeded/MemberCount are Team
                // properties. Teams and tags have no handles yet (RFC
                // References) and trigger handles are simulation-only. No
                // standard-seat object reference can name them: answer
                // HIDDEN (0, Refused) uniformly, before any entity/projectile
                // lookup or handle-store check, so existence never leaks.
                if matches!(
                    name,
                    "MapId" | "Script" | "Cursor" | "Succeeded" | "MemberCount"
                ) {
                    return Ok(HIDDEN);
                }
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
                    // One target-disclosure rule for direct reads and query
                    // clauses (ReadGate::clause_read calls this same path).
                    if name == "ImpactCell" {
                        return Ok(self.projectile_impact_read(projectile, own));
                    }
                    if name == "Homing" {
                        return Ok(self.standard_projectile_read(projectile, name));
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
                } else if name == "ControlDomains" && self.index == index {
                    // StandardPlayer must read the Host's current authorization
                    // mask for its own seat (Bot native_grant depends on it).
                    // This is the seat grant, not simulation metadata; foreign
                    // houses still fall through to HIDDEN.
                    (sim.ext_modules().claims().mask(index), Status::Ok)
                } else if SIM_HOUSE.contains(&name) || self.index != index {
                    HIDDEN
                } else if name == "PowerBlackout" {
                    let active = sim.power_states().get(&self.house()).is_some_and(|state|
                        state.blackout_remaining(sim.session().binary_frame()) > 0);
                    (i64::from(active), Status::Ok)
                } else if name == "SpentCredits" {
                    sim.houses().get(&self.house()).map_or((0, Status::Gone), |house|
                        (i64::from(house.economy().spent_credits()), Status::Ok))
                } else if name == "Earned" {
                    // Native `Observation::earned` (observation.rs:1231): wallet
                    // plus the cumulative Spent_Credits counter, wrapping i32
                    // add. Own house only; foreign houses were refused above.
                    sim.houses().get(&self.house()).map_or((0, Status::Gone), |house| {
                        let economy = house.economy();
                        (i64::from(economy.credits().wrapping_add(economy.spent_credits())), Status::Ok)
                    })
                } else if name == "PendingProductionCommands" {
                    // Own house queued input that may change active production
                    // (native `has_pending_production_commands`); foreign houses
                    // were refused HIDDEN above, and no enemy queue is read.
                    (i64::from(sim.has_pending_production_commands(self.house())), Status::Ok)
                } else if name == "PendingPrimaryCommands" {
                    // Own house queued TogglePrimaryFactory input (native
                    // `has_pending_primary_commands`); own-only.
                    (i64::from(sim.has_pending_primary_commands(self.house())), Status::Ok)
                } else if name == "SpyClassEffectMask" {
                    // Own house permanent spy gains in native class bit order
                    // 1..=5 (veteran infantry, veteran units, allied/soviet/
                    // third stolen tech). Reads retained House gains only, so a
                    // dying or en-route spy can never satisfy it. Foreign
                    // houses were refused HIDDEN above; bits 0/6.. are 0.
                    let mask = sim.houses().get(&self.house()).map_or(0, |house| {
                        let mut mask = 0i64;
                        if house.veteran_infantry() { mask |= 1 << 1; }
                        if house.veteran_units() { mask |= 1 << 2; }
                        if house.has_lab_technology(0) { mask |= 1 << 3; }
                        if house.has_lab_technology(1) { mask |= 1 << 4; }
                        if house.has_lab_technology(2) { mask |= 1 << 5; }
                        mask
                    });
                    (mask, Status::Ok)
                } else if matches!(
                    name,
                    "SuperNukeTarget" | "SuperEmpTarget" | "SuperPreferredTarget"
                        | "SuperPreferredKind" | "SuperDefenseCell" | "SuperDefenseFrame"
                        | "HouseHasWon" | "HouseHasLost" | "HouseOutcome"
                        | "HouseOutcomeTimerLeft" | "HouseLeftGame" | "HouseToDie"
                        | "HouseCiviliansEvacuated"
                ) {
                    // Provisional Fast Track 470..475 / 482..488: own-house
                    // only; every foreign house was refused HIDDEN above.
                    let Some(house) = sim.houses().get(&self.house()) else {
                        return Ok((0, Status::Gone));
                    };
                    match name {
                        "SuperNukeTarget" => {
                            let (x, y) = house.nuke_target();
                            (cell_ref(x, y), Status::Ok)
                        }
                        "SuperEmpTarget" => {
                            let (x, y) = house.emp_target();
                            (cell_ref(x, y), Status::Ok)
                        }
                        "SuperPreferredTarget" => {
                            let (x, y) = house.preferred_super_weapon_target();
                            (cell_ref(x, y), Status::Ok)
                        }
                        "SuperPreferredKind" => (
                            i64::from(house.preferred_super_weapon_target_kind()),
                            Status::Ok,
                        ),
                        // Reserved provisional IDs 474/475. This alert tells
                        // a computer house, at the launch, that a superweapon
                        // is aimed near its base. A player hears of a launch,
                        // not of its target, so a bot does not learn it here.
                        "SuperDefenseCell" | "SuperDefenseFrame" => (0, Status::Unsupported),
                        "HouseHasWon" => (i64::from(house.has_won()), Status::Ok),
                        "HouseHasLost" => (i64::from(house.has_lost()), Status::Ok),
                        "HouseOutcome" => {
                            use crate::sim::house_state::HouseOutcomeKind;
                            let outcome = match house.outcome().map(|state| state.kind) {
                                None => 0,
                                Some(HouseOutcomeKind::Victory) => 1,
                                Some(HouseOutcomeKind::Defeat) => 2,
                            };
                            (outcome, Status::Ok)
                        }
                        "HouseOutcomeTimerLeft" => (
                            i64::from(house.outcome_timer_left(
                                sim.session().binary_frame() as i32,
                            )),
                            Status::Ok,
                        ),
                        "HouseLeftGame" => (i64::from(house.left_game()), Status::Ok),
                        "HouseToDie" => (i64::from(house.is_to_die()), Status::Ok),
                        "HouseCiviliansEvacuated" => {
                            (i64::from(house.civilians_evacuated()), Status::Ok)
                        }
                        _ => return Ok((0, Status::Unsupported)),
                    }
                } else if let Some(answer) = self.factory_read(None, name) {
                    answer
                } else {
                    reader.read_in(reference, prop, at)?
                }
            }
            Ref::SuperWeapon { house, index } if house == self.index => {
                if name == "OwnSuperEta" {
                    self.own_super_eta_read(index)
                } else if name == "ChronoSourceCell" {
                    self.chrono_source_cell_read(index)
                } else if name == "OwnChronoEligible" {
                    let Some(actor) = at.object else {
                        return Ok((0, Status::Unsupported));
                    };
                    self.own_chrono_eligible_read(index, actor)
                } else if matches!(
                    name,
                    "SuperSuspended" | "SuperChargeDrainState" | "SuperOneTime"
                        | "SuperCanLose" | "SuperChargeOwner" | "SuperBuildingChargeCount"
                ) {
                    self.own_super_state_read(index, name)
                } else {
                    reader.read_in(reference, prop, at)?
                }
            }
            Ref::SuperWeapon { .. } => HIDDEN,
            // Immutable resolved rule facts, not actor/site recommendations.
            Ref::Type { kind: NAME_TECHNO_TYPE, id } if name == "EngineerTargetFlags" => {
                let Some(object) = i32::try_from(id).ok().and_then(|id| techno_type(self.rules, id)) else {
                    return Ok((0, Status::NotFound));
                };
                let flags = if object.category == crate::rules::object_type::ObjectCategory::Building {
                    1 | (i64::from(object.is_engineer_repairable(self.rules.ares())) << 1)
                      | (i64::from(object.is_1x1_with_undeploy()) << 2)
                      | (i64::from(object.bridge_repair_hut) << 3)
                      | (i64::from(object.can_be_occupied) << 4)
                      | (i64::from(object.capturable) << 5)
                } else { 0 };
                (flags, Status::Ok)
            }
            Ref::Global if name == "ConditionRedBits" => (
                self.rules.general.condition_red.to_bits() as i64, Status::Ok
            ),
            Ref::Global if name == "EngineerCaptureLevelBits" => {
                if self.rules.ares() || self.rules.ares_form() {
                    (0, Status::Unsupported)
                } else {
                    (i64::from(self.rules.general.engineer_capture_level.bits()), Status::Ok)
                }
            }
            Ref::Type { kind: NAME_TECHNO_TYPE, id } if name == "BuildCost" => {
                // Cost is quoted for the authenticated seat, not a guest's
                // requested viewpoint. It uses the same native owner
                // calculation as production; no payment or refund occurs.
                let object = i32::try_from(id).ok().and_then(|id| techno_type(self.rules, id));
                object.map_or((0, Status::NotFound), |object| {
                    (i64::from(sim.cost_of(self.house(), object, self.rules)), Status::Ok)
                })
            }
            Ref::Type { kind: NAME_TECHNO_TYPE, id }
                if matches!(name, "BuildDuration" | "ExtraFactoryDuration") =>
            {
                let object = i32::try_from(id).ok().and_then(|id| techno_type(self.rules, id));
                let duration = object.filter(|obj| matches!(obj.category,
                    crate::rules::object_type::ObjectCategory::Infantry |
                    crate::rules::object_type::ObjectCategory::Vehicle) && !obj.naval)
                    .and_then(|obj| crate::sim::production::extra_factory_duration(
                        sim, self.rules, self.house(), obj));
                duration.map_or((0, Status::Unsupported), |(before, after)|
                    (i64::from(if name == "BuildDuration" {before} else {after}), Status::Ok))
            }
            Ref::Type { kind: NAME_TECHNO_TYPE, id } if name == "CurrentProducer" => {
                // Native `Observation::current_producer` for the authenticated
                // seat house: the online buildable factory `find_factory`
                // selects for this product type (false, true, true). Own-only:
                // scans this house's factories only; never foreign/hidden state.
                let Some(object) = i32::try_from(id).ok().and_then(|id| techno_type(self.rules, id)) else {
                    return Ok((0, Status::NotFound));
                };
                let producer = sim.find_factory(self.rules, self.house(), object, false, true, true);
                (producer.map_or(0, |id| id as i64), Status::Ok)
            }
            Ref::Global if name == "IsCampaign" => {
                (i64::from(sim.session().uses_campaign_world()), Status::Ok)
            }
            Ref::Global if name == "HasGroundGrid" =>
                (i64::from(sim.path_grid().is_some()), Status::Ok),
            Ref::Global if name == "MapWidth" =>
                (i64::from(sim.fog().width()), Status::Ok),
            Ref::Global if name == "MapHeight" =>
                (i64::from(sim.fog().height()), Status::Ok),
            Ref::Global if matches!(name, "PlayfieldWidth" | "PlayfieldHeight") => {
                // Native `Observation::ground_extent` (observation.rs:1339):
                // the map's declared playfield extent in cells, not the fog
                // buffer. No declared playfield is Unknown/Unsupported.
                let Some(bounds) = sim.playfield_bounds() else {
                    return Ok((0, Status::Unsupported));
                };
                let value = if name == "PlayfieldWidth" {
                    bounds.off_104
                } else {
                    bounds.off_108
                };
                match u16::try_from(value) {
                    Ok(extent) => (i64::from(extent), Status::Ok),
                    Err(_) => (0, Status::Unsupported),
                }
            }
            Ref::Global if name == "RulesComplete" => {
                // A simulation RuleSet is immutable for the match and has no
                // in-match update path in this Host. An empty ruleset fixture
                // is not a complete match ruleset; partial/unknown rules must
                // not present a digest as Ready.
                (i64::from(!self.rules.object_list.is_empty()), Status::Ok)
            }
            Ref::Global if name == "RulesDigest" => {
                if self.rules.object_list.is_empty() {
                    (0, Status::Unsupported)
                } else {
                    // Full u64 compatibility identity, bit-preserving i64 wire.
                    let digest = self.batch.map_or_else(
                        || self.rules.simulation_config_hash() as i64,
                        |batch| *batch.rules_digest.get_or_init(
                            || self.rules.simulation_config_hash() as i64),
                    );
                    (digest, Status::Ok)
                }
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
            if status.is_object_alive() {
                Sight::AsItself
            } else {
                Sight::Unseen
            }
        } else {
            self.sight(entity, status)
        }
        .normalized(self.sim);
        if seen == Sight::Unseen {
            return Ok((0, Status::Gone));
        }
        if name == "ServiceLinkClear" {
            // Own service link occupancy only: no partner identity or
            // foreign radio/navigation state is exposed. Unknown or limbo
            // entities cannot establish a clear service link.
            if !own {return Ok(HIDDEN);}
            if !status.is_active() || status.in_limbo() || status.is_dying() {
                return Ok((0, Status::NotFound));
            }
            let clear=self.sim.entities().hot_of(entity.stable_id()).map(|hot|
                entity.seldom.radio_contacts.is_empty()
                    && entity.seldom.tether.partner().is_none()
                    && hot.mission().queued()==crate::sim::mission::MissionId::NONE);
            return Ok(clear.map_or((0,Status::NotFound),|clear|(i64::from(clear),Status::Ok)));
        }
        if let Some(answer) = self.round31_object_property(entity, status, own, seen, name) {
            return Ok(answer);
        }
        if name == "OccupiableBuildings" {
            // Append-only GAP_ABI 420: own live, non-limbo, healthy structure
            // with CanBeOccupied=yes and free room (MaxNumberOccupants minus
            // current occupants). Foreign visible structures never expose their
            // occupancy/room (Unsupported); disguised is HIDDEN and unseen Gone.
            if !own {
                if !matches!(seen, Sight::AsItself) {
                    return Ok(HIDDEN);
                }
                return Ok((0, Status::Unsupported));
            }
            return Ok(self.occupiable_buildings_read(entity));
        }
        if matches!(name, "OccupantCount" | "OccupantCapacity") {
            // Current garrison/transport members and total member capacity.
            // Own objects and currently visible non-disguised passive neutral
            // structures are readable; foreign transports and enemy/ally
            // buildings stay HIDDEN, so hidden cargo is never revealed.
            let neutral_passive = self
                .sim
                .houses()
                .get(&entity.owner())
                .is_some_and(|house| house.multiplay_passive());
            let foreign_ok = matches!(seen, Sight::AsItself)
                && entity.category().is_structure()
                && neutral_passive;
            if !own && !foreign_ok {
                return Ok(HIDDEN);
            }
            return Ok(self.occupant_read(entity, name));
        }
        if matches!(
            name,
            "IncomingShotCount" | "IncomingShotMinFrames" | "IncomingShotDamage"
                | "IncomingShotWarhead" | "IncomingShotImpactCell" | "IncomingShotSource"
                | "IncomingShotProjectile" | "IncomingShotHoming"
        ) {
            // Append-only 422..429: own target only. Foreign visible objects do
            // not expose which (possibly hidden) projectiles target them
            // (Unsupported); disguised HIDDEN and unseen Gone follow the seat
            // gate above. Every reported shot is a publicly visible projectile
            // (own/allied or over a currently visible cell) and every
            // non-own projectile must have a currently visible aim cell.
            if !own {
                if !matches!(seen, Sight::AsItself) {
                    return Ok(HIDDEN);
                }
                return Ok((0, Status::Unsupported));
            }
            return Ok(self.incoming_shot_read(entity, name));
        }
        if name == "ForeignYard" {
            // Append-only 432: native foreign_yard is a public rules predicate
            // over the seat house's country owner mask and the observed
            // building type's Owner= house mask. Own or currently visible
            // non-disguised objects only; never original-owner/captured state.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.foreign_yard_read(entity));
        }
        if matches!(
            name,
            "Controller" | "ControlledByOwn" | "ControlImmune" | "FactoryHandoff"
                | "RepairBay" | "Repairing" | "Warping" | "InvulnerabilityLeft"
                | "BuildingRepairing" | "ActiveWeapon" | "OccupiedReach" | "GrinderRefund"
                | "RepairQuoteCost" | "OwnSelected" | "OwnControlGroup" | "TeamScriptMember"
                | "CanRepackYard" | "AirSortieDock" | "HasParasite" | "TankBunker"
                | "OwnSellable" | "ObservedWeaponRange" | "ObservedMindControlRange"
                | "StrikeSaleForecast" | "StrikeNuclearDamage" | "StrikeLightningDamage"
                | "StrikeDominatorDamage" | "RepairBayAvailable" | "UndeployOrigin"
                | "RepairBayVisitAvailable" | "BunkerEntryAvailable"
                | "OwnGarrisonAvailable" | "ControlledByForeign"
                | "OwnLiberationController" | "GrinderEnterAvailable"
                | "OwnRearmStart" | "OwnPrimaryFactory" | "OwnPrimarySelectable"
        ) {
            // Own-object state only: no foreign controller, producer, repair
            // bay, timing, selected weapon or garrison reach is exposed for a
            // merely visible enemy object. This runs before the disguise
            // branch, so a disguised enemy can never return its true weapon
            // or occupant-derived reach through `reader.read_in`.
            if !own {
                return Ok(HIDDEN);
            }
            return Ok(self.own_lifecycle_read(entity, name));
        }
        if name == "VisibleBombAttachment" {
            // Do not read the raw registry or local/campaign player mask.
            // This is exactly one house's last native visibility sample
            // on an already observable, active carrier. Absent and
            // non-visible attachments both produce zero. No planter,
            // fuse, weapon or true disguise identity is exposed. Seen
            // foreign objects disguised to this seat are refused (HIDDEN)
            // rather than revealing an attachment behind the shown uniform.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let visible = status.is_active() && crate::sim::bomb::bomb_seen_by(
                self.sim.entities(), self.sim.bombs(), self.sim.houses(),
                entity.stable_id(), self.house(),
            );
            return Ok((i64::from(visible), Status::Ok));
        }
        if name == "Parasite" && own {
            // The shared reader names the parasite. This seat gets that
            // reference only for an object it can see; `HasParasite` says
            // whether one is attached.
            return Ok(match self.sim.entities().parasite(entity.stable_id()).eater() {
                None => (0, Status::Ok),
                Some(eater) if self.sees_object_id(eater) => (eater as i64, Status::Ok),
                Some(_) => HIDDEN,
            });
        }
        if name == "VisiblePassiveStructure" {
            // Native visible_passive_structure: currently visible foreign
            // Structure with positive health, not limbo, owned by a
            // MultiplayPassive house. Own/non-structure/non-passive answer 0;
            // unseen Gone, disguised HIDDEN. Unexplored houses are never read.
            if own {
                return Ok((0, Status::Ok));
            }
            if !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.visible_passive_structure_read(entity));
        }
        if name == "Spyable" {
            // Public spy-target projection for the StandardPlayer list query
            // (`Find::objects().where_prop(Prop::Spyable, Eq, 1)`): only a
            // live, currently visible, non-disguised enemy Spyable= building
            // of a non-passive, non-allied house answers 1. Own, allied and
            // neutral targets answer 0; hidden/disguised targets are refused
            // before this branch. Never exposes unseen enemy building types
            // or passport/owner secrets beyond the public visible building.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.spyable_read(entity, own));
        }
        if name == "VisibleBridgeNeedsRepair" {
            // Native `visible_bridge_needs_repair`: only a currently visible,
            // live, non-disguised BridgeRepairHut= building, answered by the
            // public bridge-map repair query. A visible non-hut answers 0; a
            // fogged or disguised one is refused (HIDDEN/Gone).
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.visible_bridge_needs_repair_read(entity));
        }
        if matches!(name, "EngineeringSite" | "EasyCaptureCandidate") {
            // Reserved legacy strategy-filtered properties. Preserve visibility
            // boundary, but never consult hidden foreign mission/warping state
            // or use ConditionRed as the AI's repair policy.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok((0, Status::Unsupported));
        }
        if name == "VisibleEnemyInvulnerable" {
            // Native `visible_enemy_invulnerable`: only a currently visible,
            // non-disguised hostile foreign object can answer the invulnerable
            // bit. Own/non-hostile objects answer 0; fogged/unseen Gone and
            // disguised HIDDEN. Never returns a timer or internal mechanism.
            if own {
                return Ok((0, Status::Ok));
            }
            if !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.visible_enemy_invulnerable_read(entity));
        }
        if name == "PairCanTakeBuilding" {
            // Pair query: target building is the subject, own actor is the
            // viewpoint object. Visible non-disguised foreign targets are read
            // without hidden occupants/upgrades (own-only garrison branch is
            // never evaluated for them).
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.pair_can_take_building_read(entity, actor));
        }
        if name == "CanGarrisonBy" {
            // Pair query: own building is the subject, own infantry actor is
            // the viewpoint. Foreign targets are refused before any occupant
            // or upgrade lookup; own targets use the native garrison predicate.
            if !own {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.can_garrison_by_read(entity, actor));
        }
        if name == "CanOccupyBy" {
            // Pair query: own or currently visible passive neutral building
            // subject + own infantry actor viewpoint. Foreign non-passive,
            // non-structure, disguised/unseen and foreign-actor viewpoints are
            // HIDDEN; only the native CanBeOccupiedBy predicate and public
            // room decide.
            if !own {
                let passive = entity.category().is_structure()
                    && self
                        .sim
                        .houses()
                        .get(&entity.owner())
                        .is_some_and(|house| house.multiplay_passive());
                if !passive || !matches!(seen, Sight::AsItself) {
                    return Ok(HIDDEN);
                }
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.can_occupy_by_read(entity, actor));
        }
        if matches!(name, "PsychicDetected" | "PsychicIntentCell") {
            // Psychic Sensor alert projection: only a currently visible enemy
            // Foot (Unit/Infantry/Aircraft) seen as itself is evaluated,
            // matching the on-screen Psychic Sensor target lines; structures
            // and own/allied units answer 0, unseen is Gone (above) and
            // disguised is HIDDEN. The native sensor gate already refuses
            // allies, so no hidden intent leaks through.
            if own {
                return Ok((0, Status::Ok));
            }
            if !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            if !entity.category().is_foot() {
                return Ok((0, Status::Ok));
            }
            let viewer = self.house();
            let sites = self.psychic_detection_sites_cached();
            if sites.is_empty() {
                return Ok((0, Status::Ok));
            }
            let cells = self
                .sim
                .resolved_terrain()
                .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
            let point = self.sim.techno_intent_psychically_detected_point(
                entity.stable_id(),
                viewer,
                &sites,
                cells.as_ref(),
            );
            if name == "PsychicDetected" {
                return Ok((i64::from(point.is_some()), Status::Ok));
            }
            let Some(at) = point else {
                return Ok((0, Status::Ok));
            };
            let (Ok(x), Ok(y)) = (
                u16::try_from(at[0].div_euclid(256)),
                u16::try_from(at[1].div_euclid(256)),
            ) else {
                return Ok((0, Status::Ok));
            };
            return Ok((cell_ref(x, y), Status::Ok));
        }
        if name == "OwnPrimarySameGroupBy" {
            // Own-only pair: subject own primary factory peer, viewpoint own
            // candidate building. No foreign/peer identity or Guest hand state.
            if !own {
                return Ok(HIDDEN);
            }
            let Some(candidate) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(candidate).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.own_primary_same_group_read(entity, candidate));
        }
        if name == "SuperActorObservable" {
            // Native super_actor_observable: own always (if live); foreign
            // requires visible cell, not invisible/invisible_in_game, and not
            // fully cloaked unless sensor-covered. Own live/foreign visible
            // only; unseen Gone/disguised HIDDEN above/here.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.super_actor_observable_read(entity, own));
        }
        if matches!(name, "SuperAffected" | "SuperCaptureEligible") {
            // Append-only 436/437: own or currently visible non-disguised
            // observable objects; superweapon type comes from the Objects query
            // type_ref (View.super_weapon). Disguised HIDDEN, unseen Gone above.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(sw_index) = at.super_weapon else {
                return Ok((0, Status::Unsupported));
            };
            return Ok(self.super_weapon_object_read(entity, own, sw_index, name));
        }
        if name == "IntelligenceContact" {
            // Visible-safe foreign contact: observable non-disguised hostile
            // live object with current sight, not invisible, and not fully
            // cloaked unless sensor-covered. Own/non-hostile/invisible/cloaked
            // answer 0; unseen Gone and disguised HIDDEN above/by this gate.
            if own {
                return Ok((0, Status::Ok));
            }
            if !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.intelligence_contact_read(entity));
        }
        if name == "CanEngageBy" {
            // Pair query: target subject (own or currently visible
            // non-disguised), own firer viewpoint. Mirrors native
            // Observation::can_engage via the same public multi-slot
            // fire-error query (check_range=false). Disguised target HIDDEN
            // before the viewpoint check; unseen target Gone at the seat gate;
            // no viewpoint Unsupported; foreign/missing firer HIDDEN. No
            // hidden object or hidden target state is read.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(firer) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let Some(firer_entity) = self.sim.entities().get(firer) else {
                return Ok(HIDDEN);
            };
            if firer_entity.owner() != self.house() {
                return Ok(HIDDEN);
            }
            if !own {
                // Public-safe foreign compatibility (never calls native fire_error
                // or reads hidden infection/bunker state).
                return Ok(self.public_foreign_pair_read(entity, firer, false));
            }
            let engaged = matches!(self.can_engage_pair(firer, entity.stable_id()), Some(true));
            return Ok((i64::from(engaged), Status::Ok));
        }
        if name == "CanHurtBy" {
            // Pair query: target subject (own or visible non-disguised), own
            // firer viewpoint. Safe rule/armor/AA compatibility over public or
            // own facts; returns 0/1 only, never hidden target IDs. Disguised
            // target HIDDEN, unseen Gone, foreign/missing firer HIDDEN, no
            // viewpoint Unsupported.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(firer) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let Some(firer_entity) = self.sim.entities().get(firer) else {
                return Ok(HIDDEN);
            };
            if firer_entity.owner() != self.house() {
                return Ok(HIDDEN);
            }
            return Ok(self.can_hurt_by_read(entity, firer));
        }
        if name == "CanFireAtBy" {
            // Pair query: target subject (own or visible non-disguised), own
            // firer viewpoint. Mirrors the selected-weapon fire-error-with-range
            // gate (same predicate as CanFireAtTarget) without exposing any
            // foreign TarCom target/destination; 0/1 only.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(firer) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let Some(firer_entity) = self.sim.entities().get(firer) else {
                return Ok(HIDDEN);
            };
            if firer_entity.owner() != self.house() {
                return Ok(HIDDEN);
            }
            if !own {
                // Public-safe foreign compatibility with public range check; never
                // calls native fire_error or reads hidden infection/bunker state.
                return Ok(self.public_foreign_pair_read(entity, firer, true));
            }
            let error = self.sim.selected_weapon_fire_error(
                self.rules,
                firer,
                crate::sim::combat::TargetKind::Entity(entity.stable_id()),
                true,
            );
            return Ok((i64::from(error == crate::sim::combat::fire_error::FireError::Ok), Status::Ok));
        }
        if name == "C4PlantableBy" {
            // Pair query: target building subject (own or currently visible
            // non-disguised), own C4 attacker viewpoint. Mirrors the Host
            // PlantC4 admission gate without issuing any command: own alive
            // non-deployed attacker with holds_c4(rank,type), target structure
            // alive/non-limbo/healthy/non-dying CanC4=yes and not
            // InvisibleInGame, not invulnerable, and a valid navigation target
            // coordinate. No hidden occupant/upgrade/map state is read.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let Some(actor_entity) = self.sim.entities().get(actor) else {
                return Ok(HIDDEN);
            };
            if actor_entity.owner() != self.house() {
                return Ok(HIDDEN);
            }
            return Ok(self.c4_plantable_by_read(entity, actor));
        }
        if name == "EngineerRepairsBuildingBy" {
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.engineer_repairs_building_by_read(entity, actor));
        }
        if name == "EngineerTakesInOne" {
            // Pair query: target building subject (own or currently visible
            // non-disguised), own engineer actor viewpoint. Mirrors native
            // `engineer_takes_in_one`: own actor, observed target cell, and
            // engineer_building_action == Capture. Disguised foreign target
            // HIDDEN (before the viewpoint check so direct get stays hidden);
            // unseen target Gone at the seat gate; no viewpoint Unsupported;
            // no hidden occupant/upgrade state is read.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.engineer_takes_in_one_read(entity, actor));
        }
        if name == "ParasiteReachAgainst" {
            // Pair query: victim subject, attacker viewpoint. Both must be own
            // or currently visible hostile non-disguised live objects; mirrors
            // native `parasite_reach_against` compatibility (> 0 reach).
            // Unseen victim Gone (seat gate), disguised/non-visible attacker
            // or disguised victim HIDDEN, no viewpoint Unsupported.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(attacker) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let Some((attacker_entity, attacker_status)) = self.sim.entities().get_with_status(attacker) else {
                return Ok(HIDDEN);
            };
            if attacker_entity.owner() != self.house()
                && !self.visible_hostile_object(attacker_entity, attacker_status)
            {
                return Ok(HIDDEN);
            }
            if !own || attacker_entity.owner() != self.house() {
                // Native parasite_can_infect / fire_error read the victim's
                // hidden infection and tank-bunker state (HasParasite/TankBunker
                // are own-only HIDDEN). Foreign victim or foreign attacker is
                // therefore Unknown, never 0/1.
                return Ok((0, Status::Unsupported));
            }
            return Ok(self.parasite_reach_against_read(entity, attacker));
        }
        if name == "BunkerEntryBy" {
            // Own-only pair: subject own bunker site, viewpoint own actor.
            // Native `can_enter_own_bunker`: own/order-admitted actor and site,
            // Bunker= site with empty occupant and neither building up nor
            // down, and can_load_query(site, actor) == Roger. Foreign site or
            // actor refuses (HIDDEN); no viewpoint Unsupported; no hidden
            // occupant or foreign state is read. Unlike existential
            // `BunkerEntryAvailable` this selects the exact site.
            if !own {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.bunker_entry_pair_read(entity, actor));
        }
        if name == "OwnBunkerContact" {
            // Own-only pair: own site subject + own actor viewpoint; both
            // radio slot 0 must point at each other and the site must be alive.
            if !own {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.own_bunker_contact_read(entity, actor));
        }
        if name == "CanDisarmOwnBombBy" {
            // Pair query: own bomb carrier target subject + own engineer actor
            // viewpoint. Own-only target/actor; Guest owned_by_hand/authority
            // remains the consumer command gate and is not read here.
            if !own {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.can_disarm_own_bomb_read(entity, actor));
        }
        if name == "NavalContactVisible"
            || name == "SpyUniformMatchesVisibleEnemyBy"
        {
            // Visible-safe foreign observations: own objects answer 0; unseen
            // Gone and disguised HIDDEN are handled above/by this gate.
            if own {
                return Ok((0, Status::Ok));
            }
            if !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            if name == "NavalContactVisible" {
                return Ok(self.naval_contact_visible_read(entity));
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.spy_uniform_matches_visible_enemy_read(entity, actor));
        }
        if name == "CanControlNeutralBy" {
            // Pair query: visible passive neutral vehicle target subject + own
            // controller actor viewpoint. Uses only public/native current-weapon
            // mind-control warhead and the fire-error can_engage answer; no
            // hidden occupant/upgrade/inventory read. Own target is not a
            // neutral vehicle and answers 0; foreign actor viewpoint HIDDEN.
            if own {
                return Ok((0, Status::Ok));
            }
            if !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            let Some(controller) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(controller).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.can_control_neutral_by_read(entity, controller));
        }
        if name == "GrinderAcceptBy" {
            // Pair query: own grinder building subject + own actor viewpoint.
            // Actual module entry click action Select must answer Grind; own
            // objects only, no hidden state and no execution authority.
            if !own {
                return Ok(HIDDEN);
            }
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            if self.sim.entities().get(actor).is_none_or(|e| e.owner() != self.house()) {
                return Ok(HIDDEN);
            }
            return Ok(self.grinder_accept_by_read(entity, actor));
        }
        if name == "LiberationTarget" {
            // Native `Observation::visible_liberation_target`: a formerly own
            // unit now mind-controlled by a currently visible hostile
            // controller. Both the victim and controller must be in current
            // sight; own/allied/uncontrolled/foreign-origin victims answer 0.
            // Disguised foreign victims are refused before this branch.
            if !own && !matches!(seen, Sight::AsItself) {
                return Ok(HIDDEN);
            }
            return Ok(self.liberation_target_read(entity, own));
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
            && entity.category().is_structure()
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
            let Some(owner) = self.sight_owner(entity, seen) else {
                return Ok((0, Status::Gone));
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
                let seen = self.sight(other, other_status).normalized(self.sim);
                match seen {
                    Sight::Unseen => None,
                    Sight::AsItself => Some(other.owner()),
                    Sight::Disguised { .. } => seen.disguised_house(self.sim),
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
        if field == "QueuedCost" {
            // Own factory queue entries only: each queued (not active) type is
            // valued at this seat owner's current native Cost_Of. Clamp a
            // negative quote to 0 and saturate at i32::MAX so a consumer's
            // commitment sum can never be understated by an overflow; the
            // active held product is excluded (use BalanceOwed for that).
            let mut total = 0i64;
            for entry in factory.queue() {
                let Some(object) = sim.object_type(entry.type_id, self.rules) else {
                    return Some((0, Status::Unsupported));
                };
                total = total.saturating_add(i64::from(
                    sim.cost_of(owner, object, self.rules).max(0),
                ));
            }
            return Some((total.min(i64::from(i32::MAX)), Status::Ok));
        }
        let view = factory.view();
        match field {
            "Generation" => Some(
                i64::try_from(view.construction_order())
                    .map_or((0, Status::Unsupported), |order| (order, Status::Ok)),
            ),
            "BalanceOwed" => Some((i64::from(factory.balance()), Status::Ok)),
            "ProductEntity" => Some(match view.object {
                None => (0, Status::Ok),
                Some(product) => product.entity_id
                    .filter(|&id| sim.entities().in_limbo(id)
                        && sim.entities().get(id).is_some_and(|entity| entity.owner() == owner))
                    .and_then(|id| i64::try_from(id).ok())
                    .filter(|&id| id > 0)
                    .map_or((0, Status::NotFound), |id| (id, Status::Ok)),
            }),
            // A current shared ground holder with native running rate,
            // no cash hold, and a live limbo object. Not a queue-head guess.
            "RunningProduct" => Some({
                use crate::sim::production::{ProductionCategory, PRODUCTION_STEPS};
                if building.is_some() || !matches!(category,
                    Some(ProductionCategory::Infantry | ProductionCategory::Vehicle)) {
                    (0, Status::Unsupported)
                } else if !view.is_running() || factory.on_hold()
                    || view.progress >= PRODUCTION_STEPS {
                    (0, Status::Ok)
                } else {
                    match view.object {
                        None => (0, Status::Ok),
                        Some(product) => product.entity_id.filter(|&id| {
                            sim.entities().in_limbo(id)
                                && sim.entities().get(id).is_some_and(|entity|
                                    entity.owner()==owner && entity.type_ref()==product.type_id)
                                && sim.entities().hot_of(id).is_some_and(|hot|
                                    hot.health().current()>0 && !hot.status().is_dying())
                        }).and_then(|id|i64::try_from(id).ok()).filter(|&id|id>0)
                            .map_or((0,Status::NotFound),|id|(id,Status::Ok)),
                    }
                }
            }),
            "Suspended" => yes(factory.suspended()),
            "OnHold" => yes(factory.on_hold()),
            _ => Some(self.reader().factory_field(&view, field)),
        }
    }

    /// Native NukeMaker carriers carry a distant target during ascent.
    /// Ares marks nuclear bullets independently of the warhead. Ordinary
    /// shells do not use either mechanism.
    fn delayed_nuke_projectile(&self, projectile: &Projectile) -> bool {
        projectile.ares_nuke_sw().is_some()
            || self.rules.warhead(self.sim.interner().resolve(projectile.payload().warhead))
                .is_some_and(|warhead| warhead.nuke_maker)
    }

    /// Foreign delayed-strike target knowledge comes from the actual warning
    /// attached to this projectile, not from its private aim or from any
    /// unrelated warning that happens to have the same target cell.
    fn projectile_impact_read(&self, projectile: &Projectile, own: bool) -> (i64, Status) {
        if !own && self.delayed_nuke_projectile(projectile) {
            // Ares-specific NukeMaker bullet markers are still not tied to
            // the stock public warning. Stock NukeMaker carriers keep the
            // warning attached to the live carrier under Ares as well: the
            // Ares switch does not disable stock PSI warning detection.
            if projectile.ares_nuke_sw().is_some() {
                return HIDDEN;
            }
            return self.sim.anims().filter_map(|(_, anim)| {
                if anim.attached_bullet() == Some(projectile.id()) {
                    self.public_psi_warning_cell(anim)
                } else {
                    None
                }
            }).next().map_or(HIDDEN, |(x, y)| (cell_ref(x, y), Status::Ok));
        }
        let aim = projectile.last_target_position();
        match (
            u16::try_from(aim.x.div_euclid(256)),
            u16::try_from(aim.y.div_euclid(256)),
        ) {
            (Ok(x), Ok(y)) if own || self.cell_in_sight(x, y) => (cell_ref(x, y), Status::Ok),
            (Ok(_), Ok(_)) => HIDDEN,
            _ => (0, Status::Gone),
        }
    }

    fn standard_projectile_read(&self, projectile: &Projectile, name: &str) -> (i64, Status) {
        match name {
            "Homing" => (i64::from(projectile.tracks_target()), Status::Ok),
            _ => (0, Status::Unsupported),
        }
    }

    /// Stock centre-hit damage estimate for an OWN live building under the
    /// public warned strike of one kind at its cell (N6/AUTH-05 own-only; the
    /// object_read own-only gate refuses every foreign object before any
    /// invulnerability/receiver/modifier read). Returns `-1` when no public
    /// warning of that kind is centred on the cell, `>= 0` for the stock
    /// receiver HP delta (0 when invulnerable / receiver applies no object
    /// damage), or `Unsupported` when the stock receiver or its warhead/damage
    /// is unknown (unsupported mod receiver/warhead, empty payload).
    fn strike_building_damage_read(
        &self,
        entity: &GameEntity,
        name: &str,
    ) -> (i64, Status) {
        let sim = self.sim;
        let id = entity.stable_id();
        if entity.category() != EntityCategory::Structure {
            return (0, Status::Unsupported);
        }
        if !sim.entities().is_alive(id) || sim.entities().in_limbo(id) {
            return (0, Status::NotFound);
        }
        let (x, y) = (entity.position.rx(), entity.position.ry());
        if !self.cell_in_sight(x, y) && !self.psi_nuke_warning_at(x, y) {
            return HIDDEN;
        }
        let (kinds, _) = self.observed_superweapon_strike_at(x, y);
        let bit = match name {
            "StrikeNuclearDamage" => 1u8,
            "StrikeLightningDamage" => 2u8,
            "StrikeDominatorDamage" => 4u8,
            _ => return (0, Status::Unsupported),
        };
        if kinds & bit == 0 {
            // The cell is visible and playable, but no public warning of this
            // kind is centred here: None (not a zero-damage guarantee).
            return (-1, Status::Ok);
        }
        if crate::sim::superweapon::invulnerability::is_invulnerable(
            sim.entities().invulnerability(id).as_ref(),
            sim.session().binary_frame(),
        ) {
            // Native visible_strike_building_damage returns 0 for an
            // invulnerable visible target without consulting the receiver.
            return (0, Status::Ok);
        }
        let stock: Option<(i32, &str)> = match bit {
            1 => self
                .rules
                .weapon("NukePayload")
                .and_then(|weapon| weapon.warhead.as_deref().map(|head| (weapon.damage, head))),
            2 => {
                let (damage, head) = (
                    self.rules.general.lightning_damage,
                    self.rules.general.lightning_warhead.as_str(),
                );
                (!head.is_empty()).then_some((damage, head))
            }
            4 => {
                let (damage, head) = (
                    self.rules.general.dominator_damage,
                    self.rules.general.dominator_warhead.as_str(),
                );
                (!head.is_empty()).then_some((damage, head))
            }
            _ => None,
        };
        let Some((damage, warhead)) = stock else {
            return (0, Status::Unsupported);
        };
        if damage <= 0 {
            return (0, Status::Unsupported);
        }
        match crate::sim::combat::stock_strike_damage_on_building(
            sim.entities(),
            sim.interner(),
            sim.houses(),
            sim.house_alliances(),
            sim.session(),
            sim.resolved_terrain(),
            self.rules,
            id,
            damage,
            warhead,
        ) {
            Some(damage) => (i64::from(damage), Status::Ok),
            None => (0, Status::Unsupported),
        }
    }
    /// Whether this visible enemy building is a legal spy target for this
    /// seat (native `spyable_buildings` shape, narrowed to currently visible
    /// non-disguised targets). Own, allied, passive-neutral owners and
    /// non-Spyable types answer 0; an unseen foreign cell is HIDDEN.
    fn spyable_read(&self, entity: &GameEntity, own: bool) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let id = entity.stable_id();
        let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::NotFound);
        };
        if own
            || entity.category() != EntityCategory::Structure
            || object.category != crate::rules::object_type::ObjectCategory::Building
            || !object.spyable
            || !sim.entities().is_alive(id)
            || sim.entities().in_limbo(id)
        {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(entity.position.rx(), entity.position.ry()) {
            return HIDDEN;
        }
        let owner = entity.owner();
        let non_passive = sim
            .houses()
            .get(&owner)
            .is_some_and(|house| !house.multiplay_passive());
        let hostile = owner != house && !self.mutually_allied(house, owner);
        (i64::from(non_passive && hostile), Status::Ok)
    }
    /// Native `visible_bridge_needs_repair` boolean projection for one
    /// observable bridge-repair hut: current sight, alive, not limbo,
    /// `BridgeRepairHut=`, then the public `bridge_hut_can_repair` map query.
    /// A visible non-hut answers 0; fogged/non-hut/other states never leak.
    fn visible_bridge_needs_repair_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let id = entity.stable_id();
        let cell = (entity.position.rx(), entity.position.ry());
        if !sim.entities().is_alive(id) || sim.entities().in_limbo(id) {
            return (0, Status::Gone);
        }
        if sim.entities().hot_of(id).is_none_or(|hot| hot.health().current() <= 0) {
            return (0, Status::Gone);
        }
        if !self.cell_in_sight(cell.0, cell.1) {
            return HIDDEN;
        }
        let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::NotFound);
        };
        if !object.bridge_repair_hut {
            return (0, Status::Ok);
        }
        let can_repair = crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(sim, cell);
        (i64::from(can_repair), Status::Ok)
    }

    /// Pair `OwnPrimarySameGroupBy`: subject own primary factory peer,
    /// viewpoint own candidate building; native same_primary_group over public
    /// building types. Own-only, no Guest manual state and no hidden peers.
    fn own_primary_same_group_read(
        &self,
        peer: &GameEntity,
        candidate: u64,
    ) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let peer_id = peer.stable_id();
        let Some(candidate_entity) = sim.entities().get(candidate) else {
            return (0, Status::Ok);
        };
        if peer.owner() != house || candidate_entity.owner() != house {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(peer_id)
            || sim.entities().in_limbo(peer_id)
            || !sim.entities().hot_of(peer_id).is_some_and(|hot| hot.health().current() > 0)
            || !sim.production().is_primary_factory(peer_id)
        {
            return (0, Status::Ok);
        }
        let (Some(peer_type), Some(candidate_type)) = (
            entity_object_type(sim.interner(), peer, self.rules),
            entity_object_type(sim.interner(), candidate_entity, self.rules),
        ) else {
            return (0, Status::Unsupported);
        };
        let same = crate::sim::production::same_primary_group(peer_type, candidate_type);
        (i64::from(same), Status::Ok)
    }

    /// `SuperActorObservable`: native super_actor_observable over public
    /// visibility/type facts. Own live → 1; foreign requires current sight,
    /// not invisible/invisible_in_game, and not fully cloaked unless sensor;
    /// unseen/disguised were refused by the seat/object_read gate.
    fn super_actor_observable_read(&self, entity: &GameEntity, own: bool) -> (i64, Status) {
        let sim = self.sim;
        let id = entity.stable_id();
        if !sim.entities().is_alive(id)
            || sim.entities().in_limbo(id)
            || !sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if own {
            return (1, Status::Ok);
        }
        let (x, y) = (entity.position.rx(), entity.position.ry());
        if !self.cell_in_sight(x, y) {
            return (0, Status::Ok);
        }
        let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::Ok);
        };
        if object.invisible
            || (entity.category() == EntityCategory::Structure && object.invisible_in_game)
        {
            return (0, Status::Ok);
        }
        let fully_cloaked = sim
            .entities()
            .cloak(entity.stable_id())
            .is_some_and(|cloak| cloak.is_fully_cloaked());
        if fully_cloaked && !sim.fog().has_sensor_for_house(self.house(), x, y) {
            return (0, Status::Ok);
        }
        (1, Status::Ok)
    }

    /// Safe `SuperTargetAdmits`: own seat house, valid SuperWeapon TypeRef from
    /// the Cells query, currently visible on-map cell, in-playfield check like
    /// native Observation::is_cell_in_playfield, then native
    /// `Simulation::super_weapon_target_check(..., false).is_ok()`. Hidden cell
    /// HIDDEN, off-map NotFound, unknown type Unsupported, out-of-playfield 0.
    /// Ares target policies that scan hidden designators/inhibitors/occupancy
    /// answer Unsupported conservatively (Unknown) rather than leaking.
    fn super_target_admits_read(&self, (x, y): (u16, u16), at: View) -> (i64, Status) {
        let Some(sw_index) = at.super_weapon else {
            return (0, Status::Unsupported);
        };
        let Some(sw_name) = usize::try_from(sw_index)
            .ok()
            .and_then(|index| self.rules.super_weapon_order.get(index))
        else {
            return (0, Status::Unsupported);
        };
        let Some(sw) = self.rules.super_weapon(sw_name) else {
            return (0, Status::Unsupported);
        };
        let Some(sw_type) = self.sim.interner().get(sw_name) else {
            return (0, Status::Unsupported);
        };
        let Some(terrain) = self.sim.resolved_terrain() else {
            return (0, Status::Unsupported);
        };
        if terrain.cell(x, y).is_none() {
            return (0, Status::NotFound);
        }
        if !self.cell_in_sight(x, y) {
            return HIDDEN;
        }
        let inside = match self.sim.playfield_bounds() {
            None => true,
            Some(bounds) => crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(x), i32::from(y)),
                Some(bounds),
                Some(terrain),
            ),
        };
        if !inside {
            return (0, Status::Ok);
        }
        if self.rules.ares_form() && self.rules.super_weapon_target_policy(&sw.id).is_some() {
            // Ares target-policy prepare scans every entity for designators/
            // inhibitors and target occupancy without a seat-view gate; keep
            // that hidden influence Unknown rather than evaluating it.
            return (0, Status::Unsupported);
        }
        let admitted = self
            .sim
            .super_weapon_target_check(self.rules, self.house(), sw_type, (x, y), false)
            .is_ok();
        (i64::from(admitted), Status::Ok)
    }

    fn super_actor_observable_value(&self, entity: &GameEntity, own: bool) -> bool {
        self.super_actor_observable_read(entity, own).0 != 0
    }

    /// Native `Observation::super_affected` value for an observable own or
    /// visible non-disguised actor: stock non-Ares is true for every observable
    /// actor; Ares form requires metadata, house relation intersects
    /// affects_house, and `superweapon::techno_affected` for the entity cell/kind.
    fn super_affected_value(
        &self,
        entity: &GameEntity,
        own: bool,
        sw: &crate::rules::superweapon_type::SuperWeaponType,
    ) -> bool {
        if !self.super_actor_observable_value(entity, own) {
            return false;
        }
        if !self.rules.ares_form() {
            return true;
        }
        let Some(meta) = self.rules.super_weapon_metadata(&sw.id) else {
            return false;
        };
        let targeting = meta.targeting();
        let sim = self.sim;
        let relation = crate::sim::superweapon::ares_house_relation(
            sim.interner(),
            sim.house_alliances(),
            self.house(),
            entity.owner(),
        );
        let on_bridge = sim
            .entities()
            .status(entity.stable_id())
            .is_some_and(|status| status.on_bridge());
        targeting.affects_house().intersects(relation)
            && crate::sim::superweapon::techno_affected(
                sim.resolved_terrain(),
                entity,
                on_bridge,
                targeting.affects_target(),
            )
    }

    /// Safe 436/437 object reads: resolve the SuperWeapon TypeRef index from the
    /// Objects query, then native super_affected / super_capture_eligible using
    /// only observable own/visible non-disguised targets and public rules.
    /// Unknown/out-of-range type -> Unsupported; missing Ares metadata -> 0
    /// (native false); hidden/disguised targets never reach this helper.
    fn super_weapon_object_read(
        &self,
        entity: &GameEntity,
        own: bool,
        sw_index: u32,
        name: &str,
    ) -> (i64, Status) {
        let Some(sw_name) = usize::try_from(sw_index)
            .ok()
            .and_then(|index| self.rules.super_weapon_order.get(index))
        else {
            return (0, Status::Unsupported);
        };
        let Some(sw) = self.rules.super_weapon(sw_name) else {
            return (0, Status::Unsupported);
        };
        if name == "SuperAffected" {
            return (i64::from(self.super_affected_value(entity, own, sw)), Status::Ok);
        }
        if !self.super_actor_observable_value(entity, own) {
            return (0, Status::Ok);
        }
        let sim = self.sim;
        let id = entity.stable_id();
        let can_be_perma = crate::sim::capture_manager::can_be_perma_mind_controlled(
            sim.entities(),
            sim.interner(),
            sim.resolved_terrain(),
            sim.session().binary_frame(),
            id,
            self.rules,
        );
        if !can_be_perma {
            return (0, Status::Ok);
        }
        if !self.rules.ares_form() {
            return (1, Status::Ok);
        }
        let Some(ty) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::Ok);
        };
        let Some(meta) = self.rules.super_weapon_metadata(&sw.id) else {
            return (0, Status::Ok);
        };
        let d = meta.launch().dominator();
        let controlled = entity.seldom.mind_control.controller().is_some();
        let eligible = d.capture
            && d.permanent_capture
            && (!controlled || d.capture_mind_controlled)
            && (controlled || !entity.seldom.mind_control.permanent() || d.capture_perma_mind_controlled)
            && !entity.driver_killed()
            && !ty
                .promotion_abilities()
                .is_some_and(|abilities| abilities.psionics_immune(entity.veterancy.raw()))
            && self.super_affected_value(entity, own, sw);
        (i64::from(eligible), Status::Ok)
    }

    /// Pair `BunkerEntryBy`: subject own bunker site + viewpoint own actor;

    /// Public-safe foreign-target compatibility for `CanEngageBy`/`CanFireAtBy`.
    /// Never calls native `fire_error` (which reads hidden infection/tank-bunker
    /// and other own-only target facts). It computes a conservative public
    /// compatibility from own firer weapon slots and public target type/armor/
    /// air/visibility/invulnerability/position facts. If a publicly compatible
    /// weapon slot is parasitic, psychedelic, spawner, or a Unit target is
    /// attacked by a <384-lepton weapon (where hidden infection or tank-bunker
    /// state could change native T24/T26/T50), the slot is not given a 0/1
    /// verdict; the pair answers Unsupported (Unknown) unless another public-safe
    /// slot is compatible. Foreign jumpjet targets also answer Unknown because
    /// their Deployed state is own-only/HIDDEN.
    fn public_foreign_pair_read(&self, target: &GameEntity, firer: u64, check_range: bool) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let Some(firer_entity) = sim.entities().get(firer) else {
            return (0, Status::Ok);
        };
        if firer_entity.owner() != house {
            return (0, Status::Ok);
        }
        let target_id = target.stable_id();
        let Some((target_entity, _)) = sim.entities().get_with_status(target_id) else {
            return (0, Status::Ok);
        };
        if sim.entities().in_limbo(target_id)
            || !sim.entities().is_alive(target_id)
            || !sim.entities().hot_of(target_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if self.visible_enemy_invulnerable_read(target_entity).0 != 0 {
            return (0, Status::Ok);
        }
        let target_type = entity_object_type(sim.interner(), target_entity, self.rules);
        if target_type.is_some_and(|ty| ty.invisible_in_game) {
            return (0, Status::Ok);
        }
        // Foreign Deployed is own-only HIDDEN; jumpjet air/ground changes rules.
        if target_type.is_some_and(|ty| ty.jumpjet) {
            return (0, Status::Unsupported);
        }
        let Some(unit_type) = entity_object_type(sim.interner(), firer_entity, self.rules) else {
            return (0, Status::Ok);
        };
        let air = target_entity.category() == EntityCategory::Aircraft
            || target_type.is_some_and(|ty| ty.balloon_hover);
        if unit_type.naval && !air {
            return (0, Status::Ok);
        }
        let armour = target_type.map_or(
            crate::rules::armor::ArmorId::default(),
            |ty| ty.armor_id(),
        );
        let dx = (i64::from(firer_entity.position.rx()) - i64::from(target_entity.position.rx())) * 256;
        let dy = (i64::from(firer_entity.position.ry()) - i64::from(target_entity.position.ry())) * 256;
        let distance_sq = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy));
        let check_weapon = |weapon: &crate::rules::weapon_type::WeaponType| -> Result<bool, ()> {
            if weapon.never_use {
                return Ok(false);
            }
            let Some(projectile) = self.rules.weapon_projectile(weapon) else {
                return Ok(false);
            };
            if !(if air { projectile.aa } else { projectile.ag }) {
                return Ok(false);
            }
            let Some(warhead) = self.rules.weapon_warhead(weapon) else {
                return Ok(false);
            };
            let multiplier = f64::from_bits(warhead.interaction(armour).multiplier().bits());
            if multiplier == 0.0 {
                return Ok(false);
            }
            let risky = warhead.parasite
                || warhead.psychedelic
                || weapon.spawner
                || (target_entity.category() == EntityCategory::Unit && weapon.range_leptons < 384);
            if risky {
                return Err(());
            }
            if check_range {
                let in_range = if weapon.range_leptons == -512 {
                    true
                } else if weapon.range_leptons < 0 {
                    false
                } else {
                    let range = i64::from(weapon.range_leptons);
                    distance_sq <= range.saturating_mul(range)
                };
                if !in_range {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let mut saw_unknown = false;
        let mut compatible = false;
        if unit_type.gunner {
            if let Some(weapon) = crate::sim::combat::combat_weapon::current_weapon(
                firer_entity,
                unit_type,
                sim.entities(),
                self.rules,
                sim.interner(),
            ) {
                match check_weapon(weapon) {
                    Ok(true) => compatible = true,
                    Ok(false) => {}
                    Err(()) => saw_unknown = true,
                }
            }
        } else {
            for slot in 0..unit_type.weapon_record_count() {
                let Ok(index) = i32::try_from(slot) else {
                    continue;
                };
                let Some(weapon) = crate::sim::combat::combat_weapon::weapon_for_index(
                    unit_type,
                    firer_entity.veterancy.rank(),
                    index,
                )
                .and_then(|record| record.weapon(self.rules))
                else {
                    continue;
                };
                match check_weapon(weapon) {
                    Ok(true) => compatible = true,
                    Ok(false) => {}
                    Err(()) => saw_unknown = true,
                }
            }
        }
        if compatible {
            return (1, Status::Ok);
        }
        if saw_unknown {
            return (0, Status::Unsupported);
        }
        (0, Status::Ok)
    }

    /// Pair `CanHurtBy`: safe native `can_hurt` compatibility over public rules
    /// and own/visible facts only: visible hostile invulnerability excluded;
    /// target air rule; gunner live weapon else type weapon slots; !never_use,
    /// projectile ag/aa, warhead armor multiplier != 0, modeled spawner
    /// missile warhead; returns 0 conservatively for naval special targeting.
    /// Validate the deploy query terms: own live unit maker (view.object) with a
    /// DeploysInto building type exactly matching the query yard type
    /// (view.placing). Foreign/hidden/dead/non-deployable or mismatched cases
    /// are Unknown/refused, never a fabricated deploy admission.
    fn deploy_terms<'s>(
        &'s self,
        at: View,
    ) -> Result<
        (
            u64,
            &'s GameEntity,
            &'s crate::rules::object_type::ObjectType,
        ),
        (i64, Status),
    > {
        let Some(maker_id) = at.object else {
            return Err((0, Status::Unsupported));
        };
        let Some((maker, status)) = self.sim.entities().get_with_status(maker_id) else {
            return Err((0, Status::Unsupported));
        };
        if maker.owner() != self.house() {
            return Err(HIDDEN);
        }
        if !maker.category().is_unit()
            || !status.is_active()
            || status.in_limbo()
            || status.is_dying()
            || !self
                .sim
                .entities()
                .hot_of(maker_id)
                .is_some_and(|hot| hot.health().current() > 0)
        {
            return Err((0, Status::Unsupported));
        }
        let Some(yard_id) = at.placing else {
            return Err((0, Status::Unsupported));
        };
        let Some(yard) = i32::try_from(yard_id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
        else {
            return Err((0, Status::NotFound));
        };
        if yard.category != crate::rules::object_type::ObjectCategory::Building {
            return Err((0, Status::Unsupported));
        }
        let Some(maker_yard) = crate::sim::world::deploys_into(
            self.sim.interner(),
            maker,
            self.rules,
        ) else {
            return Err((0, Status::Unsupported));
        };
        if !maker_yard.id.eq_ignore_ascii_case(&yard.id) {
            return Err((0, Status::Unsupported));
        }
        Ok((maker_id, maker, yard))
    }

    /// Safe DeployAdmitsAt: own live DeploysInto maker, matching yard type,
    /// queried cell is the prospective unit cell. Mirrors native
    /// deploy_site_admits_at with the maker lifted, but refuses to read hidden
    /// occupancy/map: every foundation cell must be currently visible; hidden or
    /// disguised occupants answer Unsupported; missing terrain/path/overlay/
    /// playfield authority Unsupported; off-map origin/foundation and visible
    /// blockers/non-buildable cells answer 0. No build-area requirement.
    fn deploy_admits_at_read(&self, (x, y): (u16, u16), at: View) -> (i64, Status) {
        let (maker_id, _maker, yard) = match self.deploy_terms(at) {
            Ok(terms) => terms,
            Err(answer) => return answer,
        };
        let Some(terrain) = self.sim.resolved_terrain() else {
            return (0, Status::Unsupported);
        };
        if terrain.cell(x, y).is_none() {
            return (0, Status::NotFound);
        }
        if !self.cell_in_sight(x, y) {
            return HIDDEN;
        }
        // Native Observation::deploy_admits_at -> deploy_site_admits_at ->
        // deploy_origin_from_unit_cell: shift NW one only when the foundation is
        // wider/taller than 2 (a 2x2 foundation keeps the unit cell). This matches
        // world::deploy_origin and actual UnitClass::Deploy. mcv_deploy::try_to_deploy
        // (AI fallback site search) uses an unconditional (-1,-1); it is a separate
        // native helper and does not define this Observation method's origin.
        let (width, height) = yard.foundation.dimensions();
        let (ox, oy) = if width > 2 || height > 2 {
            (x.wrapping_sub(1), y.wrapping_sub(1))
        } else {
            (x, y)
        };
        let origin = (ox as i16, oy as i16);
        if origin == (0, 0) && !yard.place_anywhere {
            return (0, Status::Ok);
        }
        let reader = self.reader();
        // Native can_place_building_at does not consult PathGrid::is_walkable.
        // Foundation admissibility is is_clear_to_build (terrain/overlay/land/
        // occupancy/playfield); path_grid is required here only as authority for
        // LiftedUnit::of(maker) ground-occupation lift. A blocked PathGrid cell
        // therefore does not by itself refuse a buildable foundation.
        if reader.path_grid.is_none() {
            return (0, Status::Unsupported);
        }
        if reader.overlay_grid.is_none() {
            return (0, Status::Unsupported);
        }
        let Some(bounds) = reader.playfield_bounds else {
            return (0, Status::Unsupported);
        };
        let fog = reader.fog;
        if fog.width() == 0 || fog.height() == 0 {
            return (0, Status::Unsupported);
        }
        let mut cells = Vec::new();
        for (dx, dy) in yard.foundation.cell_offsets() {
            let (Ok(cx), Ok(cy)) = (
                u16::try_from(i32::from(origin.0) + i32::from(dx)),
                u16::try_from(i32::from(origin.1) + i32::from(dy)),
            ) else {
                return (0, Status::Ok);
            };
            if terrain.cell(cx, cy).is_none() {
                return (0, Status::Ok);
            }
            if cx >= fog.width() || cy >= fog.height() {
                // On-map footprint cell absent from the viewer's fog buffer:
                // unseen footprint, not a safe zero.
                return HIDDEN;
            }
            if !self.cell_in_sight(cx, cy) {
                return HIDDEN;
            }
            let inside = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(cx), i32::from(cy)),
                Some(bounds),
                Some(terrain),
            );
            if !inside {
                return (0, Status::Ok);
            }
            cells.push((cx, cy));
        }
        // Native can_place_building_at returns true immediately for PlaceAnywhere
        // before reading terrain/occupancy. This safe fact still requires the
        // candidate and every foundation cell to be on-map, in sight and
        // authority present (above), then returns 1 without reading occupancy; a
        // hidden/foreign footprint can never return 1 through PlaceAnywhere. Off-map
        // footprint cells conservatively answer 0 (native early return would say true).
        if yard.place_anywhere {
            return (1, Status::Ok);
        }
        // Whatever stands on the footprint blocks, seen or not: a different
        // answer for a cloaked or disguised unit would give it away.
        let lifted = crate::sim::build_site::LiftedUnit::of(self.sim, maker_id);
        let native_cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let speed_type = crate::sim::build_site::building_speed_type(yard);
        let to_tile = crate::sim::build_site::resolved_to_tile(terrain, yard);
        let mut admitted = false;
        let mut refused = false;
        for &(cx, cy) in &cells {
            let identity = native_cells.lookup((cx as i16, cy as i16));
            let clear = crate::sim::build_site::is_clear_to_build(
                reader.playfield_bounds,
                reader.object_placement_scope_depth,
                reader.occupancy,
                reader.raw_occupation,
                reader.entities,
                reader.interner,
                reader.terrain_objects,
                reader.session,
                reader.debug_tools,
                reader.houses,
                Some(terrain),
                reader.overlay_grid,
                self.rules,
                None,
                identity,
                speed_type,
                Some(yard),
                None,
                Some(&native_cells),
                Some(&lifted),
            );
            if clear {
                admitted = true;
            } else {
                refused = true;
            }
        }
        let clear = if to_tile { admitted } else { !refused };
        (i64::from(clear), Status::Ok)
    }

    /// Safe DeploySiteAdmits: cell-membership projection of native
    /// deploy_site_admits. Returns the DeployAdmitsAt answer only at the own
    /// maker's current cell; any other currently visible cell answers 0 (native
    /// deploy_site_admits has no cell argument and always tests the maker cell).
    fn deploy_site_admits_read(&self, (x, y): (u16, u16), at: View) -> (i64, Status) {
        let (_maker_id, maker, _yard) = match self.deploy_terms(at) {
            Ok(terms) => terms,
            Err(answer) => return answer,
        };
        let Some(terrain) = self.sim.resolved_terrain() else {
            return (0, Status::Unsupported);
        };
        if terrain.cell(x, y).is_none() {
            return (0, Status::NotFound);
        }
        if !self.cell_in_sight(x, y) {
            return HIDDEN;
        }
        if (x, y) != (maker.position.rx(), maker.position.ry()) {
            return (0, Status::Ok);
        }
        self.deploy_admits_at_read((x, y), at)
    }

    fn eligible_factory_cell_read(&self, (x, y): (u16, u16), at: View) -> (i64, Status) {
        let Some(product_id) = at.placing else {
            return (0, Status::Unsupported);
        };
        let Some(product) = i32::try_from(product_id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
        else {
            return (0, Status::NotFound);
        };
        let Some(terrain) = self.sim.resolved_terrain() else {
            return (0, Status::Unsupported);
        };
        if terrain.cell(x, y).is_none() {
            return (0, Status::NotFound);
        }
        if !self.cell_in_sight(x, y) {
            return HIDDEN;
        }
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellObjectMember;
        let reader = self.reader();
        let house = self.house();
        let mut candidates = Vec::new();
        for member in crate::sim::world::cell_objects(
            reader.occupancy,
            reader.terrain_objects,
            (x, y),
            MovementLayer::Ground,
        ) {
            let CellObjectMember::Entity(id) = member else {
                continue;
            };
            let Some((entity, status)) = self.sim.entities().get_with_status(id) else {
                continue;
            };
            if entity.owner() != house
                || !entity.category().is_structure()
                || status.in_limbo()
            {
                continue;
            }
            if entity.position.rx() != x || entity.position.ry() != y {
                continue;
            }
            candidates.push(id);
        }
        if candidates.is_empty() {
            return (0, Status::Ok);
        }
        let eligible = self.sim.eligible_factories(self.rules, house, product);
        let found = candidates.iter().any(|id| eligible.contains(id));
        (i64::from(found), Status::Ok)
    }

    fn foreign_yard_read(&self, entity: &GameEntity) -> (i64, Status) {
        if !entity.category().is_structure() {
            return (0, Status::Ok);
        }
        let Some(ty) = entity_object_type(self.sim.interner(), entity, self.rules) else {
            return (0, Status::Unsupported);
        };
        if !ty.build_const_eligible() {
            return (0, Status::Ok);
        }
        let Some(house) = self.sim.houses().get(&self.house()) else {
            return (0, Status::Gone);
        };
        let Some(country_id) = house.country() else {
            // Native foreign_yard returns false when Observation::country() is None.
            return (0, Status::Ok);
        };
        let country = self.sim.interner().resolve(country_id);
        let mask = self.rules.house_type_mask(&ty.owner);
        let foreign = mask != 0 && (mask & self.rules.country_owner_mask(country)) == 0;
        (i64::from(foreign), Status::Ok)
    }

    fn building_perimeter_row_read(&self, (x, y): (u16, u16), at: View) -> (i64, Status) {
        // Append-only GAP_ABI 417: native perimeter_geometry ring around the
        // own viewpoint structure foundation (dy-major/dx-minor, skip interior,
        // dx/dy in -1..=w/h), then current seat sight + in-playfield +
        // ground-walkable PathGrid. The candidate cell must be currently
        // visible (fogged or remembered-only HIDDEN). Own structure viewpoint
        // only; no hidden entity/occupant state is read.
        if at.house.is_some_and(|house| house != self.index) {
            return HIDDEN;
        }
        let Some(terrain) = self.sim.resolved_terrain() else {
            return (0, Status::Unsupported);
        };
        if terrain.cell(x, y).is_none() {
            return (0, Status::NotFound);
        }
        if !self.cell_in_sight(x, y) {
            return HIDDEN;
        }
        let Some(target_id) = at.object else {
            return (0, Status::Unsupported);
        };
        let Some((building, _)) = self.sim.entities().get_with_status(target_id) else {
            return (0, Status::Gone);
        };
        if building.owner() != self.house() {
            return HIDDEN;
        }
        if !building.category().is_structure() {
            return (0, Status::Unsupported);
        }
        if self.sim.entities().in_limbo(target_id)
            || !self.sim.entities().hot_of(target_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let Some(ty) = entity_object_type(self.sim.interner(), building, self.rules) else {
            return (0, Status::Unsupported);
        };
        let Some(bounds) = self.sim.playfield_bounds() else {
            return (0, Status::Unsupported);
        };
        let Some(grid) = self.sim.path_grid() else {
            return (0, Status::Unsupported);
        };
        let (w, h) = ty.foundation.dimensions();
        let (w, h) = (w.max(1) as i32, h.max(1) as i32);
        let dx = i32::from(x) - i32::from(building.position.rx());
        let dy = i32::from(y) - i32::from(building.position.ry());
        if dx < -1 || dx > w || dy < -1 || dy > h {
            return (0, Status::Ok);
        }
        if dx >= 0 && dx < w && dy >= 0 && dy < h {
            return (0, Status::Ok);
        }
        let inside = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(x), i32::from(y)),
            Some(bounds),
            Some(terrain),
        );
        (i64::from(inside && grid.is_walkable(x, y)), Status::Ok)
    }

    fn occupiable_buildings_read(&self, entity: &GameEntity) -> (i64, Status) {
        if !entity.category().is_structure() {
            return (0, Status::Ok);
        }
        let id = entity.stable_id();
        if self.sim.entities().in_limbo(id)
            || !self.sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let Some(ty) = entity_object_type(self.sim.interner(), entity, self.rules) else {
            return (0, Status::Unsupported);
        };
        if !ty.can_be_occupied {
            return (0, Status::Ok);
        }
        let taken = u32::try_from(entity.passenger_role().occupants().count()).unwrap_or(u32::MAX);
        let room = ty.max_number_occupants.saturating_sub(taken);
        (i64::from(room > 0), Status::Ok)
    }

    /// Current member count and total person capacity for a garrisonable
    /// structure or an enterable Unit/Aircraft transport. The visibility/owner
    /// gate is enforced by the dispatcher before this helper.
    fn occupant_read(&self, entity: &GameEntity, name: &str) -> (i64, Status) {
        let Some(object) = entity_object_type(self.sim.interner(), entity, self.rules) else {
            return (0, Status::Unsupported);
        };
        let role = entity.passenger_role();
        if entity.category().is_structure() {
            if !object.can_be_occupied {
                return (0, Status::Ok);
            }
            if name == "OccupantCount" {
                (i64::from(role.occupants().count().max(0)), Status::Ok)
            } else {
                (i64::from(object.max_number_occupants), Status::Ok)
            }
        } else if entity.category().is_unit() || entity.category().is_aircraft() {
            if object.passengers <= 0 {
                return (0, Status::Ok);
            }
            if name == "OccupantCount" {
                (
                    i64::from(role.passenger_count()) + i64::from(role.occupants().count().max(0)),
                    Status::Ok,
                )
            } else {
                (i64::from(object.passengers), Status::Ok)
            }
        } else {
            (0, Status::Ok)
        }
    }

    fn incoming_shot_warhead_ref(&self, projectile: &Projectile) -> Option<i64> {
        let name = self.sim.interner().resolve(projectile.payload().warhead);
        let index = self.rules.warhead_index(name)?;
        Some(type_ref(NAME_WARHEAD, index))
    }

    /// Lawful incoming row, shared by direct reads and query aggregation.
    /// Non-own projectiles must pass the public impact gate; hidden projectiles
    /// and delayed foreign nuke correlations are never counted or revealed.
    fn public_incoming_row(
        &self,
        projectile_id: u64,
        projectile: &Projectile,
    ) -> Option<IncomingShotRow> {
        if !self.projectile_exists(projectile) {
            return None;
        }
        let source_owner = self.sim.entities().get(projectile.source_id()).map(GameEntity::owner);
        if source_owner != Some(self.house())
            && (self.delayed_nuke_projectile(projectile)
                || self.projectile_impact_read(projectile, false).1 != Status::Ok)
        {
            // Public strike warnings identify cells, not a targeted object.
            return None;
        }
        let aim = projectile.last_target_position();
        let position = projectile.position();
        Some(IncomingShotRow {
            projectile_id,
            source_id: projectile.source_id(),
            aim: (aim.x, aim.y),
            frames: shot_projection_frames(
                (aim.x, aim.y),
                (position.x, position.y),
                projectile.speed_leptons_per_frame(),
            ),
            homing: projectile.tracks_target(),
            warhead_ref: self.incoming_shot_warhead_ref(projectile),
            damage: projectile.payload().area_damage(),
        })
    }

    /// The legacy fields expose count and a single earliest row. A streaming
    /// minimum preserves the (frames, id) tie-break without sorting/allocation.
    fn incoming_shots_for(&self, target_id: u64) -> IncomingShotSummary {
        if let Some(batch) = self.batch {
            if let Some(index) = batch.incoming.get_or_init(|| self.build_incoming_index()) {
                return index.get(&target_id).copied().unwrap_or_default();
            }
        }
        let mut summary = IncomingShotSummary::default();
        for (&id, projectile) in self.sim.projectiles().iter() {
            if projectile.target().object_id() == Some(target_id) {
                if let Some(row) = self.public_incoming_row(id, projectile) {
                    summary.push(row);
                }
            }
        }
        summary
    }

    fn build_incoming_index(&self) -> Option<BTreeMap<u64, IncomingShotSummary>> {
        let mut index = BTreeMap::<u64, IncomingShotSummary>::new();
        let house = self.house();
        for (&id, projectile) in self.sim.projectiles().iter() {
            let Some(target_id) = projectile.target().object_id() else { continue };
            if !self.sim.entities().get(target_id).is_some_and(|target| target.owner() == house) {
                continue;
            }
            let Some(row) = self.public_incoming_row(id, projectile) else { continue };
            if index.len() >= MAX_BATCH_KEYS && !index.contains_key(&target_id) {
                return None;
            }
            index.entry(target_id).or_default().push(row);
        }
        Some(index)
    }

    fn incoming_shot_read(&self, entity: &GameEntity, name: &str) -> (i64, Status) {
        let summary = self.incoming_shots_for(entity.stable_id());
        let primary = summary.primary.as_ref();
        match name {
            "IncomingShotCount" => (summary.count as i64, Status::Ok),
            "IncomingShotMinFrames" => (
                primary.map_or(-1, |row| i64::from(row.frames)),
                Status::Ok,
            ),
            "IncomingShotHoming" => (
                primary.map_or(-1, |row| i64::from(row.homing)),
                Status::Ok,
            ),
            "IncomingShotDamage" => (
                primary.map_or(-1, |row| i64::from(row.damage)),
                Status::Ok,
            ),
            "IncomingShotWarhead" => match primary {
                None => (0, Status::Ok),
                Some(row) => row
                    .warhead_ref
                    .map_or((0, Status::Unsupported), |value| (value, Status::Ok)),
            },
            "IncomingShotImpactCell" => match primary {
                None => (0, Status::Ok),
                Some(row) => match (
                    u16::try_from(row.aim.0.div_euclid(256)),
                    u16::try_from(row.aim.1.div_euclid(256)),
                ) {
                    (Ok(x), Ok(y)) => (cell_ref(x, y), Status::Ok),
                    _ => (0, Status::Gone),
                },
            },
            "IncomingShotSource" => match primary {
                None => (0, Status::Ok),
                Some(row) => match self.sim.entities().get(row.source_id) {
                    None => (0, Status::Ok),
                    Some(source) if source.owner() == self.house() => {
                        (row.source_id as i64, Status::Ok)
                    }
                    Some(_) => HIDDEN,
                },
            },
            "IncomingShotProjectile" => (
                primary.map_or(0, |row| row.projectile_id as i64),
                Status::Ok,
            ),
            _ => (0, Status::Unsupported),
        }
    }

    fn can_hurt_by_read(&self, target: &GameEntity, unit: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let Some(unit_entity) = sim.entities().get(unit) else {
            return (0, Status::Ok);
        };
        if unit_entity.owner() != house {
            return (0, Status::Ok);
        }
        let target_id = target.stable_id();
        let Some((target_entity, _)) = sim.entities().get_with_status(target_id) else {
            return (0, Status::Ok);
        };
        if self.visible_enemy_invulnerable_read(target_entity).0 != 0 {
            return (0, Status::Ok);
        }
        let Some(unit_type) = entity_object_type(sim.interner(), unit_entity, self.rules) else {
            return (0, Status::Ok);
        };
        let target_type = entity_object_type(sim.interner(), target_entity, self.rules);
        // Foreign jumpjet Deployed is own-only (HIDDEN): never read it to choose
        // ag/aa; answer Unknown for that target shape.
        if target.owner() != house && target_type.is_some_and(|ty| ty.jumpjet) {
            return (0, Status::Unsupported);
        }
        let air = target_entity.category() == EntityCategory::Aircraft
            || target_type.is_some_and(|ty| {
                ty.balloon_hover || (ty.jumpjet && !target_entity.is_deployed())
            });
        // Naval special targeting/underwater maritime selection is left
        // Unknown (conservative false) instead of guessing.
        if unit_type.naval && !air {
            return (0, Status::Ok);
        }
        let armour = target_type.map_or(
            crate::rules::armor::ArmorId::default(),
            |ty| ty.armor_id(),
        );
        let weapon_answers = |weapon: &crate::rules::weapon_type::WeaponType| -> bool {
            if weapon.never_use {
                return false;
            }
            if !self.rules.weapon_projectile(weapon).is_some_and(|projectile| {
                if air { projectile.aa } else { projectile.ag }
            }) {
                return false;
            }
            if weapon.spawner {
                if let Some(family) = unit_type.spawns.as_deref()
                    .filter(|name| !name.is_empty())
                    .and_then(|name| self.rules.missile_spawn.family_of(name))
                {
                    let missile = self.rules.missile_spawn.params(family);
                    return missile.damage > 0
                        && self.rules.warhead(&missile.warhead).is_some_and(|warhead| {
                            f64::from_bits(warhead.interaction(armour).multiplier().bits()) != 0.0
                        });
                }
            }
            let Some(warhead) = self.rules.weapon_warhead(weapon) else {
                return false;
            };
            f64::from_bits(warhead.interaction(armour).multiplier().bits()) != 0.0
        };
        let hurts = if unit_type.gunner {
            crate::sim::combat::combat_weapon::current_weapon(
                unit_entity, unit_type, sim.entities(), self.rules, sim.interner(),
            )
            .is_some_and(weapon_answers)
        } else {
            (0..unit_type.weapon_record_count()).any(|slot| {
                let Ok(index) = i32::try_from(slot) else {
                    return false;
                };
                crate::sim::combat::combat_weapon::weapon_for_index(
                    unit_type,
                    unit_entity.veterancy.rank(),
                    index,
                )
                .and_then(|record| record.weapon(self.rules))
                .is_some_and(weapon_answers)
            })
        };
        (i64::from(hurts), Status::Ok)
    }

    /// Pair `C4PlantableBy`: own C4 attacker viewpoint against own or currently
    /// visible non-disguised target building; mirrors the read-only PlantC4
    /// command admission gate (holds_c4 rank ability, attacker not deployed,
    /// target structure live/healthy/non-dying CanC4 and not InvisibleInGame,
    /// not invulnerable, valid nav target coordinate). Does not issue a command
    /// or read hidden occupants/upgrades/map state.
    fn c4_plantable_by_read(&self, target: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let target_id = target.stable_id();
        let Some(actor_entity) = sim.entities().get_if_object_alive(actor) else {
            return (0, Status::Ok);
        };
        if actor_entity.owner() != house || actor_entity.is_deployed() {
            return (0, Status::Ok);
        }
        let Some(actor_type) = entity_object_type(sim.interner(), actor_entity, self.rules) else {
            return (0, Status::Ok);
        };
        if !crate::sim::combat::veterancy::holds_c4(actor_entity.veterancy.rank_kind(), actor_type) {
            return (0, Status::Ok);
        }
        let Some((target_entity, target_status)) = sim.entities().get_with_status(target_id) else {
            return (0, Status::Ok);
        };
        if !target_entity.category().is_structure()
            || !sim.entities().is_alive(target_id)
            || sim.entities().in_limbo(target_id)
            || target_status.is_dying()
            || !sim.entities().hot_of(target_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let Some(target_type) = entity_object_type(sim.interner(), target_entity, self.rules) else {
            return (0, Status::Ok);
        };
        if !target_type.can_c4 || target_type.invisible_in_game {
            return (0, Status::Ok);
        }
        if crate::sim::superweapon::invulnerability::is_invulnerable(
            sim.entities().invulnerability(target_id).as_ref(),
            sim.session().binary_frame(),
        ) {
            return (0, Status::Ok);
        }
        if crate::sim::movement::nav_target_coordinate(
            crate::sim::components::NavTargetRef::object(target_id),
            Some(actor),
            sim.entities(),
            sim.voxel_anims(),
            sim.terrain_objects(),
            sim.resolved_terrain(),
            Some((self.rules, sim.interner())),
        )
        .is_err()
        {
            return (0, Status::Ok);
        }
        (1, Status::Ok)
    }

    /// Visible hostile foreign object helper for parasite pair ACL: current
    /// sight as-itself, non-passive, non-allied. Own objects are handled by
    /// callers and are never classified by this helper.
    fn visible_hostile_object(&self, entity: &GameEntity, status: HotStatus) -> bool {
        if entity.owner() == self.house() {
            return false;
        }
        if self.sim.houses().get(&entity.owner()).is_some_and(|h| h.multiplay_passive()) {
            return false;
        }
        let allied = crate::map::houses::ally_test(
            self.sim.house_alliances().as_map(),
            self.sim.interner().resolve(self.house()),
        );
        if allied(self.sim.interner().resolve(entity.owner())) {
            return false;
        }
        matches!(self.sight(entity, status), Sight::AsItself)
    }

    /// Pair `EngineerTakesInOne`: own engineer actor viewpoint against an own
    /// or currently visible non-disguised building subject; mirrors native
    /// `engineer_takes_in_one` (own actor, observed target, and
    /// `engineer_building_action` == Capture). Non-human module seats use the
    /// module-seat control projection of the same native action body; human
    /// seats use `engineer_building_action`.
    fn engineer_takes_in_one_read(&self, target: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let target_id = target.stable_id();
        let Some(actor_entity) = sim.entities().get(actor) else {
            return (0, Status::Ok);
        };
        if actor_entity.owner() != house {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(target_id)
            || sim.entities().in_limbo(target_id)
            || !sim.entities().hot_of(target_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if target.owner() != house {
            // Foreign building hidden state can affect Capture vs non-Capture:
            // passive occupied targets read own-only Warping (is_warped_out),
            // and Ares enemy-capture reads the unexposed initial_owner. Be
            // conservative (Unknown) in those branches; plain non-Ares
            // non-passive capture still depends only on public type/health.
            if let Some(target_type) = entity_object_type(sim.interner(), target, self.rules) {
                let owner_passive = sim
                    .houses()
                    .get(&target.owner())
                    .is_some_and(|h| h.multiplay_passive());
                let allied = sim
                    .house_alliances()
                    .is_allied(sim.interner(), house, target.owner());
                let hidden_dependency = (self.rules.ares() && !allied)
                    || (owner_passive && target_type.can_be_occupied);
                if target_type.capturable
                    && !target_type.bridge_repair_hut
                    && hidden_dependency
                {
                    return (0, Status::Unsupported);
                }
            }
        }
        let action = if sim.houses().get(&house).is_some_and(|h| h.is_human() || h.player_control() || h.is_defeated()) {
            sim.engineer_building_action(actor, target_id, self.rules)
        } else {
            sim.module_seat_engineer_building_action(house, actor, target_id, self.rules)
        };
        (i64::from(matches!(action, Some(crate::sim::world::EngineerBuildingAction::Capture))), Status::Ok)
    }

    /// Pair `ParasiteReachAgainst`: returns 1 when native
    /// `parasite_reach_against(rules, attacker, victim) > 0` (compatibility
    /// boolean; numeric range cells cannot be returned through the current
    /// Query/get view shape). Both objects must be own or currently visible
    /// hostile non-disguised live contacts; native parasite infection,
    /// can_engage, parasitic warhead armor fire/multiplier, projectile ag/aa
    /// by the aircraft/jumpjet-deployed air rule, and ceil range > 0 are
    /// checked. Returns 0 for incompatible/unknown; never reads hidden state.
    fn parasite_reach_against_read(&self, victim: &GameEntity, attacker: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let victim_id = victim.stable_id();
        let Some((victim_entity, victim_status)) = sim.entities().get_with_status(victim_id) else {
            return (0, Status::Ok);
        };
        let Some((attacker_entity, attacker_status)) = sim.entities().get_with_status(attacker) else {
            return (0, Status::Ok);
        };
        let observable = |entity: &GameEntity, status: HotStatus| -> bool {
            let id = entity.stable_id();
            sim.entities().is_alive(id)
                && !sim.entities().in_limbo(id)
                && sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
                && (entity.owner() == house || self.visible_hostile_object(entity, status))
        };
        if !observable(victim_entity, victim_status) || !observable(attacker_entity, attacker_status) {
            return (0, Status::Ok);
        }
        if !crate::sim::combat::parasite_can_infect(
            sim.entities(),
            sim.interner(),
            sim.resolved_terrain(),
            attacker,
            Some(victim_id),
            self.rules,
        ) {
            return (0, Status::Ok);
        }
        if self.can_engage_pair(attacker, victim_id) != Some(true) {
            return (0, Status::Ok);
        }
        let Some(attacker_type) = entity_object_type(sim.interner(), attacker_entity, self.rules) else {
            return (0, Status::Ok);
        };
        let Some(target_type) = entity_object_type(sim.interner(), victim_entity, self.rules) else {
            return (0, Status::Ok);
        };
        let air = target_type.category == crate::rules::object_type::ObjectCategory::Aircraft
            || target_type.balloon_hover
            || (target_type.jumpjet && !victim_entity.is_deployed());
        let slot_count = if attacker_type.gunner { 1 } else { attacker_type.weapon_record_count() };
        let mut max_cells = 0i32;
        for slot in 0..slot_count {
            let weapon = if attacker_type.gunner {
                if slot == 0 {
                    crate::sim::combat::combat_weapon::current_weapon(
                        attacker_entity, attacker_type, sim.entities(), self.rules, sim.interner(),
                    )
                } else {
                    None
                }
            } else {
                let Ok(index) = i32::try_from(slot) else { continue; };
                crate::sim::combat::combat_weapon::get_weapon(
                    attacker_entity, attacker_type, index, sim.entities(), self.rules, sim.interner(),
                )
            };
            let Some(weapon) = weapon else { continue; };
            if weapon.never_use { continue; }
            let Some(warhead) = self.rules.weapon_warhead(weapon) else { continue; };
            if !warhead.parasite { continue; }
            let interaction = warhead.interaction(target_type.armor_id());
            if !interaction.can_fire() || !(f64::from_bits(interaction.multiplier().bits()) > 0.0) {
                continue;
            }
            let Some(projectile) = self.rules.weapon_projectile(weapon) else { continue; };
            if !(if air { projectile.aa } else { projectile.ag }) { continue; }
            let cells = weapon.range_leptons.max(0).saturating_add(255) / 256;
            max_cells = max_cells.max(cells);
        }
        (i64::from(max_cells > 0), Status::Ok)
    }

    /// mirrors native `can_enter_own_bunker` (actor/site own and
    /// order-admitted, Bunker= site with empty occupant and neither building
    /// up nor down, and can_load_query(site, actor) == Roger). Own-only; no
    /// foreign/hidden occupant state is read.
    fn bunker_entry_pair_read(&self, site: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let site_id = site.stable_id();
        let Some(actor_entity) = sim.entities().get(actor) else {
            return (0, Status::Ok);
        };
        if site.owner() != house || actor_entity.owner() != house {
            return (0, Status::Ok);
        }
        if !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !crate::sim::world::order_actor_admits(sim.entities(), site_id)
        {
            return (0, Status::Ok);
        }
        let Some(hot) = sim.entities().hot_of(site_id) else {
            return (0, Status::Ok);
        };
        let Some(object) = entity_object_type(sim.interner(), site, self.rules) else {
            return (0, Status::Ok);
        };
        if !object.bunker
            || site.bunker.occupant().is_some()
            || site.building_up(hot.mission())
            || site.building_down(hot.mission())
        {
            return (0, Status::Ok);
        }
        let admitted = load_here_for(sim, self.rules, actor, site_id);
        (i64::from(admitted), Status::Ok)
    }

    /// Pair `OwnBunkerContact`: own site subject + own actor viewpoint; both
    /// own, actor radio slot 0 == site, site alive/non-limbo/health>0 and site
    /// radio slot 0 == actor. No foreign radio or hidden occupant is read.
    fn own_bunker_contact_read(&self, site: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let site_id = site.stable_id();
        let Some(actor_entity) = sim.entities().get(actor) else {
            return (0, Status::Ok);
        };
        if site.owner() != house || actor_entity.owner() != house {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(site_id)
            || sim.entities().in_limbo(site_id)
            || !sim.entities().hot_of(site_id).is_some_and(|hot| hot.health().current() > 0)
            || !sim.entities().is_alive(actor)
            || sim.entities().in_limbo(actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let actor_slot = actor_entity.seldom.radio_contacts.slot(0);
        let site_slot = site.seldom.radio_contacts.slot(0);
        let contact = actor_slot == Some(site_id) && site_slot == Some(actor);
        (i64::from(contact), Status::Ok)
    }

    /// Visible foreign `IntelligenceContact`: native super_actor_observable
    /// plus hostile/non-disguised contact. Public visible fields only; no
    /// hidden identity or disguised hostile real identity is exposed.
    fn intelligence_contact_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let id = entity.stable_id();
        if entity.owner() == house {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(id)
            || sim.entities().in_limbo(id)
            || !sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let (x, y) = (entity.position.rx(), entity.position.ry());
        if !self.cell_in_sight(x, y) {
            return (0, Status::Ok);
        }
        let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::Ok);
        };
        if object.invisible
            || (entity.category() == EntityCategory::Structure && object.invisible_in_game)
        {
            return (0, Status::Ok);
        }
        let owner = entity.owner();
        if sim.houses().get(&owner).is_some_and(|h| h.multiplay_passive()) {
            return (0, Status::Ok);
        }
        let allied = crate::map::houses::ally_test(
            sim.house_alliances().as_map(),
            sim.interner().resolve(house),
        );
        if allied(sim.interner().resolve(owner)) {
            return (0, Status::Ok);
        }
        let fully_cloaked = sim
            .entities()
            .cloak(entity.stable_id())
            .is_some_and(|cloak| cloak.is_fully_cloaked());
        if fully_cloaked && !sim.fog().has_sensor_for_house(house, x, y) {
            return (0, Status::Ok);
        }
        if entity.is_disguised_to(
            house,
            Some(sim.fog()),
            Some(sim.house_alliances()),
            sim.interner(),
        ) {
            return (0, Status::Ok);
        }
        (1, Status::Ok)
    }

    /// Resolve this seat house's superweapon instance and type for a
    /// `[SuperWeaponTypes]` index.
    fn own_super_instance(&self, index: usize)
        -> Option<(&crate::sim::superweapon::SuperWeaponInstance, &crate::rules::superweapon_type::SuperWeaponType)>
    {
        let name = self.rules.super_weapon_order.get(index)?;
        let sw = self.rules.super_weapon(name)?;
        let type_id = self.sim.interner().get(name)?;
        let instance = self.sim.super_weapons().get(&self.house())?.get(&type_id)?;
        Some((instance, sw))
    }

    /// Own superweapon native `own_super_eta`: 0 ready, >0 remaining charge
    /// frames, -1 when no ETA (inactive/suspended/manual/timer not positive).
    fn own_super_eta_read(&self, index: usize) -> (i64, Status) {
        let Some((instance, sw)) = self.own_super_instance(index) else {
            return (0, Status::Gone);
        };
        let ready = instance.is_active()
            && !instance.is_suspended()
            && if sw.use_charge_drain {
                instance.charge_drain_state() != 0
            } else {
                instance.is_ready()
            };
        if ready {
            return (0, Status::Ok);
        }
        if !instance.is_active() || instance.is_suspended() || sw.manual_control {
            return (-1, Status::Ok);
        }
        let left = instance.charge_remaining(self.sim.session().binary_frame() as i32);
        if left > 0 {
            (i64::from(left), Status::Ok)
        } else {
            (-1, Status::Ok)
        }
    }

    /// Own superweapon retained instance state (provisional Fast Track
    /// 476..481): suspend / charge-drain / one-time / can-lose flags, the
    /// per-building charge owner and the count of tracked secondary charges.
    /// Own-only; foreign super references were refused HIDDEN. Constructed
    /// ungranted instances keep their stored native defaults.
    fn own_super_state_read(&self, index: usize, name: &str) -> (i64, Status) {
        let Some((instance, _)) = self.own_super_instance(index) else {
            return (0, Status::Gone);
        };
        let value = match name {
            "SuperSuspended" => i64::from(instance.is_suspended()),
            "SuperChargeDrainState" => i64::from(instance.charge_drain_state()),
            "SuperOneTime" => i64::from(instance.is_one_time()),
            "SuperCanLose" => i64::from(instance.can_lose()),
            "SuperChargeOwner" => instance.charge_owner().map_or(0, |building| building as i64),
            "SuperBuildingChargeCount" => {
                i64::try_from(instance.building_charge_count()).unwrap_or(i64::MAX)
            }
            _ => return (0, Status::Unsupported),
        };
        (value, Status::Ok)
    }

    /// Own superweapon native `chrono_source_cell` (SuperClass+0x62),
    /// encoded as a cell reference.
    fn chrono_source_cell_read(&self, index: usize) -> (i64, Status) {
        let Some((instance, _)) = self.own_super_instance(index) else {
            return (0, Status::Gone);
        };
        let (x, y) = instance.chrono_cell();
        (cell_ref(x, y), Status::Ok)
    }

    /// Own superweapon pair `OwnChronoEligible`: own actor viewpoint against
    /// own superweapon reference. Native non-Ares conditions; Ares form answers
    /// Unsupported (Unknown). Guest owned_by_hand is a separate consumer gate.
    fn own_chrono_eligible_read(&self, index: usize, actor: u64) -> (i64, Status) {
        if self.rules.ares() {
            return (0, Status::Unsupported);
        }
        if self.own_super_instance(index).is_none() {
            return (0, Status::Gone);
        }
        let sim = self.sim;
        let house = self.house();
        let Some(entity) = sim.entities().get(actor) else {
            return (0, Status::Gone);
        };
        if entity.owner() != house {
            return HIDDEN;
        }
        if !sim.entities().is_alive(actor)
            || sim.entities().in_limbo(actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let frame = sim.session().binary_frame();
        let warping = entity.chrono_warp_latch()
            || entity.is_warping_in()
            || sim.entities().status(actor).is_some_and(|status| status.is_warped_out());
        if warping {
            return (0, Status::Ok);
        }
        let Some(kind) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::Unsupported);
        };
        if entity.category() != EntityCategory::Unit
            || kind.organic
            || kind.naval
            || kind.jumpjet
            || kind.balloon_hover
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                sim.entities().invulnerability(actor).as_ref(),
                frame,
            )
        {
            return (0, Status::Ok);
        }
        if crate::sim::production::unit_in_contact_war_factory(
            sim.occupancy(),
            sim.entities(),
            sim.interner(),
            actor,
            self.rules,
        ) {
            return (0, Status::Ok);
        }
        let role = entity.passenger_role();
        if role.cargo().is_some_and(|cargo| !cargo.passengers().is_empty())
            || role.inside_transport_id().is_some()
        {
            return (0, Status::Ok);
        }
        if !crate::sim::world::order_actor_admits(sim.entities(), actor) {
            return (0, Status::Ok);
        }
        (1, Status::Ok)
    }

    /// Pair `CanDisarmOwnBombBy`: own visible bomb carrier target + own live
    /// engineer actor whose non-never_use weapons all carry BombDisarm and at
    /// least one exists; public can_engage must pass. Guest owned_by_hand and
    /// manual-hold/authority gating are intentionally not read here.
    fn can_disarm_own_bomb_read(&self, target: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let target_id = target.stable_id();
        if actor == target_id || target.owner() != house {
            return (0, Status::Ok);
        }
        if !sim.entities().get(actor).is_some_and(|e| e.owner() == house) {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(target_id)
            || sim.entities().in_limbo(target_id)
            || !sim.entities().hot_of(target_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if !crate::sim::bomb::bomb_seen_by(
            sim.entities(),
            sim.bombs(),
            sim.houses(),
            target_id,
            house,
        ) || !sim.bomb_detachable(target_id, self.rules)
        {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(actor)
            || sim.entities().in_limbo(actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
            || !crate::sim::world::order_actor_admits(sim.entities(), actor)
        {
            return (0, Status::Ok);
        }
        let Some(actor_entity) = sim.entities().get(actor) else {
            return (0, Status::Ok);
        };
        let Some(kind) = entity_object_type(sim.interner(), actor_entity, self.rules) else {
            return (0, Status::Unsupported);
        };
        if !kind.engineer || kind.category != crate::rules::object_type::ObjectCategory::Infantry {
            return (0, Status::Ok);
        }
        let mut defuse = false;
        for slot in 0..kind.weapon_record_count() {
            let Ok(slot) = i32::try_from(slot) else {
                continue;
            };
            let Some(weapon) = crate::sim::combat::combat_weapon::get_weapon(
                actor_entity,
                kind,
                slot,
                sim.entities(),
                self.rules,
                sim.interner(),
            ) else {
                continue;
            };
            if weapon.never_use {
                continue;
            }
            if weapon
                .warhead
                .as_deref()
                .and_then(|name| self.rules.warhead(name))
                .is_some_and(|head| head.bomb_disarm)
            {
                defuse = true;
            } else {
                // Mixed loadout needs native selected-slot resolution.
                return (0, Status::Ok);
            }
        }
        if !defuse {
            return (0, Status::Ok);
        }
        match self.can_engage_pair(actor, target_id) {
            Some(true) => (1, Status::Ok),
            Some(false) => (0, Status::Ok),
            None => (0, Status::Unsupported),
        }
    }

    /// Visible foreign `NavalContactVisible`: hostile live foreign object in
    /// current sight and not fully cloaked, or own-house sensor covers its
    /// cell. Own/non-hostile answer 0; unseen Gone/disguised HIDDEN above.
    fn naval_contact_visible_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let id = entity.stable_id();
        let owner = entity.owner();
        if owner == house {
            return (0, Status::Ok);
        }
        if sim.houses().get(&owner).is_some_and(|h| h.multiplay_passive()) {
            return (0, Status::Ok);
        }
        let allied = crate::map::houses::ally_test(
            sim.house_alliances().as_map(),
            sim.interner().resolve(house),
        );
        if allied(sim.interner().resolve(owner)) {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(id)
            || sim.entities().in_limbo(id)
            || !sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let (x, y) = (entity.position.rx(), entity.position.ry());
        if !self.cell_in_sight(x, y) {
            return (0, Status::Ok);
        }
        let fully_cloaked = sim
            .entities()
            .cloak(entity.stable_id())
            .is_some_and(|cloak| cloak.is_fully_cloaked());
        let visible = !fully_cloaked || sim.fog().has_sensor_for_house(house, x, y);
        (i64::from(visible), Status::Ok)
    }

    /// Visible observer pair `SpyUniformMatchesVisibleEnemyBy`: visible
    /// hostile foreign observer (subject) against own actor (viewpoint) via
    /// public `is_disguised_to`; 0 for own/non-hostile/not matched. Never
    /// reveals any hidden spy identity or third-party disguise.
    fn spy_uniform_matches_visible_enemy_read(
        &self,
        observer: &GameEntity,
        actor: u64,
    ) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let owner = observer.owner();
        if owner == house {
            return (0, Status::Ok);
        }
        let observer_id = observer.stable_id();
        if !sim.entities().is_alive(observer_id)
            || sim.entities().in_limbo(observer_id)
            || !sim.entities().hot_of(observer_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(observer.position.rx(), observer.position.ry()) {
            return (0, Status::Ok);
        }
        if sim.houses().get(&owner).is_some_and(|h| h.multiplay_passive()) {
            return (0, Status::Ok);
        }
        let allied = crate::map::houses::ally_test(
            sim.house_alliances().as_map(),
            sim.interner().resolve(house),
        );
        if allied(sim.interner().resolve(owner)) {
            return (0, Status::Ok);
        }
        let Some(actor_entity) = sim.entities().get(actor) else {
            return (0, Status::Ok);
        };
        let matched = actor_entity.is_disguised_to(
            owner,
            None,
            Some(sim.house_alliances()),
            sim.interner(),
        );
        (i64::from(matched), Status::Ok)
    }

    /// `VisiblePassiveStructure`: visible foreign live Structure owned by a
    /// MultiplayPassive house; own/other answers 0 and unseen/disguised were
    /// already refused by the object_read seat/disguise gate.
    fn visible_passive_structure_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        if entity.owner() == self.house() || entity.category() != EntityCategory::Structure {
            return (0, Status::Ok);
        }
        let id = entity.stable_id();
        if !sim.entities().is_alive(id)
            || sim.entities().in_limbo(id)
            || !sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(entity.position.rx(), entity.position.ry()) {
            return HIDDEN;
        }
        let passive = sim
            .houses()
            .get(&entity.owner())
            .is_some_and(|house| house.multiplay_passive());
        (i64::from(passive), Status::Ok)
    }

    /// Public native `can_engage` via the same multi-slot fire-error query as
    /// native `fire_error_world::fire_error` (check_range=false, all 0..8
    /// slots). Returns None when the firer/type cannot be resolved (Unknown),
    /// Some(false) for all Illegal/Cant, Some(true) for Ok/transient answer.
    fn can_engage_pair(&self, firer: u64, target: u64) -> Option<bool> {
        use crate::sim::combat::fire_error::FireError;
        let sim = self.sim;
        let rules = self.rules;
        let firer_entity = sim.entities().get(firer)?;
        let firer_type = entity_object_type(sim.interner(), firer_entity, rules)?;
        let mut transient: Option<FireError> = None;
        let mut refused: Option<FireError> = None;
        for slot in 0..8i32 {
            let code = crate::sim::combat::fire_error_world::FireSubject {
                occupancy: sim.occupancy(),
                entities: sim.entities(),
                spawn_managers: sim.spawn_managers(),
                bombs: sim.bombs(),
                voxel_anims: sim.voxel_anims(),
                interner: sim.interner(),
                terrain_objects: sim.terrain_objects(),
                session: sim.session(),
                alliances: sim.house_alliances(),
                active_wave_links: sim.active_wave_links(),
                houses: sim.houses(),
                terrain: sim.resolved_terrain(),
                overlays: sim.overlay_grid(),
                power_states: sim.power_states(),
                rules,
                fog: Some(sim.fog().fire_view(sim.house_alliances())),
                firer: firer_entity,
                obj: firer_type,
                target: Some(crate::sim::combat::TargetKind::Entity(target)),
                weapon_index: slot,
            }
            .fire_error(false);
            match code {
                FireError::Ok => return Some(true),
                FireError::Illegal | FireError::Cant => {
                    if refused.is_none() {
                        refused = Some(code);
                    }
                }
                _ => {
                    if transient.is_none() {
                        transient = Some(code);
                    }
                }
            }
        }
        Some(!matches!(
            transient.or(refused),
            None | Some(FireError::Illegal) | Some(FireError::Cant)
        ))
    }

    /// Pair `CanControlNeutralBy`: own controller actor (viewpoint) against a
    /// currently visible passive neutral civilian vehicle target. Mirrors
    /// native `visible_neutral_vehicles` + `can_control_neutral` using only
    /// public type/rule facts and the public fire-error can_engage answer.
    fn can_control_neutral_by_read(&self, target: &GameEntity, controller: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let target_id = target.stable_id();
        if !sim.entities().get(controller).is_some_and(|e| e.owner() == house)
            || !sim.entities().is_alive(controller)
            || sim.entities().in_limbo(controller)
            || !sim.entities().hot_of(controller).is_some_and(|hot| hot.health().current() > 0)
            || !crate::sim::world::order_actor_admits(sim.entities(), controller)
        {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(target_id)
            || sim.entities().in_limbo(target_id)
            || !sim.entities().hot_of(target_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(target.position.rx(), target.position.ry()) {
            return (0, Status::Ok);
        }
        let owner = target.owner();
        if owner == house {
            return (0, Status::Ok);
        }
        let passive = sim
            .houses()
            .get(&owner)
            .is_some_and(|h| h.multiplay_passive());
        if !passive {
            return (0, Status::Ok);
        }
        let Some(object) = entity_object_type(sim.interner(), target, self.rules) else {
            return (0, Status::Unsupported);
        };
        if object.category != crate::rules::object_type::ObjectCategory::Vehicle
            || object.immune_to_psionics
            || object.balloon_hover
            || object.resource_gatherer
            || object.harvester
            || object.soylent <= 0
        {
            return (0, Status::Ok);
        }
        if target.seldom.mind_control.controller().is_some() {
            return (0, Status::Ok);
        }
        for slot in 0..object.weapon_record_count() {
            if let Some(weapon) = object
                .weapon_at(slot)
                .and_then(|name| self.rules.weapon(name))
            {
                if !weapon.never_use && weapon.damage > 0 {
                    return (0, Status::Ok);
                }
            }
        }
        let Some(actor) = sim.entities().get(controller) else {
            return (0, Status::Ok);
        };
        let Some(kind) = entity_object_type(sim.interner(), actor, self.rules) else {
            return (0, Status::Unsupported);
        };
        if actor.capture_manager().is_none() {
            return (0, Status::Ok);
        }
        let Some(weapon) = crate::sim::combat::combat_weapon::current_weapon(
            actor,
            kind,
            sim.entities(),
            self.rules,
            sim.interner(),
        ) else {
            return (0, Status::Ok);
        };
        let psychic = weapon
            .warhead
            .as_deref()
            .and_then(|name| self.rules.warhead(name))
            .is_some_and(|warhead| warhead.mind_control);
        if !psychic || weapon.never_use {
            return (0, Status::Ok);
        }
        match self.can_engage_pair(controller, target_id) {
            Some(value) => (i64::from(value), Status::Ok),
            None => (0, Status::Unsupported),
        }
    }

    /// Pair query `GrinderAcceptBy`: own grinder building subject + own live
    /// order-admitted actor viewpoint; actual module entry click action Select
    /// must answer Grind. Own only, no execution authority.
    fn grinder_accept_by_read(&self, building: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        if building.owner() != house {
            return HIDDEN;
        }
        let building_id = building.stable_id();
        if !sim.entities().is_alive(building_id)
            || sim.entities().in_limbo(building_id)
            || !sim.entities().hot_of(building_id)
                .is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let Some(object) = entity_object_type(sim.interner(), building, self.rules) else {
            return (0, Status::NotFound);
        };
        if !object.grinding
            || object.category != crate::rules::object_type::ObjectCategory::Building
        {
            return (0, Status::Ok);
        }
        let accepted = sim.module_seat_entry_action(
            house,
            actor,
            building.stable_id(),
            crate::sim::world::EntryBaseAction::Select,
            self.rules,
        ) == Some(crate::sim::world::EntryClickAction::Grind);
        (i64::from(accepted), Status::Ok)
    }

    /// Stock ordinary repair-entry branch for an exact own engineer and
    /// current own/visible building. This is not the cursor action, strategic
    /// HP threshold, a route promise or a repair receipt. Ares rubble paths
    /// are outside this contract. Never evaluates hidden foreign warp/mission.
    fn engineer_repairs_building_by_read(&self, target: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        if self.rules.ares() {
            return (0, Status::Unsupported);
        }
        let Some(a) = sim.entities().get(actor) else { return (0, Status::Ok); };
        if a.owner() != self.house() || !a.category().is_infantry()
            || !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !entity_object_type(sim.interner(), a, self.rules).is_some_and(|t| t.engineer)
            || !target.category().is_structure()
            || !crate::sim::world::order_actor_admits(sim.entities(), target.stable_id())
        {
            return (0, Status::Ok);
        }
        if target.owner() != self.house() && !self.cell_in_sight(target.position.rx(), target.position.ry()) {
            return HIDDEN;
        }
        let Some(t) = entity_object_type(sim.interner(), target, self.rules) else {
            return (0, Status::Unsupported);
        };
        if t.bridge_repair_hut || t.is_1x1_with_undeploy() || !t.is_engineer_repairable(false) {
            return (0, Status::Ok);
        }
        let Some(hot) = sim.entities().hot_of(target.stable_id()) else { return (0, Status::Ok); };
        let damaged = hot.health().current() > 0 && hot.health().current() < t.strength;
        let repairs = crate::sim::world::engineer_entry_repairs_house(
            sim.interner(),
            sim.house_alliances(),
            sim.houses(),
            a.owner(),
            target.owner(),
            t.can_be_occupied,
        );
        (i64::from(damaged && repairs), Status::Ok)
    }

    /// Pair query `PairCanTakeBuilding`: own actor (viewpoint) against target
    /// building (subject), using module-seat engineer/infiltrator admission and
    /// public bridge/own-garrison facts. Foreign/visible targets never evaluate
    /// the own-garrison occupant predicate; no hidden occupant/upgrade is read.
    fn pair_can_take_building_read(&self, target: &GameEntity, actor: u64) -> (i64, Status) {
        use crate::sim::world::EngineerBuildingAction;
        let sim = self.sim;
        let house = self.house();
        let target_id = target.stable_id();
        if !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if target.owner() != house
            && entity_object_type(sim.interner(), target, self.rules)
                .is_some_and(|t| t.can_be_occupied && !t.bridge_repair_hut)
            && sim.houses().get(&target.owner()).is_some_and(|h| h.multiplay_passive())
            && !sim.house_alliances().is_allied(sim.interner(), house, target.owner())
            && sim.entities().get(actor).and_then(|a| entity_object_type(sim.interner(), a, self.rules))
                .is_some_and(|a| a.engineer)
        {
            // Passive foreign cursor resolution depends on hidden warp.
            // Use EngineerRepairsBuildingBy for the public entry branch.
            return (0, Status::Unsupported);
        }
        let action = sim.module_seat_engineer_building_action(house, actor, target_id, self.rules);
        if matches!(action, Some(EngineerBuildingAction::Capture | EngineerBuildingAction::Damage)) {
            return (1, Status::Ok);
        }
        let target_obj = entity_object_type(sim.interner(), target, self.rules);
        let target_own = target.owner() == house;
        let passive = sim
            .houses()
            .get(&target.owner())
            .is_some_and(|h| h.multiplay_passive());
        let visible_target = target_own || self.cell_in_sight(target.position.rx(), target.position.ry());
        if matches!(action, Some(EngineerBuildingAction::Repair(true))) {
            if target_obj.is_some_and(|o| o.bridge_repair_hut)
                && visible_target
                && crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(
                    sim,
                    (target.position.rx(), target.position.ry()),
                )
            {
                return (1, Status::Ok);
            }
            if target_obj.is_some_and(|o| o.can_be_occupied) && (target_own || (passive && visible_target)) {
                return (1, Status::Ok);
            }
        }
        if sim.module_seat_infiltrator_building_action(house, actor, target_id, self.rules) {
            return (1, Status::Ok);
        }
        if target_own
            && crate::sim::passenger::building_can_be_occupied_by(
                sim.playfield_bounds(),
                sim.entities(),
                sim.interner(),
                sim.type_tech_levels(),
                sim.house_alliances(),
                sim.houses(),
                sim.resolved_terrain(),
                self.rules,
                target_id,
                actor,
            )
        {
            return (1, Status::Ok);
        }
        (0, Status::Ok)
    }

    /// Pair query `CanGarrisonBy`: own building subject + own infantry actor
    /// viewpoint; native CanBeOccupiedBy. Own-only, so no hidden occupant,
    /// upgrade or inventory state participates.
    fn can_garrison_by_read(&self, building: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        if building.owner() != self.house() {
            return HIDDEN;
        }
        if !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let occupied = crate::sim::passenger::building_can_be_occupied_by(
            sim.playfield_bounds(),
            sim.entities(),
            sim.interner(),
            sim.type_tech_levels(),
            sim.house_alliances(),
            sim.houses(),
            sim.resolved_terrain(),
            self.rules,
            building.stable_id(),
            actor,
        );
        (i64::from(occupied), Status::Ok)
    }

    /// Pair query `CanOccupyBy`: own or visible passive neutral building
    /// subject + own infantry actor viewpoint; the native CanBeOccupiedBy
    /// predicate decides, with the same visible/passive target gates already
    /// enforced by the dispatcher. No caller can use this for a hostile or
    /// hidden building's occupant/upgrade state.
    fn can_occupy_by_read(&self, building: &GameEntity, actor: u64) -> (i64, Status) {
        let sim = self.sim;
        let own = building.owner() == self.house();
        let passive = sim
            .houses()
            .get(&building.owner())
            .is_some_and(|house| house.multiplay_passive());
        if !own && !passive {
            return HIDDEN;
        }
        if !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let occupied = crate::sim::passenger::building_can_be_occupied_by(
            sim.playfield_bounds(),
            sim.entities(),
            sim.interner(),
            sim.type_tech_levels(),
            sim.house_alliances(),
            sim.houses(),
            sim.resolved_terrain(),
            self.rules,
            building.stable_id(),
            actor,
        );
        (i64::from(occupied), Status::Ok)
    }

    /// Native `visible_enemy_invulnerable` bool for one visible hostile object:
    /// alive/not limbo/health>0, foreign owner not allied (one-way asker
    /// test), non-passive house, current cell in sight, and the native
    /// invulnerability timer active this binary frame. Own/non-hostile answer
    /// 0; never returns the remaining timer or mechanism.
    fn visible_enemy_invulnerable_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let id = entity.stable_id();
        if !sim.entities().is_alive(id) || sim.entities().in_limbo(id) {
            return (0, Status::Ok);
        }
        let owner = entity.owner();
        if owner == house {
            return (0, Status::Ok);
        }
        if !sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0) {
            return (0, Status::Ok);
        }
        if sim.houses().get(&owner).is_some_and(|h| h.multiplay_passive()) {
            return (0, Status::Ok);
        }
        let allied = crate::map::houses::ally_test(
            sim.house_alliances().as_map(),
            sim.interner().resolve(house),
        );
        if allied(sim.interner().resolve(owner)) {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(entity.position.rx(), entity.position.ry()) {
            return HIDDEN;
        }
        let frame = sim.session().binary_frame();
        let invulnerable = crate::sim::superweapon::invulnerability::is_invulnerable(
            sim.entities().invulnerability(id).as_ref(),
            frame,
        );
        (i64::from(invulnerable), Status::Ok)
    }

    /// Own-object mind-control link: returns the foreign live controller
    /// serial only when that controller is currently a visible non-disguised
    /// hostile object (never a hidden controller). For visible hostile victims
    /// originally owned by this seat, LiberationTarget (359) returns the
    /// controller after the original-owner check.
    fn own_liberation_controller_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let Some(controller_id) = entity.seldom.mind_control.controller() else {
            return (0, Status::Ok);
        };
        let Some(controller) = sim.entities().get(controller_id) else {
            return (0, Status::Ok);
        };
        let owner = controller.owner();
        if owner == house
            || !sim.entities().is_alive(controller_id)
            || sim.entities().in_limbo(controller_id)
            || !sim.entities().hot_of(controller_id).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if sim.houses().get(&owner).is_some_and(|h| h.multiplay_passive()) {
            return (0, Status::Ok);
        }
        let allied = crate::map::houses::ally_test(
            sim.house_alliances().as_map(),
            sim.interner().resolve(house),
        );
        if allied(sim.interner().resolve(owner)) {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(controller.position.rx(), controller.position.ry()) {
            return (0, Status::Ok);
        }
        let Some(status) = sim.entities().status(controller_id) else {
            return (0, Status::Ok);
        };
        if !matches!(self.sight(controller, status), Sight::AsItself) {
            return (0, Status::Ok);
        }
        (controller_id as i64, Status::Ok)
    }

    /// Own actor existential projection of native `can_enter_grinder`: 1 when
    /// this own live order-admitted actor has an own live grinding structure
    /// whose actual module entry click action for Select is Grind; 0 otherwise.
    /// Own objects only; no grinder identity and no hidden state. The real
    /// Enter command receiver still decides execution.
    fn grinder_enter_available_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let actor = entity.stable_id();
        if !crate::sim::world::order_actor_admits(sim.entities(), actor)
            || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        let available = sim.entities().iter_sorted().any(|(grinder_id, grinder)| {
            if grinder.owner() != house
                || !sim.entities().is_alive(grinder_id)
                || sim.entities().in_limbo(grinder_id)
                || !sim.entities().hot_of(grinder_id).is_some_and(|hot| hot.health().current() > 0)
            {
                return false;
            }
            let Some(object) = entity_object_type(sim.interner(), grinder, self.rules) else {
                return false;
            };
            if !object.grinding
                || object.category != crate::rules::object_type::ObjectCategory::Building
            {
                return false;
            }
            sim.module_seat_entry_action(
                house,
                actor,
                grinder_id,
                crate::sim::world::EntryBaseAction::Select,
                self.rules,
            ) == Some(crate::sim::world::EntryClickAction::Grind)
        });
        (i64::from(available), Status::Ok)
    }

    /// Native `visible_liberation_target(victim_id) -> Option<u64>: only a
    /// currently visible hostile victim whose live mind-control controller is
    /// also currently visible hostile and whose controller capture manager
    /// records this seat as the original owner answers the controller serial;
    /// every other state answers 0. Never reveals a hidden controller or
    /// foreign-origin victim.
    fn liberation_target_read(&self, entity: &GameEntity, own: bool) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let id = entity.stable_id();
        let victim_hostile = entity.owner() != house
            && !sim
                .house_alliances()
                .is_allied(sim.interner(), house, entity.owner());
        if own || !victim_hostile {
            return (0, Status::Ok);
        }
        if !sim.entities().is_alive(id) || sim.entities().in_limbo(id) {
            return (0, Status::Ok);
        }
        let Some(controller_id) = entity.seldom.mind_control.controller() else {
            return (0, Status::Ok);
        };
        let Some(controller) = sim.entities().get(controller_id) else {
            return (0, Status::Ok);
        };
        let c_owner = controller.owner();
        let controller_hostile = c_owner != house
            && !sim
                .house_alliances()
                .is_allied(sim.interner(), house, c_owner);
        if !controller_hostile
            || !sim.entities().is_alive(controller_id)
            || sim.entities().in_limbo(controller_id)
            || !sim
                .entities()
                .hot_of(controller_id)
                .is_some_and(|hot| hot.health().current() > 0)
        {
            return (0, Status::Ok);
        }
        if !self.cell_in_sight(controller.position.rx(), controller.position.ry()) {
            return (0, Status::Ok);
        }
        let Some(status) = sim.entities().status(controller_id) else {
            return (0, Status::Ok);
        };
        if !matches!(self.sight(controller, status), Sight::AsItself) {
            return (0, Status::Ok);
        }
        let original = controller
            .capture_manager()
            .and_then(|manager| manager.original_owner(id));
        if original != Some(house) {
            return (0, Status::Ok);
        }
        (controller_id as i64, Status::Ok)
    }
    /// Existential own-seat projection of native `own_repair_bay_available`
    /// over every own repair bay: 1 when an own live/non-limbo/healthy
    /// `UnitRepair=` structure, not constructing/Selling, has radio slot 0
    /// free or already assigned to this own actor; 0 otherwise. Own-only;
    /// returns no bay identity and performs no CanLoad/radio Roger admission
    /// (the Enter command receiver still decides).
    fn own_repair_bay_available_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let actor = entity.stable_id();
        let actor_live = sim.entities().is_alive(actor)
            && !sim.entities().in_limbo(actor)
            && sim
                .entities()
                .hot_of(actor)
                .is_some_and(|hot| hot.health().current() > 0);
        if !actor_live {
            return (0, Status::Ok);
        }
        let available = sim.entities().iter_sorted().any(|(bay_id, bay)| {
            repair_bay_available_for(sim, self.rules, house, actor, bay_id, bay)
        });
        (i64::from(available), Status::Ok)
    }

    /// Existential own-actor projection of native `can_visit_own_repair_bay`:
    /// 1 when this own grounded Unit (movement zone not Fly, not jumpjet or
    /// balloon_hover; order-admitted) can visit some own bay that passes
    /// `own_repair_bay_available` and whose `can_load_query` answers Roger;
    /// 0 otherwise. Own-only; no bay identity or hidden enemy state is read;
    /// the actual Enter command still re-decides.
    fn own_repair_bay_visit_available_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let actor = entity.stable_id();
        if entity.category() != EntityCategory::Unit {
            return (0, Status::Ok);
        }
        let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::NotFound);
        };
        if object.movement_zone == crate::rules::locomotor_type::MovementZone::Fly
            || object.jumpjet
            || object.balloon_hover
            || !crate::sim::world::order_actor_admits(sim.entities(), actor)
        {
            return (0, Status::Ok);
        }
        let available = sim.entities().iter_sorted().any(|(bay_id, bay)| {
            repair_bay_available_for(sim, self.rules, house, actor, bay_id, bay)
                && load_here_for(sim, self.rules, actor, bay_id)
        });
        (i64::from(available), Status::Ok)
    }

    /// Existential own-actor projection of native `can_enter_own_bunker`:
    /// 1 when this own order-admitted actor can enter some own order-admitted
    /// site whose type is `Bunker=`, occupant is empty, neither building up nor
    /// down, and `can_load_query(site, actor)` answers Roger; 0 otherwise.
    /// Own-only; no hidden/foreign state is read and no site ID is exposed.
    fn bunker_entry_available_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let actor = entity.stable_id();
        if !crate::sim::world::order_actor_admits(sim.entities(), actor) {
            return (0, Status::Ok);
        }
        let available = sim.entities().iter_sorted().any(|(site_id, site)| {
            if site.owner() != house
                || !crate::sim::world::order_actor_admits(sim.entities(), site_id)
            {
                return false;
            }
            let Some(hot) = sim.entities().hot_of(site_id) else {
                return false;
            };
            let Some(object) = entity_object_type(sim.interner(), site, self.rules) else {
                return false;
            };
            if !object.bunker
                || site.bunker.occupant().is_some()
                || site.building_up(hot.mission())
                || site.building_down(hot.mission())
            {
                return false;
            }
            load_here_for(sim, self.rules, actor, site_id)
        });
        (i64::from(available), Status::Ok)
    }

    /// Existential own-infantry projection of native `can_garrison`: 1 when
    /// this own order-admitted Infantry can garrison some own live, non-limbo
    /// building according to `passenger::building_can_be_occupied_by`; 0
    /// otherwise. Only own buildings are candidates, so no hidden foreign
    /// occupancy, upgrade or inventory state can influence the answer.
    fn own_garrison_available_read(&self, entity: &GameEntity) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let actor = entity.stable_id();
        if entity.category() != EntityCategory::Infantry
            || !crate::sim::world::order_actor_admits(sim.entities(), actor)
        {
            return (0, Status::Ok);
        }
        let available = sim.entities().iter_sorted().any(|(building_id, building)| {
            building.owner() == house
                && sim.entities().is_alive(building_id)
                && !sim.entities().in_limbo(building_id)
                && crate::sim::passenger::building_can_be_occupied_by(
                    sim.playfield_bounds(),
                    sim.entities(),
                    sim.interner(),
                    sim.type_tech_levels(),
                    sim.house_alliances(),
                    sim.houses(),
                    sim.resolved_terrain(),
                    self.rules,
                    building_id,
                    actor,
                )
        });
        (i64::from(available), Status::Ok)
    }
    /// Native `own_undeploy_origin` cell for an own building whose type has
    /// `UndeploysInto=`: `(rx + 1, ry + 1)` for foundation dimensions wider
    /// than 2 in either axis, else `(rx, ry)`. Returns `cell_ref(origin)` or 0
    /// when the own type is not undeployable; foreign objects are refused by
    /// the own-only gate before this read.
    fn undeploy_origin_read(&self, entity: &GameEntity) -> (i64, Status) {
        let Some(object) = entity_object_type(self.sim.interner(), entity, self.rules) else {
            return (0, Status::NotFound);
        };
        if object.undeploys_into.is_none() {
            return (0, Status::Ok);
        }
        let (width, height) = object.foundation.dimensions();
        let (rx, ry) = (entity.position.rx(), entity.position.ry());
        let (ox, oy) = if width > 2 || height > 2 {
            (rx.saturating_add(1), ry.saturating_add(1))
        } else {
            (rx, ry)
        };
        (cell_ref(ox, oy), Status::Ok)
    }
    /// Broad authored firing / mind-control reach of the live weapon records
    /// for an OWN object only. Native `observed_weapon_ranges` shape
    /// (observation.rs:1546-1574) would resolve gunner occupants / upgrades
    /// for foreign objects, so the StandardPlayer seat deliberately narrows
    /// this append-only fact to own objects: foreign seen objects answer
    /// HIDDEN before any weapon/occupant/upgrade read, unseen Gone. An own
    /// gunner unit still uses `current_weapon`; no target admission, occupant
    /// identity or weapon index is returned. Conservative geometry only.
    fn own_weapon_ranges_read(&self, entity: &GameEntity, name: &str) -> (i64, Status) {
        let sim = self.sim;
        let id = entity.stable_id();
        let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
            return (0, Status::NotFound);
        };
        // Native `current_contact` requires alive health, active and not in
        // limbo even for own objects.
        let live = sim
            .entities()
            .hot_of(id)
            .is_some_and(|hot| hot.health().current() > 0)
            && sim
                .entities()
                .status(id)
                .is_some_and(|status| status.is_active() && !status.in_limbo());
        if !live {
            return (
                if name == "ObservedWeaponRange" { 0 } else { -1 },
                Status::Ok,
            );
        }
        let count = if object.gunner {
            1
        } else {
            object.weapon_record_count().max(
                if object.category == crate::rules::object_type::ObjectCategory::Building {
                    2
                } else {
                    0
                },
            )
        };
        let (mut reach, mut control) = (0i64, -1i64);
        for slot in 0..count {
            let weapon = if object.gunner {
                if slot == 0 {
                    crate::sim::combat::combat_weapon::current_weapon(
                        entity,
                        object,
                        sim.entities(),
                        self.rules,
                        sim.interner(),
                    )
                } else {
                    None
                }
            } else {
                crate::sim::combat::combat_weapon::get_weapon(
                    entity,
                    object,
                    i32::try_from(slot).unwrap_or(-1),
                    sim.entities(),
                    self.rules,
                    sim.interner(),
                )
            };
            let Some(weapon) = weapon else { continue };
            if weapon.never_use {
                continue;
            }
            let range = i64::from(weapon.range_leptons.max(0).saturating_add(255) / 256);
            reach = reach.max(range);
            if self
                .rules
                .weapon_warhead(weapon)
                .is_some_and(|head| head.mind_control)
            {
                control = if control < 0 { range } else { control.max(range) };
            }
        }
        if name == "ObservedWeaponRange" {
            (reach, Status::Ok)
        } else {
            (control, Status::Ok)
        }
    }

    /// Public stock superweapon warning at cell (x, y): bitmask 1=Nuclear,
    /// 2=Lightning, 4=Dominator and max radius in cells. Mirrors native
    /// observation.rs:1080-1128 for the stock mechanisms under every ruleset:
    /// Ares gates only Ares-specific deferred warnings, not stock Nuke,
    /// Lightning or Dominator; nuclear uses
    /// unfinished PSI warning anims admitted by `psi_warning_detected_by` and
    /// playfield; Lightning requires active announced storm and visible
    /// cell; Dominator requires stock Started/Rising announced pending strike
    /// and visible cell; owner must be hostile and cell in current sight.
    fn observed_superweapon_strike_at(&self, x: u16, y: u16) -> (u8, u16) {
        let (mut kinds, mut radius) = (0u8, 0u16);
        self.visit_public_stock_strikes(|kind, cell, cells| {
            if cell == (x, y) {
                kinds |= kind;
                radius = radius.max(cells);
            }
        });
        (kinds, radius)
    }

    /// Every currently public stock superweapon warning as `(kind_bit,
    /// centre_cell, radius_in_cells)`, in the same public projection as
    /// `StrikeKind`/`StrikeRadius`: Ares leaves the stock Nuke/Lightning/
    /// Dominator mechanisms intact; Nuclear warnings come
    /// from unfinished PSIWARN anims admitted by `psi_warning_detected_by` and
    /// playfield; Lightning/Dominator require hostile announced strike and a
    /// currently visible in-playfield centre cell.
    fn public_stock_strikes(&self) -> Vec<(u8, (u16, u16), u16)> {
        let mut out = Vec::new();
        self.visit_public_stock_strikes(|kind, cell, radius| out.push((kind, cell, radius)));
        out
    }

    fn visit_public_stock_strikes(&self, mut visit: impl FnMut(u8, (u16, u16), u16)) {
        let sim = self.sim;
        let house = self.house();
        let rules = self.rules;
        let in_playfield = |cx: u16, cy: u16| match sim.playfield_bounds() {
            None => true,
            Some(bounds) => crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(cx), i32::from(cy)),
                Some(bounds),
                sim.resolved_terrain(),
            ),
        };
        let spread = |name: &str| {
            rules.warhead(name).map_or(0, |warhead| {
                warhead.cell_spread_f64.ceil().clamp(0.0, 64.0) as i32
            })
        };
        if let Some(weapon) = rules.weapon("NukePayload") {
            let cells = weapon.warhead.as_deref().map_or(0, spread);
            if cells > 0 {
                for (_, anim) in sim.anims() {
                    if let Some(cell) = self.public_psi_warning_cell(anim) {
                        visit(1, cell, u16::try_from(cells.saturating_add(1)).unwrap_or(u16::MAX));
                    }
                }
            }
        }
        let hostile = |owner: Option<InternedId>| {
            owner.is_some_and(|owner| {
                owner != house
                    && !sim
                        .house_alliances()
                        .is_allied(sim.interner(), house, owner)
            })
        };
        let observed = |cell: (i16, i16)| -> Option<(u16, u16)> {
            let (Ok(cx), Ok(cy)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
                return None;
            };
            (in_playfield(cx, cy) && self.cell_in_sight(cx, cy)).then_some((cx, cy))
        };
        if let Some((cell, owner)) = sim.psychic_dominator().announced_pending_strike() {
            if hostile(owner) && let Some(cell) = observed(cell) {
                let cells = spread(&rules.general.dominator_warhead)
                    .max(rules.general.dominator_capture_range.clamp(0, 64))
                    .saturating_add(1);
                if cells > 0 {
                    visit(4, cell, u16::try_from(cells).unwrap_or(u16::MAX));
                }
            }
        }
        for (cell, owner) in sim.lightning_storm().announced_strikes() {
            if hostile(owner) && let Some(cell) = observed(cell) {
                let cells = (rules.general.lightning_cell_spread / 2).clamp(0, 64)
                    + spread(&rules.general.lightning_warhead)
                    + 2;
                if cells > 0 {
                    visit(2, cell, u16::try_from(cells).unwrap_or(u16::MAX));
                }
            }
        }
    }
    /// A repair pad both sides acknowledge (`own_repair_contact`): own, live,
    /// out-of-limbo actor and bay, bay type `UnitRepair=`, not building up,
    /// not selling, and matching radio slot 0 on both sides.
    fn repair_bay(&self, entity: &GameEntity) -> Option<u64> {
        let (sim, house) = (self.sim, self.house());
        let actor = entity.stable_id();
        let live = |id: u64| {
            sim.entities()
                .get_with_hot(id)
                .is_some_and(|(entity, hot)| {
                    entity.owner() == house
                        && hot.health().current() > 0
                        && sim
                            .entities()
                            .status(id)
                            .is_some_and(|status| !status.in_limbo())
                })
        };
        if !live(actor) {
            return None;
        }
        let bay = entity.seldom.radio_contacts.slot(0)?;
        if bay == actor || !live(bay) {
            return None;
        }
        let bay_entity = sim.entities().get(bay)?;
        let object = entity_object_type(sim.interner(), bay_entity, self.rules)?;
        if !object.unit_repair || bay_entity.in_construction_bstate() {
            return None;
        }
        if sim.entities().hot_of(bay).is_some_and(|hot| {
            hot.mission().effective().known()
                == Some(crate::sim::mission::MissionType::Selling)
        }) {
            return None;
        }
        if bay_entity.seldom.radio_contacts.slot(0) != Some(actor) {
            return None;
        }
        Some(bay)
    }

    /// The StandardPlayer-only own-object observations. `Controller`,
    /// `FactoryHandoff`, `RepairBay` and `Repairing` never reveal a foreign
    /// partner, controller or facility; `Warping` and `InvulnerabilityLeft`
    /// are native own timers only.
    fn own_lifecycle_read(&self, entity: &GameEntity, name: &str) -> (i64, Status) {
        let sim = self.sim;
        let house = self.house();
        let id = entity.stable_id();
        let frame = sim.session().binary_frame();
        match name {
            "ControlledByForeign" => {
                // Own object only: a live mind-control controller owned by a
                // different house. No controller identity or hidden state.
                let controlled = entity.seldom.mind_control.controller().is_some_and(|controller| {
                    sim.entities().get_with_hot(controller).is_some_and(|(controller, hot)| {
                        hot.health().current() > 0 && controller.owner() != house
                    })
                });
                (i64::from(controlled), Status::Ok)
            }
            "OwnLiberationController" => self.own_liberation_controller_read(entity),
            "GrinderEnterAvailable" => self.grinder_enter_available_read(entity),
            "OwnPrimaryFactory" => {
                (i64::from(sim.production().is_primary_factory(id)), Status::Ok)
            }
            "OwnPrimarySelectable" => {
                if !sim.entities().is_alive(id)
                    || sim.entities().in_limbo(id)
                    || !sim.entities().hot_of(id).is_some_and(|hot| hot.health().current() > 0)
                {
                    return (0, Status::Ok);
                }
                let selectable = crate::sim::production::can_select_factory_primary(
                    sim.entities(),
                    sim.interner(),
                    sim.production(),
                    self.rules,
                    id,
                );
                (i64::from(selectable), Status::Ok)
            }
            "OwnRearmStart" => {
                // Native own_rearm_start: own live actor core rearm-timer start
                // frame; -1 when absent. Own-only, no foreign state.
                match sim
                    .entities()
                    .core_of(id)
                    .map(|core| core.rearm_timer().start_frame())
                {
                    Some(frame) => (i64::from(frame), Status::Ok),
                    None => (-1, Status::Ok),
                }
            }
            "Controller" => {
                let controller = entity.seldom.mind_control.controller().filter(|&controller| {
                    sim.entities()
                        .get(controller)
                        .is_some_and(|controller| controller.owner() == house)
                });
                (controller.map_or(0, |controller| controller as i64), Status::Ok)
            }
            "ControlledByOwn" => {
                let controlled = entity
                    .seldom
                    .mind_control
                    .controller()
                    .is_some_and(|controller| {
                        sim.entities().get_with_hot(controller).is_some_and(|(controller, hot)| {
                            controller.owner() == house && hot.health().current() > 0
                        })
                    });
                (i64::from(controlled), Status::Ok)
            }
            "ControlImmune" => {
                let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
                    return (0, Status::NotFound);
                };
                let immune = entity.module_immune(
                    crate::sim::ext_state::modifiers::Immunity::MindControl,
                    object.immune_to_psionics,
                );
                (i64::from(immune), Status::Ok)
            }
            "FactoryHandoff" => {
                // Native `own_factory_handoff`: a Unit still in actual contact
                // with an owned war factory (radio slot 0 or tether partner).
                if entity.category() != EntityCategory::Unit
                    || !crate::sim::world::order_actor_admits(sim.entities(), id)
                {
                    return (0, Status::Ok);
                }
                let factory = [
                    entity.seldom.radio_contacts.slot(0),
                    entity.seldom.tether.partner(),
                ]
                .into_iter()
                .flatten()
                .find(|&producer| {
                    // Producer must be an own, admitted war factory: a
                    // foreign/hidden structure in the contact or tether slot
                    // is never returned as a handle (and must not lock the
                    // unit out of ordinary orders).
                    sim.entities()
                        .get(producer)
                        .is_some_and(|producer_entity| producer_entity.owner() == house)
                        && crate::sim::world::order_actor_admits(sim.entities(), producer)
                        && sim.is_weapons_factory(producer, self.rules)
                });
                (factory.map_or(0, |producer| producer as i64), Status::Ok)
            }
            "RepairBay" => (self.repair_bay(entity).map_or(0, |bay| bay as i64), Status::Ok),
            "Repairing" => {
                let Some(bay) = self.repair_bay(entity) else {
                    return (0, Status::Ok);
                };
                use crate::sim::mission::MissionType;
                let repairing = sim.entities().hot_of(id).is_some_and(|hot| {
                    matches!(
                        hot.mission().effective().known(),
                        Some(MissionType::Sleep | MissionType::Repair)
                    )
                }) || sim.entities().hot_of(bay).is_some_and(|hot| {
                    hot.mission().effective().known() == Some(MissionType::Repair)
                });
                (i64::from(repairing), Status::Ok)
            }
            "Warping" => {
                // Native `own_warp_in_progress`: warp latch, warped-out
                // holding state, or the warp-in itself.
                let warping = entity.chrono_warp_latch()
                    || entity.is_warping_in()
                    || sim
                        .entities()
                        .status(id)
                        .is_some_and(|status| status.is_warped_out());
                (i64::from(warping), Status::Ok)
            }
            "InvulnerabilityLeft" => {
                use crate::sim::superweapon::invulnerability::is_invulnerable;
                let left = if is_invulnerable(sim.entities().invulnerability(id).as_ref(), frame) {
                    i64::from(sim.entities().ares_curtain_time_left(id, frame).max(0))
                } else {
                    0
                };
                (left, Status::Ok)
            }
            "BuildingRepairing" => {
                // The native building repair switch (`BuildingClass+0x6E8`,
                // `RepairByte::is_on`, read by native `own_repair_quote`):
                // only an own structure has this byte. Foreign/unseen objects
                // were refused above; an own non-building is not applicable.
                // The answer is the real switch, never HP or a quote.
                if entity.category() != EntityCategory::Structure {
                    return (0, Status::Unsupported);
                }
                (i64::from(entity.building.repairing.is_on()), Status::Ok)
            }
            "GrinderRefund" => {
                // Native `observation.rs::grinder_refund` (AP022 OBS-01 /
                // BLD-06): for an own object, the exact native GetRefund
                // (`TechnoClass::GetRefund @ 0x00711F60`, full=false) —
                // Soylent, owner/country/factory-plant modifiers and the
                // current rule policy. It is a quote only: no grinder/sale
                // admission, execution or mutation is implied. Foreign or
                // unseen objects never reach here (HIDDEN/Gone above).
                match crate::sim::production::techno_refund(
                    sim.entities(),
                    sim.interner(),
                    sim.session(),
                    sim.houses(),
                    self.rules,
                    id,
                ) {
                    Some(refund) => (i64::from(refund), Status::Ok),
                    None => (0, Status::NotFound),
                }
            }
            "RepairQuoteCost" => {
                // Native `observation.rs::own_repair_quote` (AP022 OBS-01 /
                // BLD-05): price of a possible NEW repair for an own, alive,
                // non-constructing/selling repairable structure with missing
                // health and RepairStep>0. The native bool (current RepairByte
                // switch) is read separately via `BuildingRepairing` (330);
                // this property carries only the exact cost. No toggle, spend
                // or admission is implied. Foreign/unseen were refused above.
                if entity.category() != EntityCategory::Structure {
                    return (0, Status::Unsupported);
                }
                let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
                    return (0, Status::NotFound);
                };
                if !sim.entities().is_alive(id)
                    || !object.repairable
                    || object.category != crate::rules::object_type::ObjectCategory::Building
                {
                    return (0, Status::NotFound);
                }
                let Some(hot) = sim.entities().hot_of(id) else {
                    return (0, Status::NotFound);
                };
                if matches!(
                    hot.mission().effective().known(),
                    Some(
                        crate::sim::mission::MissionType::Construction
                            | crate::sim::mission::MissionType::Selling
                    )
                ) {
                    return (0, Status::NotFound);
                }
                let step = self.rules.general.repair_step;
                let missing = object.strength.saturating_sub(hot.health().current());
                if step <= 0 || missing <= 0 {
                    return (0, Status::NotFound);
                }
                let cost = ((missing - 1) / step + 1)
                    .saturating_mul(crate::sim::production::repair_step_cost(self.rules, object));
                (i64::from(cost.max(0)), Status::Ok)
            }
            // Reserved provisional IDs 333/334. Selection and control groups
            // are the local player's own: in a network game each machine
            // holds different ones, and every machine runs this bot, so an
            // answer here could send the bot different ways on each. A guest
            // that helps a player gets the units it may order, without those
            // the player holds, from `copilot_intents`.
            "OwnSelected" | "OwnControlGroup" => (0, Status::Unsupported),
            "TeamScriptMember" => {
                // **This StandardPlayer seat's local team-script membership**:
                // the native `team_has_member` clause of `owned_by_hand` —
                // whether a live TeamClass script owned by THIS seat's house
                // currently owns the own actor (so this seat's AI must not
                // order it). Own objects only; it is not a global authority
                // claim and does not infer or expose another player's team
                // roster, revocation or team-script state.
                let teams = sim.team_script_vm();
                let member = teams
                    .team_for_member(id)
                    .and_then(|(team_id, _)| teams.team(team_id))
                    .is_some_and(|team| team.owner() == house);
                (i64::from(member), Status::Ok)
            }
            "AirSortieDock" => {
                // Native `Observation::own_air_sortie_dock`
                // (observation.rs:2578): compatible OWN airfield for a
                // fixed-wing sortie; prefer the aircraft's current dock, then
                // the nearest live, owned, compatible pad. Observation only:
                // no radio handshake or promise of a free landing slot.
                let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
                    return (0, Status::NotFound);
                };
                if entity.category() != EntityCategory::Aircraft
                    || object.dock.is_empty()
                    || sim.entities().in_limbo(id)
                {
                    return (0, Status::Ok);
                }
                let usable = |dock: u64| -> Option<(u64, (u16, u16))> {
                    let e = sim.entities().get(dock)?;
                    let kind = entity_object_type(sim.interner(), e, self.rules)?;
                    if e.owner() != house
                        || sim.entities().in_limbo(dock)
                        || !sim.entities().is_alive(dock)
                        || kind.category != crate::rules::object_type::ObjectCategory::Building
                        || e.in_construction_bstate()
                        || sim.entities().hot_of(dock).is_some_and(|hot| {
                            hot.mission().effective().known()
                                == Some(crate::sim::mission::MissionType::Selling)
                        })
                        || !object.dock.iter().any(|id| id.eq_ignore_ascii_case(&kind.id))
                    {
                        return None;
                    }
                    Some((dock, (e.position.rx(), e.position.ry())))
                };
                if let Some(dock) = entity
                    .ammo()
                    .and_then(|ammo| ammo.dock())
                    .and_then(usable)
                {
                    return (dock.0 as i64, Status::Ok);
                }
                let from = (entity.position.rx(), entity.position.ry());
                let dock = sim
                    .entities()
                    .iter_sorted()
                    .filter_map(|(dock, _)| usable(dock))
                    .min_by_key(|(dock, at)| {
                        (from.0.abs_diff(at.0).max(from.1.abs_diff(at.1)), *dock)
                    });
                (dock.map_or(0, |(dock, _)| dock as i64), Status::Ok)
            }
            "HasParasite" => {
                // Native `Observation::has_parasite` (observation.rs:1296):
                // whether a parasite is attached to this own victim. Only the
                // boolean crosses the seat boundary, never the eater identity.
                (
                    i64::from(sim.entities().parasite(entity.stable_id()).eater().is_some()),
                    Status::Ok,
                )
            }
            "TankBunker" => {
                // Native `Observation::own_tank_bunker` (observation.rs:2665):
                // both sides of an own tank-bunker installation (unit + own
                // live bunker whose occupant is this unit). Serial or 0.
                if !sim.entities().is_alive(id) {
                    return (0, Status::Ok);
                }
                let paired = entity.bunker.link().installed_in().filter(|&bunker| {
                    sim.entities().get(bunker).is_some_and(|building| {
                        building.owner() == house
                            && sim.entities().is_alive(bunker)
                            && building.bunker.occupant() == Some(id)
                    })
                });
                (paired.map_or(0, |bunker| bunker as i64), Status::Ok)
            }
            "ObservedWeaponRange" | "ObservedMindControlRange" => {
                // Own-only broad geometry (see `own_weapon_ranges_read`).
                // Never resolves a foreign gunner occupant, garrison or armed
                // upgrade; foreign/unseen are refused before this branch.
                self.own_weapon_ranges_read(entity, name)
            }
            "StrikeNuclearDamage" | "StrikeLightningDamage" | "StrikeDominatorDamage" => {
                // N6/AUTH-05: strike centre-hit estimates are own-only. A seen
                // foreign building is refused before any invulnerability,
                // stock receiver or module-modifier read; unseen are Gone.
                self.strike_building_damage_read(entity, name)
            }
            // Reserved provisional ID 357: never reinterpret it as raw damage.
            "StrikeSaleForecast" => (0, Status::Unsupported),
            "RepairBayAvailable" => self.own_repair_bay_available_read(entity),
            "RepairBayVisitAvailable" => self.own_repair_bay_visit_available_read(entity),
            "BunkerEntryAvailable" => self.bunker_entry_available_read(entity),
            "OwnGarrisonAvailable" => self.own_garrison_available_read(entity),
            "UndeployOrigin" => self.undeploy_origin_read(entity),
            "OwnSellable" => {
                // Static own-building sell admissibility only: alive own
                // structure, non-passive owner, native CanSell
                // (can_sell_building: buildup/firestorm, not constructing,
                // Selling/Construction, Unsellable, drained, Ares raided).
                // Manual holds / player control-group ownership are Runtime/
                // Guest facts and are deliberately NOT read or assumed here;
                // econ combines them (owned_by_hand) before submission.
                let owner_active = sim
                    .houses()
                    .get(&house)
                    .is_some_and(|house| !house.multiplay_passive());
                let not_busy = !entity.in_construction_bstate()
                    && sim.entities().hot_of(id).is_some_and(|hot| {
                        !matches!(
                            hot.mission().effective().known(),
                            Some(
                                crate::sim::mission::MissionType::Construction
                                    | crate::sim::mission::MissionType::Selling
                            )
                        )
                    });
                let sellable = entity.category() == EntityCategory::Structure
                    && sim.entities().is_alive(id)
                    && owner_active
                    && not_busy
                    && sim.can_sell_building(self.rules, id);
                (i64::from(sellable), Status::Ok)
            }
            "CanRepackYard" => {
                // Native `Observation::can_repack_yard` (observation.rs:4242):
                // the own yard/building receiver gate `UndeploysInto=` plus the
                // native construction-yard redeploy gate, delegated=false.
                // Read-only prediction; the UndeployBuilding command rechecks.
                let can = if entity.category() != EntityCategory::Structure {
                    false
                } else {
                    crate::sim::world::can_undeploy_building_runtime(
                        sim.entities(),
                        sim.interner(),
                        sim.session(),
                        sim.houses(),
                        id,
                        false,
                        self.rules,
                    )
                };
                (i64::from(can), Status::Ok)
            }
            "ActiveWeapon" => {
                let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
                    return (0, Status::NotFound);
                };
                let weapon = crate::sim::combat::combat_weapon::current_weapon(
                    entity,
                    object,
                    sim.entities(),
                    self.rules,
                    sim.interner(),
                )
                .and_then(|weapon| self.rules.weapon_index(&weapon.id))
                .map_or(-1, i64::from);
                (weapon, Status::Ok)
            }
            "OccupiedReach" => {
                let value = entity_object_type(sim.interner(), entity, self.rules).map_or(0, |object| {
                    if crate::sim::combat::combat_weapon::is_occupied(entity, object) {
                        i64::from(crate::sim::combat::combat_weapon::occupied_reach_cells(object, self.rules))
                    } else {
                        0
                    }
                });
                (value, Status::Ok)
            }
            _ => (0, Status::Unsupported),
        }
    }


    /// Round31 append-only semantic state reads (438..465). Returns `None`
    /// for every other property so the existing dispatch is unchanged.
    fn round31_object_property(
        &self,
        entity: &GameEntity,
        status: HotStatus,
        own: bool,
        seen: Sight,
        name: &str,
    ) -> Option<(i64, Status)> {
        let sim = self.sim;
        let visible_public = own || matches!(seen, Sight::AsItself);
        Some(match name {
            "RadiationExposed" => {
                if !visible_public { return Some(HIDDEN); }
                let cell = (entity.position.rx(), entity.position.ry());
                let level = sim
                    .radiation()
                    .damaging_level(cell, self.rules.radiation.level_max);
                let category = matches!(
                    entity.category(),
                    EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
                ) || (entity.category().is_structure() && self.rules.phobos());
                (
                    i64::from(
                        status.is_active()
                            && !status.in_limbo()
                            && category
                            && level > 0,
                    ),
                    Status::Ok,
                )
            }
            "BerserkActive" | "BerserkRemaining" => {
                if !visible_public { return Some(HIDDEN); }
                let state = sim.entities().berserk(entity.stable_id());
                match name {
                    "BerserkActive" => (i64::from(state.is_active()), Status::Ok),
                    _ if own => (i64::from(state.timer()), Status::Ok),
                    _ => return Some(HIDDEN),
                }
            }
            "TemporalTargeted" | "TemporalWarpRemaining" => {
                if !visible_public { return Some(HIDDEN); }
                if name == "TemporalWarpRemaining" && !own { return Some(HIDDEN); }
                let targeted = entity.temporal().is_warped();
                match name {
                    "TemporalTargeted" => (i64::from(targeted), Status::Ok),
                    _ => {
                        let remaining = entity
                            .temporal()
                            .chain_head()
                            .and_then(|head| sim.entities().get(head))
                            .and_then(|head| head.temporal().link())
                            .map(|link| link.warp_remaining())
                            .or_else(|| entity.temporal().warp_remaining());
                        match remaining {
                            Some(remaining) => (i64::from(remaining), Status::Ok),
                            // A targeted object whose head/link does not resolve
                            // is Unknown; never present a fabricated 0 remainder.
                            None if targeted => (0, Status::Unsupported),
                            None => (0, Status::Ok),
                        }
                    }
                }
            }
            "EmpActive" | "EmpRemaining" => {
                if !visible_public { return Some(HIDDEN); }
                if name == "EmpRemaining" && !own { return Some(HIDDEN); }
                let remaining = entity.emp_remaining();
                match name {
                    "EmpActive" => (i64::from(remaining > 0), Status::Ok),
                    _ => (i64::from(remaining), Status::Ok),
                }
            }
            "Operational" | "OperationalReason" => {
                // Operational/Reason model only status offline / PoweredBy /
                // building online+derelict+Ares toggle. It intentionally does
                // NOT include house LowPower, EMP or Temporal targeting: a
                // consumer must combine it with EmpActive/TemporalTargeted (and
                // house power) and must not treat true as can-fire/full
                // capability.
                if !visible_public { return Some(HIDDEN); }
                if name == "OperationalReason" && !own { return Some(HIDDEN); }
                let structure = entity.category().is_structure();
                let powered_down = entity
                    .seldom
                    .ares
                    .powered_by
                    .as_ref()
                    .is_some_and(|source| !source.powered());
                let offline = status.is_offline();
                let derelict = structure && entity.building_derelict();
                let building_offline = structure && !entity.building_online();
                let toggle_off = structure && entity.ares_toggled_off();
                let reason: i64 = if powered_down {
                    2
                } else if offline {
                    1
                } else if derelict {
                    4
                } else if building_offline {
                    if toggle_off { 5 } else { 3 }
                } else {
                    0
                };
                if name == "Operational" {
                    (i64::from(reason == 0), Status::Ok)
                } else {
                    (reason, Status::Ok)
                }
            }
            "EffectiveArmorMultiplier"
            | "EffectiveFirepowerMultiplier"
            | "EffectiveSpeedMultiplier"
            | "EffectiveROFMultiplier"
            | "EffectiveWeaponRangeMultiplier" => {
                if !own { return Some(HIDDEN); }
                let value = match name {
                    "EffectiveArmorMultiplier" => {
                        f64::from_bits(entity.armor_multiplier().bits())
                            * entity.with_module_modifiers(
                                crate::sim::ext_state::Stat::Armor,
                                entity.phobos_armor_multiplier(),
                            )
                    }
                    "EffectiveFirepowerMultiplier" => {
                        f64::from_bits(entity.firepower_multiplier().bits())
                            * entity.effect_firepower_multiplier()
                    }
                    "EffectiveSpeedMultiplier" => {
                        f64::from_bits(entity.speed_multiplier().bits())
                            * entity.effect_speed_multiplier()
                    }
                    "EffectiveROFMultiplier" => {
                        f64::from_bits(entity.attached_rof_multiplier().bits())
                            * entity.effect_rof_multiplier()
                            * entity.seldom.crate_multipliers.rof_factor()
                    }
                    _ => {
                        let mut multiplier = entity.seldom.crate_multipliers.range_factor()
                            * entity.with_module_modifiers(
                                crate::sim::ext_state::Stat::RangeMultiplier,
                                1.0,
                            );
                        // Module WeaponRangeExtra is a flat additive term in
                        // leptons, just like Phobos flat ExtraRange; a pure
                        // multiplier cannot encode it. Refuse rather than
                        // publish a value that omits an active flat extra.
                        if entity.module_range_terms().is_some_and(|(_, extra)| extra != 0) {
                            return Some((0, Status::Unsupported));
                        }
                        if self.rules.phobos()
                            && entity.phobos_stat_multipliers().has_range_modifier
                        {
                            let effects = self.rules.attach_effect_types().types();
                            for (_, effect) in
                                entity.phobos_attach_effects().active_effects(effects)
                            {
                                if !effect.has_range_modifier() {
                                    continue;
                                }
                                if !effect.weapon_range_allow_weapons.is_empty()
                                    || !effect.weapon_range_disallow_weapons.is_empty()
                                {
                                    return Some((0, Status::Unsupported));
                                }
                                // This property is a pure multiplier. Native
                                // range composition multiplies first and then
                                // adds `sum(ExtraRange) * 256` leptons (flat
                                // cells); that additive term cannot be encoded
                                // as a multiplier without a weapon base range.
                                // Refuse rather than publish a value missing an
                                // active flat ExtraRange.
                                if effect.weapon_range_extra_range != 0.0 {
                                    return Some((0, Status::Unsupported));
                                }
                                multiplier *= effect.weapon_range_multiplier.max(0.0);
                            }
                        }
                        multiplier
                    }
                };
                if !value.is_finite() {
                    return Some((0, Status::Unsupported));
                }
                ((value * 65536.0).round() as i64, Status::Ok)
            }
            "AttachEffectActive" | "AttachEffectCount" | "AttachEffectRemaining" => {
                if !visible_public { return Some(HIDDEN); }
                // AttachEffect entries may be purely numeric/no visible animation
                // and may still be delayed-pending; foreign exact presence is
                // not legally observable. Keep all three own-only.
                if !own { return Some(HIDDEN); }
                let ares = entity.seldom.ares.attach_effects.entries();
                // Phobos instances can be pending in an initial delay, a
                // recreation/refresh delay or uninitialized; `active_effects`
                // applies the same IsActive (delay + online) predicate as stat
                // folds. Only active instances count.
                // Ares `entries()` is the in-force list: its only pending
                // state is the separate type self-effect (`self_effect`), which
                // is not an entry until delay==0 admission and has no per-entry
                // pending/announce flag. That residual limitation is documented
                // in status.md (HOOK if Ares exposes a per-entry pending state).
                // Both sources remain own-only (Lead Round31 ACL tightening).
                let effects = self.rules.attach_effect_types().types();
                let phobos_active: Vec<_> = if self.rules.phobos() {
                    entity
                        .phobos_attach_effects()
                        .active_effects(effects)
                        .collect()
                } else {
                    Vec::new()
                };
                let count = ares.len() + phobos_active.len();
                match name {
                    "AttachEffectActive" => (i64::from(count > 0), Status::Ok),
                    "AttachEffectCount" => (i64::try_from(count).unwrap_or(i64::MAX), Status::Ok),
                    _ => {
                        let mut shortest: Option<i32> = None;
                        for remaining in ares
                            .iter()
                            .map(|entry| entry.remaining())
                            .chain(
                                phobos_active
                                    .iter()
                                    .map(|(instance, _)| instance.remaining()),
                            )
                            .filter(|remaining| *remaining > 0)
                        {
                            shortest = Some(
                                shortest.map_or(remaining, |current| current.min(remaining)),
                            );
                        }
                        if let Some(remaining) = shortest {
                            (i64::from(remaining), Status::Ok)
                        } else if count > 0 {
                            (-1, Status::Ok)
                        } else {
                            (0, Status::Ok)
                        }
                    }
                }
            }
            "InvulnerabilityKind" | "ForceShieldActive" | "IronCurtainActive" => {
                if !visible_public { return Some(HIDDEN); }
                // Exact kind and kind-specific activity are own-only; a visible
                // foreign object uses the existing public bool
                // `VisibleEnemyInvulnerable` instead.
                if !own { return Some(HIDDEN); }
                let frame = sim.session().binary_frame();
                let kind = sim.entities().invulnerability(entity.stable_id())
                    .filter(|state| state.is_active(frame as i32))
                    .map(|state| state.kind());
                use crate::sim::superweapon::invulnerability::InvulnKind;
                match name {
                    "InvulnerabilityKind" => {
                        let value = match kind {
                            Some(InvulnKind::IronCurtain) => 1,
                            Some(InvulnKind::ForceShield) => 2,
                            None => 0,
                        };
                        (value, Status::Ok)
                    }
                    "ForceShieldActive" => (
                        i64::from(matches!(kind, Some(InvulnKind::ForceShield))),
                        Status::Ok,
                    ),
                    _ => (
                        i64::from(matches!(kind, Some(InvulnKind::IronCurtain))),
                        Status::Ok,
                    ),
                }
            }
            "Prone" | "Webbed" | "WebRemaining" | "FearLevel" | "Psycho" => {
                if !visible_public { return Some(HIDDEN); }
                if matches!(name, "WebRemaining" | "FearLevel" | "Psycho") && !own {
                    return Some(HIDDEN);
                }
                let frame = sim.session().binary_frame() as i32;
                let infantry = entity.infantry.as_ref();
                match name {
                    "Prone" => (
                        i64::from(infantry.is_some_and(|infantry| infantry.is_prone())),
                        Status::Ok,
                    ),
                    "Webbed" => (i64::from(entity.is_webbed(frame)), Status::Ok),
                    "WebRemaining" => (i64::from(entity.web_remaining(frame)), Status::Ok),
                    "FearLevel" => (
                        infantry.map_or(0, |infantry| i64::from(infantry.fear_level())),
                        Status::Ok,
                    ),
                    _ => (
                        i64::from(infantry.is_some_and(|infantry| infantry.is_psycho())),
                        Status::Ok,
                    ),
                }
            }
            _ => return None,
        })
    }
    /// A live, actually detected stock warning yields its public, in-playfield
    /// cell, even through fog. This does not look at the missile's raw aim.
    fn public_psi_warning_cell(
        &self,
        anim: &crate::sim::anim_class::AnimObject,
    ) -> Option<(u16, u16)> {
        let sim = self.sim;
        if anim.completed()
            || !sim.interner().resolve(anim.type_id()).eq_ignore_ascii_case(
                crate::rules::effect_asset_catalog::PSI_WARNING_ANIM,
            )
            || !sim.psi_warning_detected_by(self.house(), anim, self.rules)
        {
            return None;
        }
        let world = anim.world_coord();
        let cell = (
            u16::try_from(world.x.div_euclid(256)).ok()?,
            u16::try_from(world.y.div_euclid(256)).ok()?,
        );
        if sim.playfield_bounds().is_some_and(|bounds| {
            !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(cell.0), i32::from(cell.1)), Some(bounds), sim.resolved_terrain(),
            )
        }) {
            return None;
        }
        Some(cell)
    }

    fn psychic_detection_sites_cached(
        &self,
    ) -> std::borrow::Cow<'_, [(crate::sim::components::DriveCoord, i32)]> {
        if let Some(batch) = self.batch {
            std::borrow::Cow::Borrowed(batch.psychic_sites.get_or_init(|| {
                self.sim
                    .psychic_detection_sites(self.house(), self.rules)
                    .collect()
            }))
        } else {
            std::borrow::Cow::Owned(
                self.sim
                    .psychic_detection_sites(self.house(), self.rules)
                    .collect(),
            )
        }
    }

    fn psi_nuke_warning_at(&self, x: u16, y: u16) -> bool {
        self.sim.anims().any(|(_, anim)| self.public_psi_warning_cell(anim) == Some((x, y)))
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
        if name == "SuperTargetAdmits" {
            // Append-only 435: own-house superweapon target admission for a
            // currently visible cell (query.type_ref SuperWeapon TypeRef).
            if at.house.is_some_and(|house| house != self.index) {
                return Ok(HIDDEN);
            }
            return Ok(self.super_target_admits_read((x, y), at));
        }
        if matches!(name, "DeployAdmitsAt" | "DeploySiteAdmits") {
            // Append-only 433/434: own live DeploysInto maker (view.object) +
            // matching yard building type (view.placing / query.type_ref).
            // Foreign/absent viewpoints are normalized away by StandardPlayer
            // find; no foreign maker is ever read.
            if at.house.is_some_and(|house| house != self.index) {
                return Ok(HIDDEN);
            }
            return Ok(match name {
                "DeployAdmitsAt" => self.deploy_admits_at_read((x, y), at),
                "DeploySiteAdmits" => self.deploy_site_admits_read((x, y), at),
                _ => unreachable!(),
            });
        }
        if name == "EligibleFactory" {
            // Append-only 430: query.type_ref is the product TechnoType
            // (`View::placing` for a Cells query). 1 only at the anchor cell of
            // an own factory that native eligible_factories admits for that
            // product; visible-cell only, no foreign/hidden state.
            if at.house.is_some_and(|house| house != self.index) {
                return Ok(HIDDEN);
            }
            return Ok(self.eligible_factory_cell_read((x, y), at));
        }
        if matches!(
            name,
            "BuildingPerimeterRows" | "ClearForDeploy" | "WallSiteAdmits" | "PlacementAdmits"
        ) {
            // Append-only GAP_ABI safe cell reads (417/418/419/421): fixed to
            // the authenticated seat; a foreign viewpoint never switches it.
            if at.house.is_some_and(|house| house != self.index) {
                return Ok(HIDDEN);
            }
            let gap_result = match name {
                "BuildingPerimeterRows" => self.building_perimeter_row_read((x, y), at),
                "ClearForDeploy" => reader.clear_for_deploy_gate(x, y, at),
                "WallSiteAdmits" => reader.placeable_gate(x, y, at, false),
                "PlacementAdmits" => reader.placeable_gate(x, y, at, true),
                _ => unreachable!(),
            };
            return Ok(gap_result);
        }
        if name == "Placeable" || name == "KnownPlaceable" {
            // Safe placement preview: a foreign viewpoint never switches the
            // seat house, and the gate requires the whole footprint in sight.
            // Maps, mods and older bots read `Placeable` for the whole map.
            if at.house.is_some_and(|house| house != self.index) {
                return Ok(HIDDEN);
            }
            return Ok(reader.placeable_gate(x, y, at, true));
        }
        if name == "CellVisible" {
            // Current seat-house live line-of-sight visibility only (the
            // simulation's sight, the same on every machine), distinct from
            // the remembered `Revealed` exploration flag. No other seat's fog
            // and no hidden unit/object state is consulted. Off-map NotFound;
            // a fog buffer with no allocated extent (no fog) is Unsupported.
            let fog = self.sim.fog();
            if fog.width() == 0 || fog.height() == 0 {
                return Ok((0, Status::Unsupported));
            }
            if x >= fog.width() || y >= fog.height() {
                return Ok((0, Status::NotFound));
            }
            if let Some(terrain) = self.sim.resolved_terrain()
                && terrain.cell(x, y).is_none()
            {
                return Ok((0, Status::NotFound));
            }
            let visible = fog.simulation_sight(self.house()).shows_objects_at(
                x,
                y,
                true,
                self.sim.resolved_terrain(),
            );
            return Ok((i64::from(visible), Status::Ok));
        }
        if name == "GroundWalkable" {
            // Native corridor ground observation composition:
            // cell in sight + in-playfield + PathGrid::is_walkable
            // (native Observation::is_ground_walkable). Cells out of sight
            // are HIDDEN so hidden terrain/structure state cannot leak;
            // absent terrain or ground grid is Unknown (Unsupported). This is
            // the canonical PathGrid projection, not a per-SpeedType Passable
            // row and not an occupancy scan.
            let Some(terrain) = self.sim.resolved_terrain() else {
                return Ok((0, Status::Unsupported));
            };
            if terrain.cell(x, y).is_none() {
                return Ok((0, Status::NotFound));
            }
            let fog = self.sim.fog();
            if fog.width() == 0 || fog.height() == 0 {
                return Ok((0, Status::Unsupported));
            }
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            let Some(grid) = self.sim.path_grid() else {
                return Ok((0, Status::Unsupported));
            };
            let in_playfield = match self.sim.playfield_bounds() {
                None => true,
                Some(bounds) => crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(x), i32::from(y)),
                    Some(bounds),
                    self.sim.resolved_terrain(),
                ),
            };
            if !in_playfield {
                return Ok((0, Status::Ok));
            }
            return Ok((i64::from(grid.is_walkable(x, y)), Status::Ok));
        }
        if name == "InPlayfield" {
            // Native `Observation::is_cell_in_playfield` (observation.rs:1361):
            // public playfield geometry only; absent playfield authority means
            // true (fixtures), otherwise the height-aware playfield predicate.
            // No fog, object or hidden-enemy read is involved.
            let inside = match self.sim.playfield_bounds() {
                None => true,
                Some(bounds) => crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(x), i32::from(y)),
                    Some(bounds),
                    self.sim.resolved_terrain(),
                ),
            };
            return Ok((i64::from(inside), Status::Ok));
        }
        if name == "VisibleCrate" {
            // Native `Observation::visible_crate_at`: the live crate overlay
            // (or, without an overlay grid, a non-empty crate-authority slot)
            // on a cell the seat currently sees. A crate behind fog is never
            // disclosed (HIDDEN), and this never reads any hidden entity or
            // remembered crate outside current sight.
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            let visible = match self.sim.overlay_grid() {
                Some(grid) if x < grid.width() && y < grid.height() => {
                    grid.cell(x, y)
                        .overlay_id
                        .and_then(|id| self.rules.overlay_registry().flags(id))
                        .is_some_and(|flags| flags.crate_type)
                }
                Some(_) => false,
                None => self.sim.crate_authority().slots().iter().any(|slot| {
                    !slot.is_empty()
                        && i32::from(x) == i32::from(slot.cell_x)
                        && i32::from(y) == i32::from(slot.cell_y)
                }),
            };
            return Ok((i64::from(visible), Status::Ok));
        }
        if name == "CanReachBy" {
            // Spatial query: target cell is the subject, own actor is the
            // viewpoint. Uses only the static map ZoneGrid (terrain/path/bridge
            // topology); no entity occupancy or dynamic path search, so hidden
            // units/buildings cannot alter the answer. No zone grid/zone map or
            // no own viewpoint actor is Unknown (Unsupported); off-map NotFound.
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let sim = self.sim;
            let Some(entity) = sim.entities().get(actor) else {
                return Ok((0, Status::Gone));
            };
            if entity.owner() != self.house() {
                return Ok(HIDDEN);
            }
            if !sim.entities().is_alive(actor)
                || sim.entities().in_limbo(actor)
                || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
            {
                return Ok((0, Status::Gone));
            }
            let Some(object) = entity_object_type(sim.interner(), entity, self.rules) else {
                return Ok((0, Status::NotFound));
            };
            if matches!(object.movement_zone, crate::rules::locomotor_type::MovementZone::Invalid) {
                return Ok((0, Status::Unsupported));
            }
            let Some(terrain) = sim.resolved_terrain() else {
                return Ok((0, Status::Unsupported));
            };
            if terrain.cell(x, y).is_none() {
                return Ok((0, Status::NotFound));
            }
            let Some(zones) = sim.zone_grid() else {
                return Ok((0, Status::Unsupported));
            };
            if zones.map_for(object.movement_zone).is_none() {
                return Ok((0, Status::Unsupported));
            }
            use crate::sim::movement::locomotor::MovementLayer;
            let reachable = zones.can_reach(
                object.movement_zone,
                (entity.position.rx(), entity.position.ry()),
                MovementLayer::Ground,
                (x, y),
                MovementLayer::Ground,
            );
            return Ok((i64::from(reachable), Status::Ok));
        }
        if name == "ShoreReachBy" {
            // Spatial query: target front cell subject + own afloat water actor
            // viewpoint. Native long shore water-post offsets around the target;
            // a post must be an open-water map cell in the same static Water
            // ZoneGrid zone as the actor. No entity occupancy, no visible-enemy
            // safety claim (Guest combines visible safety); unknown if no zone
            // data or the actor is not in a valid water zone.
            let Some(actor) = at.object else {
                return Ok((0, Status::Unsupported));
            };
            let sim = self.sim;
            let Some(entity) = sim.entities().get(actor) else {
                return Ok((0, Status::Gone));
            };
            if entity.owner() != self.house() {
                return Ok(HIDDEN);
            }
            if !sim.entities().is_alive(actor)
                || sim.entities().in_limbo(actor)
                || !sim.entities().hot_of(actor).is_some_and(|hot| hot.health().current() > 0)
            {
                return Ok((0, Status::Gone));
            }
            let Some(terrain) = sim.resolved_terrain() else {
                return Ok((0, Status::Unsupported));
            };
            if terrain.cell(x, y).is_none() {
                return Ok((0, Status::NotFound));
            }
            let Some(zones) = sim.zone_grid() else {
                return Ok((0, Status::Unsupported));
            };
            use crate::rules::locomotor_type::MovementZone;
            if zones.map_for(MovementZone::Water).is_none() {
                return Ok((0, Status::Unsupported));
            }
            let actor_cell = (entity.position.rx(), entity.position.ry());
            let Some(actor_zone) =
                zones.get_zone_id_native(terrain, actor_cell, MovementZone::Water, false)
            else {
                return Ok((0, Status::Unsupported));
            };
            let water = crate::rules::terrain_rules::LandType::Water.as_index();
            for r in [1i32, 2, 4, 6, 8, 10, 12, 16, 20, 24] {
                let d = if r > 12 { r * 2 / 3 } else { r };
                for (dx, dy) in [(r, 0), (-r, 0), (0, r), (0, -r), (d, d), (-d, d), (d, -d), (-d, -d)] {
                    let px = i32::from(x) + dx;
                    let py = i32::from(y) + dy;
                    let (Ok(px), Ok(py)) = (u16::try_from(px), u16::try_from(py)) else {
                        continue;
                    };
                    let Some(cell) = terrain.cell(px, py) else {
                        continue;
                    };
                    if cell.land_type != water {
                        continue;
                    }
                    if zones.get_zone_id_native(terrain, (px, py), MovementZone::Water, false)
                        == Some(actor_zone)
                    {
                        return Ok((1, Status::Ok));
                    }
                }
            }
            return Ok((0, Status::Ok));
        }
        if name == "NavalContactSensedAt" {
            // Public visible-cell sensor fact: fogged/unseen cells are HIDDEN
            // (never expose own sensor coverage through fog); visible cells
            // answer 1 when the seat house has a sensor at this cell, else 0.
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            let sensed = self.sim.fog().has_sensor_for_house(self.house(), x, y);
            return Ok((i64::from(sensed), Status::Ok));
        }
        if name == "WallAt" || name == "WallOwnerAt" || name == "WallUpperDamage" {
            // Public visible-cell wall facts. Fogged/unseen cells are HIDDEN
            // (never reveal an overlay/wall owner through fog); no overlay
            // grid is Unsupported (Unknown). WallAt reads public rules overlay
            // wall flag; WallUpperDamage returns the visible wall overlay_data
            // upper damage nibble (0 for non-wall/undamaged); WallOwnerAt reads
            // the grid owner only when an overlay exists (house ref or 0).
            if self.sim.resolved_terrain().is_some_and(|terrain| terrain.cell(x, y).is_none()) {
                return Ok((0, Status::NotFound));
            }
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            let Some(grid) = self.sim.overlay_grid() else {
                return Ok((0, Status::Unsupported));
            };
            let cell = grid.cell(x, y);
            let wall = cell
                .overlay_id
                .and_then(|id| self.rules.overlay_registry().flags(id))
                .is_some_and(|flags| flags.wall);
            if name == "WallAt" {
                return Ok((i64::from(wall), Status::Ok));
            }
            if name == "WallUpperDamage" {
                // Native joint_ops reads visible wall_at -> overlay_data >> 4.
                let nibble = if wall { i64::from(cell.overlay_data >> 4) } else { 0 };
                return Ok((nibble, Status::Ok));
            }
            if cell.overlay_id.is_none() {
                return Ok((0, Status::Ok));
            }
            let Some(owner) = cell.wall_owner else {
                return Ok((0, Status::Ok));
            };
            let Some(index) = self.sim.houses().index_of(owner) else {
                return Ok((0, Status::Gone));
            };
            return Ok((crate::sim::ext_state::house_ref(index), Status::Ok));
        }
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
        if name == "RadiationLevel" {
            // Current-visible real-time radiation level (clamped damaging
            // level); fogged/revealed-only cells HIDDEN, never hidden sites.
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            let level = self
                .sim
                .radiation()
                .damaging_level((x, y), self.rules.radiation.level_max);
            return Ok((i64::from(level.max(0)), Status::Ok));
        }
        if matches!(name, "VisibleGasCloud" | "GasDensity") {
            // Real live GasCloudSys particles only; fogged/revealed-only
            // cells are hidden and no particle/source identity is exposed.
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            let density = self.gas_density(x, y);
            return Ok((
                if name == "GasDensity" { i64::from(density) } else { i64::from(density > 0) },
                Status::Ok,
            ));
        }
        if matches!(name, "StrikeKind" | "StrikeRadius") {
            // Public stock superweapon warning on a currently visible cell:
            // dynamic strike info is never returned through fog (HIDDEN), and
            // only playfield cells can carry a strike. A visible cell without
            // a warned strike answers 0. Bitmask: 1=Nuclear, 2=Lightning,
            // 4=Dominator; radius is the max radius among strikes at this cell.
            // Nuclear PSIWARN detected by this seat's psychic sensors is a
            // legal public warning even over fog (only the warning cell is
            // exposed, never the hidden launch source). Dominator/Lightning
            // still require normal current sight in observed_*().
            if !self.cell_in_sight(x, y) && !self.psi_nuke_warning_at(x, y) {
                return Ok(HIDDEN);
            }
            let in_playfield = match self.sim.playfield_bounds() {
                None => true,
                Some(bounds) => crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(x), i32::from(y)),
                    Some(bounds),
                    self.sim.resolved_terrain(),
                ),
            };
            if !in_playfield {
                return Ok((0, Status::Ok));
            }
            let (kinds, radius) = self.observed_superweapon_strike_at(x, y);
            let value = if name == "StrikeKind" {
                i64::from(kinds)
            } else {
                i64::from(radius)
            };
            return Ok((value, Status::Ok));
        }
        if name == "PsychicWarning" {
            // A live, actually detected PsiWarning anim alerts its public
            // cell even through fog, mirroring the nuclear PSIWARN path of
            // StrikeKind; a visible cell without one answers 0 and a fogged
            // cell without a detected warning stays HIDDEN.
            if self.psi_nuke_warning_at(x, y) {
                return Ok((1, Status::Ok));
            }
            if !self.cell_in_sight(x, y) {
                return Ok(HIDDEN);
            }
            return Ok((0, Status::Ok));
        }
        let readable = if SIM_CELL.contains(&name) {
            false
        } else if OWN_CELL.contains(&name) {
            true
        } else {
            self.cell_in_sight(x, y)
        };
        if !readable {
            return Ok(HIDDEN);
        }
        if name == "OreStock" {
            // Only this seat-gated path exposes the native resource stage.
            // OverlayData=0 on a mineral tile means one unit, not absence.
            let Some(grid) = self.sim.overlay_grid() else {
                return Ok((0, Status::Unsupported));
            };
            let cell = grid.cell(x, y);
            let Some(id) = cell.overlay_id else {
                return Ok((0, Status::Ok));
            };
            return Ok(match self.rules.overlay_registry()
                .tiberium_type_for_overlay(&self.rules.tiberium_types, id)
            {
                Ok(Some(_)) => (i64::from(cell.overlay_data) + 1, Status::Ok),
                Ok(None) => (0, Status::Ok),
                Err(_) => (0, Status::Unsupported),
            });
        }
        reader.read_in(reference, prop, at)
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

    // The caller has already checked on-map and current sight. Only lawful
    // visible cells enter the sparse index, so hidden particles cannot change
    // the index's key bound or its observable answers.
    fn gas_density(&self, x: u16, y: u16) -> i32 {
        if let Some(batch) = self.batch {
            if let Some(index) = batch.gas.get_or_init(|| {
                let mut index = BTreeMap::<(u16, u16), i32>::new();
                for (px, py) in self.sim.particle_systems().live_gas_cloud_cells(self.rules) {
                    if !self.cell_in_sight(px, py) {
                        continue;
                    }
                    if index.len() >= MAX_BATCH_KEYS && !index.contains_key(&(px, py)) {
                        return None;
                    }
                    let density = index.entry((px, py)).or_default();
                    *density = density.saturating_add(1);
                }
                Some(index)
            }) {
                return index.get(&(x, y)).copied().unwrap_or(0);
            }
        }
        self.sim.particle_systems().gas_cloud_density_at(self.rules, x, y)
    }

    pub(super) fn find(
        &self,
        query: &Query,
        cap: usize,
    ) -> Result<(FindPage, Status), Invalid> {
        // Public projectiles in flight are observable through the same seat
        // gate (`ReadGate::lists` lists only own/allied/in-sight bullets);
        // the sim-only object scopes stay refused.
        if SIM_SCOPES.contains(&query.scope) && query.scope != vera20k_wasm_ext::SCOPE_PROJECTILES {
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
        // Pair/spatial properties that require an own active actor as the
        // query viewpoint cannot be evaluated for the normalized house:
        // report Unknown/Unsupported instead of silently making every clause
        // false and returning a misleading empty Ok page.
        let viewpoint_property = |names: &[&str]| {
            query.clauses.iter().any(|clause| matches!(
                clause.subject,
                vera20k_wasm_ext::ClauseSubject::Property(prop)
                    if property_name(prop).is_some_and(|name| names.contains(&name))
            ))
        };
        if !own_object && viewpoint_property(&[
            "CanReachBy", "ShoreReachBy", "CanControlNeutralBy",
        ]) {
            return Ok((FindPage::default(), Status::Unsupported));
        }
        if query.scope == vera20k_wasm_ext::SCOPE_CELLS
            && viewpoint_property(&["CanReachBy", "ShoreReachBy"])
            && (self.sim.resolved_terrain().is_none() || self.sim.zone_grid().is_none())
        {
            return Ok((FindPage::default(), Status::Unsupported));
        }
        if query.scope == SCOPE_OBJECTS
            && let Ok(Some(Ref::Type { kind: NAME_SUPER_WEAPON, id })) =
                decode_ref(query.type_ref)
        {
            let valid = usize::try_from(id).ok()
                .and_then(|index| self.rules.super_weapon_order.get(index))
                .and_then(|name| self.rules.super_weapon(name)).is_some();
            if !valid {
                return Ok((FindPage::default(), Status::Unsupported));
            }
        }
        if query.scope == SCOPE_OBJECTS && seen_filters(self, &mut query)?.is_some() {
            return Ok((FindPage::default(), Status::Gone));
        }
        // Exact public-warning query: avoid a map-wide cell scan (and never
        // count hidden warnings in its pagination or meter). Same row keys
        // and seat gate as the general Cells query, including sensor PSIWARN.
        if query.scope == vera20k_wasm_ext::SCOPE_CELLS
            && query.area == vera20k_wasm_ext::Area::Map
            && query.type_ref == 0 && query.owner == 0
            && matches!(query.clauses.as_slice(), [Clause {
                subject: ClauseSubject::Property(prop), op: Op::Ne, value: 0
            }] if property_name(*prop) == Some("StrikeKind"))
        {
            if self.sim.resolved_terrain().is_none() {
                return Ok((FindPage::default(), Status::Unsupported));
            }
            let mut cells: Vec<_> = self.public_stock_strikes().into_iter()
                .map(|(_, (x, y), _)| (x, y))
                .filter(|&(x, y)| self.cell_listed(x, y))
                .map(|(x, y)| ((i64::from(y) << 16) | i64::from(x), cell_ref(x, y)))
                .collect();
            cells.sort_unstable();
            cells.dedup();
            let mut page = FindPage::default();
            for (key, reference) in cells.into_iter().filter(|(key, _)| *key >= query.after) {
                if page.found.len() == cap {
                    page.resume = Some(key);
                    break;
                }
                if !page.examine(key, &query) {
                    break;
                }
                page.found.push((key, reference));
            }
            return Ok((page, Status::Ok));
        }
        // Exact Psychic Sensor warning query: enumerate only live, detected
        // warning anim cells (including through fog, matching `cell_read`) so
        // map-wide queries avoid scanning every cell and every anim per cell.
        if query.scope == vera20k_wasm_ext::SCOPE_CELLS
            && query.area == vera20k_wasm_ext::Area::Map
            && query.type_ref == 0
            && query.owner == 0
            && matches!(query.clauses.as_slice(), [Clause {
                subject: ClauseSubject::Property(prop), op: Op::Eq, value: 1
            }] if property_name(*prop) == Some("PsychicWarning"))
        {
            if self.sim.resolved_terrain().is_none() {
                return Ok((FindPage::default(), Status::Unsupported));
            }
            let mut cells: Vec<_> = self
                .sim
                .anims()
                .filter_map(|(_, anim)| self.public_psi_warning_cell(anim))
                .filter(|&(x, y)| self.cell_listed(x, y))
                .map(|(x, y)| ((i64::from(y) << 16) | i64::from(x), cell_ref(x, y)))
                .collect();
            cells.sort_unstable();
            cells.dedup();
            let mut page = FindPage::default();
            for (key, reference) in cells.into_iter().filter(|(key, _)| *key >= query.after) {
                if page.found.len() == cap {
                    page.resume = Some(key);
                    break;
                }
                if !page.examine(key, &query) {
                    break;
                }
                page.found.push((key, reference));
            }
            return Ok((page, Status::Ok));
        }
        // Exact visible-crate query: enumerate only currently visible crate
        // cells instead of charging the scan meter for every fogged cell.
        // Row keys and the seat gate match the general Cells query.
        if query.scope == vera20k_wasm_ext::SCOPE_CELLS
            && query.area == vera20k_wasm_ext::Area::Map
            && query.type_ref == 0 && query.owner == 0
            && matches!(query.clauses.as_slice(), [Clause {
                subject: ClauseSubject::Property(prop), op: Op::Eq, value: 1
            }] if property_name(*prop) == Some("VisibleCrate"))
        {
            if self.sim.resolved_terrain().is_none() {
                return Ok((FindPage::default(), Status::Unsupported));
            }
            let mut cells: Vec<(i64, i64)> = Vec::new();
            match self.sim.overlay_grid() {
                Some(grid) => {
                    let (w, h) = (grid.width(), grid.height());
                    for y in 0..h {
                        for x in 0..w {
                            let is_crate = grid
                                .cell(x, y)
                                .overlay_id
                                .and_then(|id| self.rules.overlay_registry().flags(id))
                                .is_some_and(|flags| flags.crate_type);
                            if is_crate && self.cell_in_sight(x, y) {
                                cells.push(((i64::from(y) << 16) | i64::from(x), cell_ref(x, y)));
                            }
                        }
                    }
                }
                None => {
                    for slot in self.sim.crate_authority().slots() {
                        let (Ok(sx), Ok(sy)) = (
                            u16::try_from(slot.cell_x),
                            u16::try_from(slot.cell_y),
                        ) else {
                            continue;
                        };
                        if !slot.is_empty() && self.cell_in_sight(sx, sy) {
                            cells.push((
                                (i64::from(sy) << 16) | i64::from(sx),
                                cell_ref(sx, sy),
                            ));
                        }
                    }
                }
            }
            cells.sort_unstable();
            cells.dedup();
            let mut page = FindPage::default();
            for (key, reference) in cells.into_iter().filter(|(key, _)| *key >= query.after) {
                if page.found.len() == cap {
                    page.resume = Some(key);
                    break;
                }
                if !page.examine(key, &query) {
                    break;
                }
                page.found.push((key, reference));
            }
            return Ok((page, Status::Ok));
        }
        // Prefer the callback index when present; standalone immutable
        // queries still own a short-lived page index. Candidate order, scan
        // budget, resume key and statuses remain owned by the generic Reader.
        if self.batch.is_some() {
            let mut reader = self.reader();
            reader.gate = Some(self);
            return reader.find(&query, cap);
        }
        let batch = BatchReadIndex::default();
        let gated = StandardSeatView {
            sim: self.sim, rules: self.rules, index: self.index, batch: Some(&batch),
        };
        let mut reader = gated.reader();
        reader.gate = Some(&gated);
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
    let mut super_weapon_query = false;
    if query.type_ref != 0 {
        match decode_ref(query.type_ref)? {
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            }) if i32::try_from(id).is_ok_and(|id| techno_type(view.rules, id).is_some()) => {}
            Some(Ref::Type {
                kind: NAME_SUPER_WEAPON,
                ..
            }) => super_weapon_query = true,
            _ => {
                return Err(Invalid(format!(
                    "{:#x} is not a TechnoType or SuperWeapon type for an Objects query",
                    query.type_ref
                )));
            }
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
    let mut clauses: Vec<Clause> = [("Owner", query.owner)]
        .into_iter()
        .filter(|&(_, value)| value != 0)
        .filter_map(|(name, value)| clause(name, value))
        .collect();
    if !super_weapon_query {
        clauses.extend([("Type", query.type_ref)]
            .into_iter()
            .filter(|&(_, value)| value != 0)
            .filter_map(|(name, value)| clause(name, value)));
    }
    clauses.append(&mut query.clauses);
    query.clauses = clauses;
    query.owner = 0;
    if !super_weapon_query {
        query.type_ref = 0;
    }
    Ok(None)
}

/// Native `shot_projection_frames`: preserve floor(sqrt(dx² + dy²)) then
/// ceil division by speed with widened arithmetic; zero for zero-speed bullets.
fn shot_projection_frames(aim: (i32, i32), position: (i32, i32), speed: u16) -> u32 {
    if speed == 0 {
        return 0;
    }
    let dx = (i64::from(aim.0) - i64::from(position.0)).unsigned_abs();
    let dy = (i64::from(aim.1) - i64::from(position.1)).unsigned_abs();
    let xx = dx * dx;
    let yy = dy * dy;
    let distance = match xx.checked_add(yy) {
        Some(squared) => squared.isqrt(),
        None => (u128::from(xx) + u128::from(yy)).isqrt() as u64,
    };
    u32::try_from(distance.div_ceil(u64::from(speed))).unwrap_or(u32::MAX)
}

#[cfg(all(test, tests_sim_ext))]
#[path = "standard_reads_tests.rs"]
mod tests;
