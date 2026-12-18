//! Entity-owned destructor phases that run before Remove_Tracking and the
//! class destructor teardown. These hosts borrow only the owners each phase
//! uses; `world::lifecycle::uninit::destructor` owns only the phase order.

use super::EntityStore;
use crate::rules::ruleset::RuleSet;
use crate::sim::ext_modules::ExtModules;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::UninitContext;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::kill_passengers;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::world_spawn::entity_object_type;

/// `EntityClass` destructor prefix (`Unit7357D6..7357EF`,
/// `Infantry517DDB..517DEB`, `Aircraft4140C3..4140DC`): the CanBuild
/// tech-tree recheck and the Aircraft/Foot `KillPassengers(NULL)` before Team
/// leave and Remove_Tracking. Caller applies any passenger follow-ups before
/// the Team phase.
pub(crate) struct EntityDestructorPassengerPhase<'a> {
    pub(crate) entities: &'a EntityStore,
    pub(crate) call_follow_ups: &'a mut CallFollowUps,
    pub(crate) interner: &'a StringInterner,
    pub(crate) type_tech_levels: &'a TypeTechLevels,
    pub(crate) production: &'a ProductionState,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) debug_tools: &'a DebugTools,
    pub(crate) houses: &'a mut Houses,
    pub(crate) triggers: &'a TriggerRuntime,
    pub(crate) ext_modules: &'a ExtModules,
}

impl EntityDestructorPassengerPhase<'_> {
    pub(crate) fn run(
        &mut self,
        stable_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) -> (bool, bool, bool) {
        let foot = self.entities.get(stable_id).is_some_and(|entity| {
            entity.category() != crate::map::entities::EntityCategory::Structure
        });
        let infantry = self.entities.get(stable_id).is_some_and(|entity| {
            entity.category() == crate::map::entities::EntityCategory::Infantry
        });
        // Unit7357D6..7357EF, Infantry517DDB..517DEB and Aircraft
        // 4140C3..4140DC ask the existing House CanBuild4F7870 before
        // Team/Slave/Tracking removal. AtLimit(-1) requests the child's
        // current owner's House+1FC tech-tree refresh. The direct scalar
        // paths can arrive without an earlier UnInit.
        let rules = context.rules();
        if (game_state as u8) != 0
            && let Some(owner) = self.entities.get(stable_id).and_then(|entity| {
                matches!(
                    entity.category(),
                    crate::map::entities::EntityCategory::Unit
                        | crate::map::entities::EntityCategory::Infantry
                        | crate::map::entities::EntityCategory::Aircraft
                )
                .then(|| entity_object_type(self.interner, entity, rules))
                .flatten()
                .filter(|object| {
                    crate::sim::production::can_build(
                        self.entities,
                        self.interner,
                        self.type_tech_levels,
                        self.production,
                        self.session,
                        self.debug_tools,
                        self.houses,
                        self.triggers,
                        self.ext_modules,
                        rules,
                        entity.owner(),
                        object,
                        false,
                        false,
                    ) == crate::sim::production::CanBuild::AtLimit
                })
                .map(|_| entity.owner())
            })
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        // Constructor-complete Unit7357F6..735809, Infantry517DF2..517E05
        // and Aircraft4140EB..4140FE leave their Team before Remove_Tracking.
        // Their gate is the low byte of GameState[A8E9A0], independently of
        // ScenarioStarted[A8ED5C]. Foot4D3597..4D35C8 repeats the same shared
        // RemoveMember6EA870 when a class destructor retained the reference.
        // Source: original gamemd;
        // executed composed action7 cleanup: spatial_oracle/team_creation.
        // `AircraftClass::~AircraftClass @ 0x00414080` kills its passengers
        // with no attacker (`KillPassengers(NULL)`, `0x004140E3..0x004140E6`)
        // after the CanBuild test and before its Team leave. Ordinary UnInit
        // already emptied the cargo; a carrier destroyed without one has not.
        let killed_passengers = (game_state as u8) != 0
            && self.entities.get(stable_id).is_some_and(|entity| {
                entity.category() == crate::map::entities::EntityCategory::Aircraft
            });
        if killed_passengers {
            kill_passengers(self.call_follow_ups, stable_id, None, context.reborrow());
        }
        (foot, infantry, killed_passengers)
    }
}

/// `EntityClass` Team leave with Ares' prerequisite recheck
/// (`Unit7357F6`, `Infantry517DF2`, `Aircraft4140EB`). The caller applies
/// follow-ups before the next destructor phase.
pub(crate) struct EntityDestructorTeamLeavePhase<'a> {
    pub(crate) entities: &'a mut EntityStore,
    pub(crate) call_follow_ups: &'a mut CallFollowUps,
    pub(crate) interner: &'a StringInterner,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) object_placement_scope: &'a ObjectPlacementScope,
    pub(crate) teams: &'a mut dyn TeamRoster,
    pub(crate) houses: &'a mut Houses,
    pub(crate) triggers: &'a mut TriggerRuntime,
}

impl EntityDestructorTeamLeavePhase<'_> {
    pub(crate) fn run(&mut self, stable_id: u64, rules: &RuleSet) {
        // Ares3.0's Unit7357F6/Infantry517DF2/Aircraft4140EB hooks
        // run after the existing GameState/type/build-limit gates and
        // before LeaveTeam/RemoveTracking. Every declared alternate
        // requests a pass, even while another copy remains tracked.
        if rules.ares()
            && let Some(owner) = self.entities.get(stable_id).and_then(|entity| {
                rules
                    .is_ares_prerequisite_alternate(
                        entity.category().into(),
                        self.interner.resolve(entity.type_ref()),
                    )
                    .then_some(entity.owner())
            })
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        crate::sim::teams::leave_team(
            self.object_placement_scope.depth(),
            self.entities,
            self.call_follow_ups,
            self.session,
            &mut *self.teams,
            self.houses,
            self.triggers,
            stable_id,
            false,
        );
    }
}

impl EntityStore {
    /// The class destructors' tail after a Foot's expiry announcement, which
    /// the caller makes first: an infantry object (`infantry`) stops being
    /// Alive (`Infantry517E75` announces expiry while still Alive;
    /// `517F83` clears it only afterward, before delegated Foot517F89).
    /// HP/kill state survive.
    pub(crate) fn finish_foot_destructor_expiry(&mut self, stable_id: u64, infantry: bool) {
        if infantry {
            self.clear_object_alive(stable_id);
        }
    }

    /// Whether the Infantry (`Infantry517E33..517E6C`) or Aircraft
    /// (`Aircraft414110..414112`) destructor Limbos `stable_id` at this point:
    /// an infantry (`infantry`) or aircraft object, under GameState's low byte.
    /// Its caller makes that FootLimbo4DB260 ([`Simulation::techno_limbo_with_context`]).
    #[must_use = "true owes techno_limbo_with_context"]
    pub(crate) fn infantry_aircraft_destructor_limbo_due(
        &self,
        stable_id: u64,
        game_state: i32,
        infantry: bool,
    ) -> bool {
        let aircraft = self.get(stable_id).is_some_and(|entity| {
            entity.category() == crate::map::entities::EntityCategory::Aircraft
        });
        (infantry || aircraft) && (game_state as u8) != 0
    }
}
