//! The computer's Unit, Infantry and Aircraft choices: the type each of its
//! war factories, barracks and airfields makes next.
//!
//! Native owner: `HouseClass`. `+0x5650` (Unit), `+0x5654` (Infantry) and
//! `+0x5658` (Aircraft) hold a type's index in its class array, -1 for none
//! (constructor `0x004F5BC6..0x004F5BD2`). The choosers (`AI_Choose_Unit @
//! 0x004FEA60`; `0x004FEEE0` for infantry and `0x004FF210` for aircraft)
//! fill a choice that is -1; the house's
//! chooser dispatch calls them (`sim::ai_base_building`). A factory building
//! makes the choice (`Suggest_New_Object @ 0x004FBD80`,
//! `production::factory_ai`), whose exit clears it again
//! (`BuildingClass::Exit_Object`, `0x00443CCA`, `0x00444119`, `0x00444131`),
//! as does its abandon (`FactoryClass::AbandonProduction`,
//! `production::factory_lifecycle`).
//!
//! A chooser asks what the house's teams still need. Every team of the house
//! still taking members (a `Reinforce=` team until full, any other until it
//! reaches strength) adds its TaskForce less its members
//! (`TeamClass::Get_Needed_Types @ 0x006EF4D0`); each of the house's
//! objects of the class free to join (`FootClass::IsRecruitable @
//! 0x004DA230`) covers one need of its type. Among the types still needed
//! that `CanBuild` admits and the house can pay for, it draws once, always:
//! below `[General] FillEarliestTeamProbability=` percent it takes the type
//! of the earliest team, otherwise it draws again among the most needed
//! types. The Unit chooser first keeps the house's harvesters up (see
//! [`choose`]).
//!
//! Evidence: instruction reading of the three bodies and their helpers;
//! `tools/ai_team_oracle.py` executes the choosers with CanBuild, Cost_Of,
//! Available_Money, IsRecruitable and the draws hooked (the
//! `ai_unit_choice_tests` goldens).
//!
//! A team's `+0x79` (full) comes from `TeamClass::Recalc @ 0x006EA3E0` and
//! team creation, its `+0x77` (forced) from reinforcement creation
//! (`0x0065DD64`), all in the team scripts (`vera20k-sim-teams`).
//!
//! RESIDUAL: native tallies need in stack arrays of 100 entries: a class with
//! more than 100 types, or more than 100 candidate types, writes past them.
//! VERA sizes them by the class. Retail classes hold fewer than 100 types.

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::production::{CanBuild, can_build};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamMemberTypeIdentity;
use crate::sim::teams::TeamRoster;
use crate::sim::trigger_runtime::TriggerRuntime;
#[cfg(test)]
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::gated::DebugTools;
use crate::util::native_random::unit_draw_threshold;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

/// `0.01` (`[0x007E3808]`).
const PERCENT_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3F84_7AE1_47AE_147B);

/// One of the house's mobile production choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitChoiceKind {
    Unit,
    NavalUnit,
    Infantry,
    Aircraft,
}

impl UnitChoiceKind {
    /// The class array the choice indexes.
    pub const fn category(self) -> ObjectCategory {
        match self {
            Self::Unit | Self::NavalUnit => ObjectCategory::Vehicle,
            Self::Infantry => ObjectCategory::Infantry,
            Self::Aircraft => ObjectCategory::Aircraft,
        }
    }

    /// The choice a produced object of `category` fills; none for a building.
    /// `npatch` splits vehicles into land and naval choices
    /// ([`RuleSet::npatch`](crate::rules::ruleset::RuleSet::npatch)).
    pub(crate) const fn of(category: ObjectCategory, naval: bool, npatch: bool) -> Option<Self> {
        match category {
            ObjectCategory::Vehicle if npatch && naval => Some(Self::NavalUnit),
            ObjectCategory::Vehicle => Some(Self::Unit),
            ObjectCategory::Infantry => Some(Self::Infantry),
            ObjectCategory::Aircraft => Some(Self::Aircraft),
            ObjectCategory::Building => None,
        }
    }
}

/// `HouseClass+0x5650`, `+0x5654` and `+0x5658`: a type index in its class
/// array, -1 for none.
///
/// NPSE adds a second vehicle slot at `House+0x16130` (initialised to -1 at
/// `0xC31275`) for naval yards, so a shipyard and a war factory stop sharing
/// one choice: `Suggest_New_Object`'s hook (`0x4FBDAF -> 0xC2F130`) reads the
/// producer's `Naval=` (`Type+0xCCE`) and takes `+0x16130` for a naval
/// producer, `+0x5650` otherwise. An ordinary build keeps the vanilla single
/// slot and never reads the naval choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HouseAiUnitChoices {
    unit: i32,
    infantry: i32,
    aircraft: i32,
    /// `House+0x16130` (NPSE): the naval yard's vehicle choice, -1 for none.
    #[serde(default = "no_choice")]
    naval_unit: i32,
}

/// The constructor's `-1` for a choice slot, also the value a saved state
/// without the NPSE field loads as.
fn no_choice() -> i32 {
    -1
}

impl Default for HouseAiUnitChoices {
    fn default() -> Self {
        Self {
            unit: -1,
            infantry: -1,
            aircraft: -1,
            naval_unit: -1,
        }
    }
}

impl HouseAiUnitChoices {
    pub const fn get(&self, kind: UnitChoiceKind) -> i32 {
        match kind {
            UnitChoiceKind::Unit => self.unit,
            UnitChoiceKind::NavalUnit => self.naval_unit,
            UnitChoiceKind::Infantry => self.infantry,
            UnitChoiceKind::Aircraft => self.aircraft,
        }
    }

    fn slot_mut(&mut self, kind: UnitChoiceKind) -> &mut i32 {
        match kind {
            UnitChoiceKind::Unit => &mut self.unit,
            UnitChoiceKind::NavalUnit => &mut self.naval_unit,
            UnitChoiceKind::Infantry => &mut self.infantry,
            UnitChoiceKind::Aircraft => &mut self.aircraft,
        }
    }

    /// `AI_Manage_Build_Queue` 4FE09A..4FE0B5 clears the original three
    /// choices. NPSE 2.0 preserves an unconsumed naval choice here; held
    /// objects clear their own channel through AbandonProduction first.
    pub(crate) fn clear_all(&mut self) {
        self.unit = -1;
        self.infantry = -1;
        self.aircraft = -1;
    }

    /// An exit or abandon of `kind`'s object.
    pub(crate) fn clear(&mut self, kind: UnitChoiceKind) {
        *self.slot_mut(kind) = -1;
    }

    /// `AI_Manage_Build_Queue`'s harvester choice (`0x004FE113`).
    pub(crate) fn set(&mut self, kind: UnitChoiceKind, index: i32) {
        *self.slot_mut(kind) = index;
    }
}

/// All production channels of a house see the same roster and members
/// during one decision. Read their needs at most once, and only if a
/// channel actually asks. Each channel still tallies and draws in order.
pub(crate) struct TeamDemand<'a> {
    roster: &'a dyn TeamRoster,
    entities: &'a EntityStore,
    owner: InternedId,
    needed: std::cell::OnceCell<Vec<(i32, Vec<TeamMemberTypeIdentity>)>>,
}

impl<'a> TeamDemand<'a> {
    pub(crate) fn new(
        roster: &'a dyn TeamRoster,
        entities: &'a EntityStore,
        owner: InternedId,
    ) -> Self {
        Self {
            roster,
            entities,
            owner,
            needed: Default::default(),
        }
    }

    fn needs(&self) -> &[(i32, Vec<TeamMemberTypeIdentity>)] {
        self.needed
            .get_or_init(|| self.roster.needs_of_house(self.owner, self.entities))
    }
}

/// A commander can be saving for an expansion even with a yard of
/// its own. Only a replacement takes priority over the second miner.
fn yard_replacement<'a>(
    interner: &StringInterner,
    house: &'a crate::sim::house_state::HouseState,
    rules: &RuleSet,
) -> Option<&'a crate::sim::commander_state::Plan> {
    let plan = house.vera_commander()?.plan();
    if plan.reserve <= 0
        || !house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen)
    {
        return None;
    }
    // A queued MCV no longer appears in the list of new purchases.
    // A captured yard may be absent from the usual BuildConst list.
    let has_yard = house
        .tracking()
        .active_type_counts(EntityCategory::Structure)
        .any(|(id, count)| {
            count > 0
                && interner
                    .object_type_in_category(id, ObjectCategory::Building, rules)
                    .is_some_and(|building| building.construction_yard)
        });
    (!has_yard).then_some(plan)
}

/// The chooser of `kind` for house `owner`, when its choice is -1.
///
/// The Unit chooser (`0x004FEA7D..0x004FEBD7`) first looks for the first
/// `[General] HarvesterUnit=` type the house's country owns. With one, it
/// takes that harvester, and nothing else, while the house's IQ reaches
/// `[IQ] Harvester=`, no harvester of it has found no ore (`+0x242`), no
/// human controls it, it has fewer `ResourceGatherer=` objects (`+0x158`)
/// than `HarvestersPerRefinery=` times its `ResourceDestination=` objects
/// (`+0x15C`) — `AISlaveMinerNumber=` when no `[AI] BuildRefinery=` type is
/// buildable for it — and the harvester's TechLevel is within the house's
/// (unsigned). Without one, it takes the unit the first buildable refinery
/// undeploys into while it has fewer gatherers than `AISlaveMinerNumber=`.
/// Otherwise it asks the teams. Original RA2 counts differently
/// ([`ra2_harvester_decision`]).
pub(crate) fn choose(
    demand: &TeamDemand<'_>,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    kind: UnitChoiceKind,
) {
    let entities = demand.entities;
    let owner = demand.owner;
    let Some(house) = houses.get(&owner) else {
        return;
    };
    let player_rules = house.commander_uses_player_rules(session.rule_policy());
    let current = house.ai_unit_choices().get(kind);
    let available = |object: &crate::rules::object_type::ObjectType| {
        crate::sim::production::player_factory_for_new_order(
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
        .is_some()
    };
    let last_stand = house.commander_last_stand();
    // The shared Unit field is a suggestion. Once a player-rule factory
    // owns its paid order, the other production line can use the field.
    // Keep the recorded choice format and the stock/NPatch paths intact.
    let concurrent = if kind == UnitChoiceKind::Unit && !rules.npatch() && player_rules
        && !last_stand && house.plays_commander()
        && house.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen)
    {
        use crate::sim::production::{FactoryHolder, ProductionCategory};
        let commitment = |category| {
            let line = production.factories().factory(FactoryHolder::House(owner, category))?;
            let active = line.object()?;
            let pending = std::iter::once((active.type_id, Some(line.balance())))
                .chain(line.queue().iter().map(|entry| (entry.type_id, None)));
            let mut debt = 0i32;
            let mut counted_replacement = false;
            for (id, balance) in pending {
                let Some(ty) = interner.object_type(id, rules) else {
                    return Some(i32::MAX);
                };
                let mut cost = balance.unwrap_or_else(|| cost_of(interner, houses, owner, ty, rules));
                // Both purchase paths also deduct the plan reserve. Without a
                // yard that reserve covers the first active or queued MCV.
                if !counted_replacement
                    && ty.deploys_into.as_deref().and_then(|name| rules.object(name))
                        .is_some_and(|building| building.construction_yard)
                    && let Some(plan) = yard_replacement(interner, house, rules)
                {
                    cost = cost.saturating_sub(plan.reserve);
                    counted_replacement = true;
                }
                debt = debt.saturating_add(cost.max(0));
            }
            Some(debt)
        };
        idle_line(commitment(ProductionCategory::Vehicle), commitment(ProductionCategory::Ship))
    } else {
        None
    };
    let fits = |ty: &crate::rules::object_type::ObjectType| {
        concurrent.is_none_or(|(line, debt)| {
            let funds = crate::sim::credit_income::available_money(houses, owner);
            let reserve = house.vera_commander().map_or(0, |c| c.plan().reserve);
            ty.naval == (line == UnitChoiceKind::NavalUnit)
                && cost_of(interner, houses, owner, ty, rules) <= funds.saturating_sub(debt).saturating_sub(reserve)
        })
    };
    // A new prerequisite can change the scored shortlist between the
    // suggestion and the factory's next start. The active object is checked
    // separately below and is never cancelled here.
    let stale = |ty: &crate::rules::object_type::ObjectType| {
        if !player_rules || last_stand || ty.harvester || ty.resource_gatherer
            || !matches!(kind, UnitChoiceKind::Unit | UnitChoiceKind::NavalUnit)
            || !house.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen)
        {
            return false;
        }
        house.vera_commander().is_some_and(|commander| {
            let plan = commander.plan();
            let slot = usize::from(ty.naval);
            let (lead, near) = plan.spread_for_slot(slot);
            outranked(plan.choices_for_slot(slot), lead, near, current)
        })
    };
    // A waiting MCV can outlive the plan or the house's last miner.
    // Recheck idle orders without cancelling anything already in production.
    let reconsider = |ty: &crate::rules::object_type::ObjectType| {
        if kind == UnitChoiceKind::Unit
            && ty.deploys_into.as_deref()
                .and_then(|name| rules.object_in_category(ObjectCategory::Building, name))
                .is_some_and(|yard| yard.construction_yard)
            && house.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen)
        {
            return true;
        }
        if (ty.harvester || ty.resource_gatherer) && house.tracking().resource_gatherers() <= 0 {
            return false;
        }
        let Some(plan) = yard_replacement(interner, house, rules) else {
            return false;
        };
        let money = crate::sim::credit_income::available_money(houses, owner);
        cost_of(interner, houses, owner, ty, rules) > money.saturating_sub(plan.reserve)
    };
    if current != -1
        && ((!player_rules && !last_stand)
            || rules.type_array_at(kind.category(), current).is_some_and(|ty| {
                fits(ty) && (production.factories().view(owner, crate::sim::production::category_for_object(ty))
                    .is_some_and(|factory| factory.object.is_some())
                    || (!last_stand && available(ty) && !reconsider(ty) && !stale(ty)))
            }))
    {
        return;
    }
    let fill_earliest_percent =
        house.difficulty_value(&rules.general.fill_earliest_team_probability);
    let commander = house.plays_commander();
    // The normal miner quota runs before the commander's shortlist.
    // Do not interrupt a funded first wave for an extra miner. A running
    // order and the first two income vehicles always keep their turn.
    let finishing_raid = |miner| {
        if kind != UnitChoiceKind::Unit
            || !house.ai_rules(rules).vera_brain_tuning().is_some_and(|brain| brain.next_gen)
        { return false; }
        // Match harvester_choice. RA2 counts the selected miner type on
        // the map, even if the rules have no ResourceGatherer flag.
        let tracking = house.tracking();
        let workers = if rules.ra2() {
            rules.type_array_at(ObjectCategory::Vehicle, miner)
                .and_then(|ty| interner.get(&ty.id))
                .map_or(0, |id| tracking.active_count(EntityCategory::Unit, id))
        } else {
            tracking.resource_gatherers()
        };
        if workers < 2 { return false; }
        let Some(c) = house.vera_commander() else { return false; };
        let Some(p) = c.army.warp_plan.filter(|p| p.eta > 0 && p.net > 0) else { return false; };
        let plan = c.plan();
        let [index] = plan.unit.as_slice() else { return false; };
        let Some(ty) = rules.type_array_at(ObjectCategory::Vehicle, *index) else {return false;};
        plan.lead[0] == 1 && p.striker.is_some() && p.striker == interner.get(&ty.id)
            && crate::sim::credit_income::available_money(houses, owner)
                .saturating_sub(plan.reserve) >= cost_of(interner, houses, owner, ty, rules).saturating_add(5000)
            && fits(ty) && available(ty)
    };
    let choice = match (!last_stand && matches!(kind, UnitChoiceKind::Unit | UnitChoiceKind::NavalUnit))
        .then(|| harvester_choice(interner, type_tech_levels, session, &*houses, rules, owner))
        .flatten()
        .filter(|&index| {
            !player_rules
                || rules
                    .type_array_at(ObjectCategory::Vehicle, index)
                    .is_some_and(|ty| {
                        (!rules.npatch() || ty.naval == (kind == UnitChoiceKind::NavalUnit))
                            && fits(ty) && available(ty)
                    })
        })
        .filter(|&index| {
            !commander
                || (!finishing_raid(index) && !smart_macro_defers_harvester(
                    entities, interner, production, &*houses, rules, owner, index,
                ))
        }) {
        // NPSE 2.0 C339D0..C33A34 returns from the harvester branch even
        // for the other channel's type: no team fallback or chooser RNG.
        Some(index) => (!rules.npatch()
            || rules
                .type_array_at(ObjectCategory::Vehicle, index)
                .is_some_and(|ty| ty.naval == (kind == UnitChoiceKind::NavalUnit)))
        .then_some(index),
        // VERA improvement: VERA AI's commander chooses instead of the
        // teams (`sim::vera_commander`).
        None if commander => commander_choice(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            &mut *rng,
            &*houses,
            triggers,
            ext_modules,
            rules,
            owner,
            kind,
            None,
            concurrent,
        ),
        None => {
            let candidates = candidates(
                demand,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                &*houses,
                triggers,
                ext_modules,
                rules,
                kind,
            );
            pick(
                &candidates,
                fill_earliest_percent,
                rules.ares_form(),
                |low, high| rng.next_range_i32_inclusive(low, high),
            )
        }
    };
    if (choice.is_some() || current != -1)
        && let Some(house) = houses.get_mut(&owner)
    {
        house.ai_unit_choices_mut().set(kind, choice.unwrap_or(-1));
    }
}

/// After an actual order refusal, try the next payable type in the plan.
pub(crate) fn advance_refused_choice(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    kind: UnitChoiceKind,
) {
    let refused = houses[&owner].ai_unit_choices().get(kind);
    let next = commander_choice(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        rng,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        kind,
        Some(refused),
        None,
    );
    if let Some(house) = houses.get_mut(&owner) {
        house.ai_unit_choices_mut().set(kind, next.unwrap_or(-1));
    }
}

/// Map [`UnitChoiceKind`] to its slot index in [`crate::sim::commander_state::Plan`].
#[inline]
const fn unit_choice_slot(kind: UnitChoiceKind) -> usize {
    match kind {
        UnitChoiceKind::Unit => 0,
        UnitChoiceKind::NavalUnit => 1,
        UnitChoiceKind::Infantry => 2,
        UnitChoiceKind::Aircraft => 3,
    }
}

fn outranked(choices: &[i32], lead: usize, near: usize, current: i32) -> bool {
    !choices.is_empty() && !choices.iter().take(if lead > 0 { lead } else { near.max(1) })
        .any(|&index| index == current)
}

fn idle_line(land: Option<i32>, sea: Option<i32>) -> Option<(UnitChoiceKind, i32)> {
    match (land, sea) {
        (Some(cost), None) => Some((UnitChoiceKind::NavalUnit, cost)),
        (None, Some(cost)) => Some((UnitChoiceKind::Unit, cost)),
        _ => None,
    }
}

/// VERA improvement: the first type of VERA AI's commander's plan for
/// `kind` the house can build and pay for (`sim::vera_commander`); none
/// leaves the factory waiting. Of the plan's choices about equally good,
/// one at random it can pay for, drawn from the match's RNG. Where war
/// factory and naval yard share the Unit choice (no NPatch), the plan says
/// whether a ship goes first.
#[allow(
    clippy::too_many_arguments,
    reason = "the chooser's inputs, kept explicit"
)]
fn commander_choice(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    kind: UnitChoiceKind,
    after_refusal: Option<i32>,
    concurrent: Option<(UnitChoiceKind, i32)>,
) -> Option<i32> {
    let plan = houses.get(&owner)?.vera_commander()?.plan();
    let lists: [Option<UnitChoiceKind>; 2] = match kind {
        _ if concurrent.is_some() => [concurrent.map(|(line, _)| line), None],
        UnitChoiceKind::Unit if !rules.npatch() && plan.naval_first => {
            [Some(UnitChoiceKind::NavalUnit), Some(UnitChoiceKind::Unit)]
        }
        UnitChoiceKind::Unit if !rules.npatch() => {
            [Some(UnitChoiceKind::Unit), Some(UnitChoiceKind::NavalUnit)]
        }
        _ => [Some(kind), None],
    };
    // The factories leave the credits the base's next building needs, but
    // never for the construction yard a house without one rebuilds.
    let money = crate::sim::credit_income::available_money(houses, owner)
        .saturating_sub(concurrent.map_or(0, |(_, debt)| debt));
    let category = kind.category();
    let payable = |index: i32| {
        let reserve = if rules.type_array_at(category, index).is_some_and(|object| {
            object
                .deploys_into
                .as_deref()
                .and_then(|name| rules.object(name))
                .is_some_and(|building| building.construction_yard)
        }) {
            0
        } else {
            plan.reserve
        };
        rules.type_array_at(category, index).is_some_and(|object| {
            if let Some(house) = houses.get(&owner)
                && house.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen)
                && !crate::sim::commander_bridge::raider_room(
                    rules, house, entities, interner, production, object,
                )
            {
                return false;
            }
            crate::sim::commander_bridge::player_can_build(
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
            ) && cost_of(interner, houses, owner, object, rules) <= money.saturating_sub(reserve)
        })
    };
    if let Some(refused) = after_refusal {
        // Cycling through the current plan lets several vetoes make progress.
        // A later order or a new plan can still choose the refused type.
        let ranked = lists
            .into_iter()
            .flatten()
            .flat_map(|k| plan.choices_for_slot(unit_choice_slot(k)).iter().copied());
        let next = ranked
            .clone()
            .position(|index| index == refused)
            .map_or(0, |i| i + 1);
        return ranked
            .clone()
            .skip(next)
            .chain(ranked.take(next))
            .find(|&index| index != refused && payable(index));
    }
    for list_kind in lists.into_iter().flatten() {
        let slot = unit_choice_slot(list_kind);
        let list = plan.choices_for_slot(slot);
        let (lead, near) = plan.spread_for_slot(slot);
        if let Some(&index) = list.iter().take(lead).find(|&&index| payable(index)) {
            return Some(index);
        }
        let close: Vec<i32> = list
            .iter()
            .skip(lead)
            .take(near)
            .copied()
            .filter(|&index| payable(index))
            .collect();
        match close.len() {
            0 => {}
            1 => return Some(close[0]),
            count => {
                let at = rng.next_range_i32_inclusive(0, count as i32 - 1);
                return close.get(at as usize).copied();
            }
        }
        if let Some(&index) = list.iter().skip(lead + near).find(|&&index| payable(index)) {
            return Some(index);
        }
    }
    None
}

/// The Unit chooser's harvester branch (see [`choose`]): the vehicle index
/// it takes, or `None` to ask the teams.
fn harvester_choice(
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<i32> {
    let house = houses.get(&owner)?;
    let country_name = interner.resolve(house.house_type_id());
    let country_bit = rules.country_owner_mask(country_name);
    let unit_index = |id: &str| rules.type_array_index(ObjectCategory::Vehicle, id);
    if rules.ra2() {
        // A missing harvester reads through null natively (`0x004E9CF5`);
        // VERA asks the teams.
        let harvester =
            crate::sim::ai_buildable::first_owner_compatible_harvester(rules, country_bit)?;
        let active = |category, id: &str| {
            interner
                .get(id)
                .map_or(0, |id| house.tracking().active_count(category, id))
        };
        // `[AI] BuildRefinery=` items 0 and 1, read without the count
        // (residual: a shorter list adds 0 for each missing item).
        let refineries = rules
            .build_refinery_types
            .iter()
            .take(2)
            .fold(0_i32, |sum, id| {
                sum.wrapping_add(active(EntityCategory::Structure, id))
            });
        return ra2_harvester_decision(&Ra2HarvesterFacts {
            harvester: (unit_index(&harvester.id)?, type_tech_levels.get(harvester)),
            harvesters: active(EntityCategory::Unit, &harvester.id),
            refineries,
            harvesters_per_refinery: rules.ra2_harvesters_per_refinery,
            current_iq: house.current_iq(),
            iq_harvester: rules.general.iq_harvester,
            no_ore: house.harvester_no_ore(),
            human: house.is_controlled_by_human(session.rule_policy()),
            tech_level: house.tech_level(),
        });
    }
    let refinery = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        &rules.build_refinery_types,
        country_name,
        house.side_index(),
        session.game_options().super_weapons,
    );
    let harvester = crate::sim::ai_buildable::first_owner_compatible_harvester(rules, country_bit);
    harvester_decision(
        &HarvesterFacts {
            harvester: harvester.and_then(|harvester| {
                Some((unit_index(&harvester.id)?, type_tech_levels.get(harvester)))
            }),
            refinery: refinery
                .map(|refinery| refinery.undeploys_into.as_deref().and_then(unit_index)),
            gatherers: house.tracking().resource_gatherers(),
            destinations: house.tracking().resource_destinations(),
            harvesters_per_refinery: house.difficulty_value(&rules.general.harvesters_per_refinery),
            slave_miners: house.difficulty_value(&rules.ai_slave_miner_number),
            current_iq: house.current_iq(),
            iq_harvester: rules.general.iq_harvester,
            no_ore: house.harvester_no_ore(),
            human: house.is_controlled_by_human(session.rule_policy()),
            tech_level: house.tech_level(),
        },
        rules.ares_form(),
    )
}

/// VERA improvement (`SmartMacro=yes` only): avoids early harvester/refinery
/// cash deadlocks and protects combat vehicle production when the house
/// already has active gatherers.
///
/// Never defers when the house has zero gatherers (emergency economy recovery).
/// With `>= 1` gatherer:
/// - Defers while a refinery is actively building or chosen as the next
///   building (which already provides a free harvester and needs the cash)
///   unless credits cover both the refinery and the harvester.
/// - With `>= 2` gatherers: respects the commander's non-defense building
///   reserve (`Plan::reserve`), and prioritizes basic combat vehicle presence
///   (`combat_vehicles < gatherers`) before queuing extra harvesters unless
///   credits exceed twice the harvester's cost; with `ExpandEarly=` it does
///   not wait for combat vehicles.
fn smart_macro_defers_harvester(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    harvester_index: i32,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let Some(brain) = house
        .ai_rules(rules)
        .vera_brain_tuning()
        .filter(|brain| brain.smart_macro || brain.next_gen)
    else {
        return false;
    };
    let gatherers = house.tracking().resource_gatherers();
    if gatherers <= 0 {
        return false;
    }
    let Some(harvester_ty) = rules.type_array_at(ObjectCategory::Vehicle, harvester_index) else {
        return false;
    };
    let harvester_cost = cost_of(interner, houses, owner, harvester_ty, rules).max(0);
    let money = crate::sim::credit_income::available_money(houses, owner);
    let reserve = house
        .vera_commander()
        .map_or(0, |commander| commander.plan().reserve.max(0));

    // Yard recovery is independent of SmartMacro.
    if money < reserve.saturating_add(harvester_cost)
        && yard_replacement(interner, house, rules).is_some()
    {
        return true;
    }
    if !brain.smart_macro {
        return false;
    }
    // ExpandEarly harvesters do not wait for fighting vehicles.
    let waits_for_vehicles = !brain.early_expansion_enabled();

    // Check if a refinery is actively under construction (giving its remaining
    // balance owed) or chosen as the next building.
    let mut refinery_owed = 0i32;
    let mut refinery_pending = false;
    for (_, factory) in production.factories().holders_insertion_ordered() {
        if factory.owner() == owner
            && factory.category() == crate::sim::production::ProductionCategory::Building
            && factory
                .object()
                .and_then(|object| interner.object_type(object.type_id, rules))
                .is_some_and(|ty| crate::sim::commander_bridge::is_refinery(rules, ty))
        {
            refinery_pending = true;
            refinery_owed = refinery_owed.max(factory.balance().max(0));
        }
    }
    if !refinery_pending
        && let Some(chosen) = rules.building_type_at(house.ai_production().building_choice())
        && crate::sim::commander_bridge::is_refinery(rules, chosen)
    {
        refinery_pending = true;
        refinery_owed = cost_of(interner, houses, owner, chosen, rules).max(0);
    }
    if !refinery_pending
        && gatherers == 1
        && let Some(idx) = house
            .vera_commander()
            .and_then(|commander| commander.wanted_building())
        && !house.base_plan().nodes().iter().any(|node| {
            node.type_or_control == idx
                && node.retry_count >= crate::sim::commander_state::FAILED_SITES
        })
        && let Some(wanted) = rules.building_type_at(idx)
        && crate::sim::commander_bridge::is_refinery(rules, wanted)
    {
        refinery_pending = true;
        refinery_owed = cost_of(interner, houses, owner, wanted, rules).max(0);
    }
    if refinery_pending {
        let needed = refinery_owed.max(reserve).saturating_add(harvester_cost);
        if money < needed {
            return true;
        }
    }

    if gatherers >= 2 {
        // The early economy can skip the vehicle quota, but an extra miner
        // the house cannot pay for must not lock up the vehicle queue.
        if (reserve > 0 || !waits_for_vehicles) && money < reserve.saturating_add(harvester_cost) {
            return true;
        }
        if waits_for_vehicles && money < harvester_cost.saturating_mul(2) {
            let combat_vehicles = entities
                .owned_ids(owner, EntityCategory::Unit)
                .iter()
                .filter_map(|&id| entities.get_with_core(id))
                .filter(|&(entity, core)| {
                    core.is_alive()
                        && !core.status().in_limbo()
                        && interner
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|obj| {
                                !obj.harvester
                                    && !obj.resource_gatherer
                                    && !obj.naval
                                    && obj.deploys_into.is_none()
                                    && obj.weapon_list.iter().any(Option::is_some)
                            })
                })
                .take(gatherers as usize)
                .count();
            if combat_vehicles < gatherers as usize {
                return true;
            }
        }
    }
    false
}

/// What the Unit chooser's harvester branch reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HarvesterFacts {
    /// The first `[General] HarvesterUnit=` type the house's country owns:
    /// its vehicle index (`+0xDF8`) and TechLevel (`+0x634`).
    harvester: Option<(i32, i32)>,
    /// The first `[AI] BuildRefinery=` type buildable for the house
    /// (`HouseClass::FirstBuildableFromArray @ 0x005051E0`): the vehicle
    /// index of its `UndeploysInto=` (`+0x408`), if any.
    refinery: Option<Option<i32>>,
    /// `+0x158`, its `ResourceGatherer=` objects.
    gatherers: i32,
    /// `+0x15C`, its `ResourceDestination=` objects.
    destinations: i32,
    /// `[General] HarvestersPerRefinery=` of its difficulty.
    harvesters_per_refinery: i32,
    /// `[General] AISlaveMinerNumber=` of its difficulty.
    slave_miners: i32,
    /// `+0x24C`.
    current_iq: i32,
    /// `[IQ] Harvester=` (`Rules+0x1458`).
    iq_harvester: i32,
    /// `+0x242`.
    no_ore: bool,
    /// A human controls the house.
    human: bool,
    /// `+0x1D4`.
    tech_level: i32,
}

/// The harvester branch (`0x004FEA7D..0x004FEBD7`) on `facts`. With a
/// harvester: the limit is `HarvestersPerRefinery * destinations`
/// (wrapping `IMUL`), or `AISlaveMinerNumber` when no refinery is
/// buildable; the harvester is taken while the IQ reaches `[IQ]
/// Harvester=`, no harvester found no ore, no human controls the house, its
/// gatherers are below the limit and the harvester's TechLevel is within the
/// house's (unsigned). Without one: the refinery's `UndeploysInto=` while
/// the gatherers are below `AISlaveMinerNumber`. `ares`: the game's Rules
/// were read the Ares way (`RuleSet::ares_form`).
fn harvester_decision(facts: &HarvesterFacts, ares: bool) -> Option<i32> {
    let Some((harvester, harvester_tech)) = facts.harvester else {
        return (facts.gatherers < facts.slave_miners)
            .then_some(facts.refinery)
            .flatten()
            .flatten();
    };
    let limit = if facts.refinery.is_some() {
        facts
            .harvesters_per_refinery
            .wrapping_mul(facts.destinations)
    } else {
        facts.slave_miners
    };
    let admitted = facts.current_iq >= facts.iq_harvester
        && !facts.no_ore
        && !facts.human
        && facts.gatherers < limit
        && tech_admits(harvester_tech, facts.tech_level, ares);
    admitted.then_some(harvester)
}

/// What original RA2's harvester branch reads (game.exe `0x004E9C90`,
/// `0x004E9CAD..0x004E9E75`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ra2HarvesterFacts {
    /// The first `[General] HarvesterUnit=` type the house's country owns:
    /// its vehicle index (`+0xB90`) and TechLevel (`+0x55C`).
    harvester: (i32, i32),
    /// The house's on-map harvesters of that type (`+0x5470`).
    harvesters: i32,
    /// Its on-map buildings of the first two `[AI] BuildRefinery=` types
    /// (`+0x5460`), summed.
    refineries: i32,
    /// `[General] HarvestersPerRefinery=` (`Rules+0x1414`).
    harvesters_per_refinery: i32,
    /// `+0x194`.
    current_iq: i32,
    /// `[IQ] Harvester=` (`Rules+0x10C0`).
    iq_harvester: i32,
    /// `+0x189`.
    no_ore: bool,
    /// A human controls the house (`+0x134`, `+0x135` in a campaign).
    human: bool,
    /// `+0x11C`.
    tech_level: i32,
}

/// Original RA2's harvester branch (game.exe `0x004E9C90`,
/// `0x004E9CAD..0x004E9E75`): the harvester while the IQ reaches `[IQ]
/// Harvester=`, no harvester found no ore, no human controls the house, it
/// has fewer of that harvester on the map than `HarvestersPerRefinery=`
/// times its refineries (signed `IMUL`, wrapping) and the harvester's
/// TechLevel is within the house's (unsigned). No buildable-refinery test
/// and no `AISlaveMinerNumber=` limit, unlike gamemd's
/// ([`harvester_decision`]).
fn ra2_harvester_decision(facts: &Ra2HarvesterFacts) -> Option<i32> {
    let (harvester, harvester_tech) = facts.harvester;
    let admitted = facts.current_iq >= facts.iq_harvester
        && !facts.no_ore
        && !facts.human
        && facts.harvesters < facts.harvesters_per_refinery.wrapping_mul(facts.refineries)
        && (harvester_tech as u32) <= (facts.tech_level as u32);
    admitted.then_some(harvester)
}

/// The harvester's TechLevel against the house's: unsigned in gamemd's
/// harvester branch (`0x004FEA7D..0x004FEBD7`), signed in Ares 3.0
/// HouseClass_AI_UnitProduction 10023410 (hook `0x004FEA60`).
fn tech_admits(harvester_tech: i32, house_tech: i32, ares: bool) -> bool {
    if ares {
        harvester_tech <= house_tech
    } else {
        (harvester_tech as u32) <= (house_tech as u32)
    }
}

/// A type the house's teams need and the house may buy now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Candidate {
    /// The type's index in its class array.
    index: i32,
    /// Its outstanding need.
    need: i32,
    /// The creation frame (`TeamClass+0x50`) of the earliest team needing it.
    earliest: i32,
}

/// The house's candidates of `kind`'s class ([`tally`] over its teams and
/// objects).
fn candidates(
    demand: &TeamDemand<'_>,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    kind: UnitChoiceKind,
) -> Vec<Candidate> {
    let entity_store = demand.entities;
    let owner = demand.owner;
    let team_script_vm = demand.roster;
    let category = kind.category();
    let type_count = rules.type_array_ids(category).len();
    let type_index = |id: InternedId| {
        interner
            .type_array_index(id, category, rules)
            // NPSE 2.0 C33B30 filters needed vehicle types before their
            // recruitment, CanBuild, cost and random-choice consumers.
            .filter(|&index| {
                !rules.npatch()
                    || category != ObjectCategory::Vehicle
                    || rules
                        .type_array_at(category, index)
                        .is_some_and(|ty| ty.naval == (kind == UnitChoiceKind::NavalUnit))
            })
            .and_then(|index| usize::try_from(index).ok())
            .filter(|&index| index < type_count)
    };
    let teams: Vec<(i32, Vec<usize>)> = demand
        .needs()
        .iter()
        .filter_map(|(created_frame, needed)| {
            let needed: Vec<_> = needed
                .iter()
                .filter(|member_type| member_type.category == category)
                .filter_map(|member_type| type_index(member_type.id))
                .collect();
            (!needed.is_empty()).then_some((*created_frame, needed))
        })
        .collect();
    // With no need tallied, the tally asks IsRecruitable of no object and
    // CanBuild and Cost_Of of no type, and keeps no candidate whatever the
    // objects are, so VERA skips their walk. The pick still draws.
    if teams.is_empty() {
        return Vec::new();
    }
    let class = EntityCategory::from(category);
    // One list per class index, in INI order. Building it here keeps the
    // per-object walk allocation-free on a frame that may visit thousands of
    // objects.
    let considered_by_index: Vec<Option<Vec<usize>>> = {
        let type_ids = rules.type_array_ids(category);
        (0..type_count)
            .map(|index| {
                let actual = TeamMemberTypeIdentity {
                    category,
                    id: interner.get(type_ids.get(index)?)?,
                };
                let mut considered = Vec::new();
                for target in team_script_vm.definitions().considered_as(actual) {
                    let Some(alt) = type_index(target.id) else {
                        continue;
                    };
                    if alt != index && !considered.contains(&alt) {
                        considered.push(alt);
                    }
                }
                (!considered.is_empty()).then_some(considered)
            })
            .collect()
    };
    // IsRecruitable refuses other houses' objects, so only `owner`'s are
    // tallied, in the same order.
    let entities = entity_store;
    let objects = entities
        .owned_ids(owner, class)
        .iter()
        .filter_map(|&id| entities.get_with_hot(id))
        .filter_map(|(entity, hot)| {
            let index = type_index(entity.type_ref())?;
            let considered = considered_by_index
                .get(index)
                .and_then(Option::as_deref)
                .unwrap_or(&[]);
            Some((index, considered, (entity, hot)))
        });
    let money = crate::sim::credit_income::available_money(houses, owner);
    let class_type = |index: usize| rules.type_array_at(category, index as i32);
    tally(
        type_count,
        teams,
        objects,
        |(entity, hot)| {
            is_recruitable(
                team_script_vm,
                rules,
                entity,
                hot.status(),
                hot.mission(),
                owner,
            )
        },
        money,
        |index| {
            class_type(index).map_or(CanBuild::No, |obj| {
                can_build(
                    entity_store,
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
                    obj,
                    false,
                    false,
                )
            })
        },
        |index| {
            class_type(index).map_or(i32::MAX, |obj| cost_of(interner, houses, owner, obj, rules))
        },
    )
}

/// The tally and the candidate pass (`0x004FEBDC..0x004FEE3D`) over a class
/// of `type_count` types: each team, as its creation frame and the class
/// indexes of the types it still needs (`Get_Needed_Types`, in order), adds
/// to their need and lowers their earliest frame; each object, as its class
/// index, of a type still needed covers one need of it when `recruitable`
/// (`IsRecruitable`, asked only then: `0x004FED39..0x004FED4B`); then each
/// type in
/// index order with need left is asked `can_build` (`HouseClass::CanBuild`
/// with neither flag) and, unless it answers No, `cost_of` (`Cost_Of`): at
/// most `money` (`Available_Money`, signed), it is a candidate.
/// Phobos `TeamMember.ConsideredAs=` gives each object its own index first
/// and then the listed indexes; the first still needed is the one it covers.
fn tally<'a, T>(
    type_count: usize,
    teams: impl IntoIterator<Item = (i32, Vec<usize>)>,
    objects: impl IntoIterator<Item = (usize, &'a [usize], T)>,
    mut recruitable: impl FnMut(T) -> bool,
    money: i32,
    mut can_build: impl FnMut(usize) -> CanBuild,
    mut cost_of: impl FnMut(usize) -> i32,
) -> Vec<Candidate> {
    let mut need = vec![0i32; type_count];
    let mut earliest = vec![i32::MAX; type_count];
    for (created, needed) in teams {
        for index in needed {
            need[index] = need[index].wrapping_add(1);
            earliest[index] = earliest[index].min(created);
        }
    }
    for (index, considered, object) in objects {
        // Phobos `TeamMember.ConsideredAs=`: the object's own type is tried
        // first; only when it has no need left are the listed types tried in
        // INI order, and the first still-needed one is covered.
        let target = if need[index] > 0 {
            Some(index)
        } else {
            considered.iter().copied().find(|&alt| need[alt] > 0)
        };
        if let Some(target) = target
            && recruitable(object)
        {
            need[target] -= 1;
        }
    }
    (0..type_count)
        .filter(|&index| {
            need[index] > 0 && can_build(index) != CanBuild::No && cost_of(index) <= money
        })
        .map(|index| Candidate {
            index: index as i32,
            need: need[index],
            earliest: earliest[index],
        })
        .collect()
}

/// `FootClass::IsRecruitable @ 0x004DA230` for house `owner`: owned by it
/// (`+0x21C`), out of limbo (`+0x81`), in no team
/// (`+0x5D4`), on a mission (`Get_Mission`) MissionControl lets recruit
/// (`0x005B36E0`: none, -1, is recruitable), and its first scenario
/// recruit byte (`+0x421`) set.
/// Native has no Health gate: retained Infantry corpses still cover needs.
/// `is_active` only excludes VERA's records awaiting native-equivalent removal.
fn is_recruitable(
    teams: &dyn TeamRoster,
    rules: &RuleSet,
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    mission: crate::sim::mission::MissionCom,
    owner: InternedId,
) -> bool {
    entity.owner() == owner
        && status.is_active()
        && !status.in_limbo()
        && teams.team_of(entity.stable_id()).is_none()
        && crate::sim::mission::control::mission_recruitable(rules, mission.effective())
        && entity.seldom.base_defense_response.recruitable_a()
}

/// The choice among `candidates` (`0x004FED6E..0x004FEECB`), with `draw` as
/// `RandomRanged` on the Scenario RNG.
///
/// A candidate whose need exceeds every earlier one's restarts the list; a
/// later one of lower need still joins it. The earliest team's type is the
/// first candidate of the lowest creation frame. The first draw,
/// `RandomRanged(0, 0x7FFFFFFE)`, always happens; when it passes the unit gate
/// against the chopped `fill% * 0.01` (`0x004FEE63..0x004FEE89`: FCOMPP,
/// `TEST AH,0x41`), the earliest team's type is taken (none without
/// candidates) with no second draw; otherwise a non-empty list takes
/// `list[RandomRanged(0, len - 1)]`. `ares`: the game's Rules were read the
/// Ares way (`RuleSet::ares_form`), which replaces the first draw (below).
fn pick(
    candidates: &[Candidate],
    fill_earliest_percent: i32,
    ares: bool,
    mut draw: impl FnMut(i32, i32) -> i32,
) -> Option<i32> {
    type X = X87Chop53;
    let mut most_needed: Vec<i32> = Vec::new();
    let mut best_need = -1;
    let mut earliest: Option<Candidate> = None;
    for &candidate in candidates {
        if best_need == -1 || best_need < candidate.need {
            best_need = candidate.need;
            most_needed.clear();
        }
        most_needed.push(candidate.index);
        if earliest.is_none_or(|first| candidate.earliest < first.earliest) {
            earliest = Some(candidate);
        }
    }
    // Ares 3.0 HouseExt::GetTypeToProduce 100216A0 (the "100 unit bug"
    // replacement behind hooks 0x004FEA60 10023410, 0x004FEEE0 100233B0 and
    // 0x004FF210 10023350) draws `RandomRanged(0, 99)` and takes the
    // earliest team's type below `FillEarliestTeamProbability`.
    let earliest_wins = if ares {
        draw(0, 99) < fill_earliest_percent
    } else {
        let roll = draw(0, 0x7FFF_FFFE) as u32;
        let fill = X::store_f64(X::mul(
            X::load_i32(fill_earliest_percent),
            X::load_f64(PERCENT_SCALE).expect("0.01 is finite"),
        ))
        .expect("a percent of 0.01 is a finite double");
        roll < unit_draw_threshold(f64::from_bits(fill.bits()))
    };
    if earliest_wins {
        return earliest.map(|candidate| candidate.index);
    }
    if most_needed.is_empty() {
        return None;
    }
    let slot = draw(0, most_needed.len() as i32 - 1);
    most_needed.get(usize::try_from(slot).ok()?).copied()
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_unit_choice_tests.rs"]
mod tests;
