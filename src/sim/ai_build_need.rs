//! A computer house's economic recovery: the strategy tick's build need
//! (`HouseClass::AI_Check_Build_Need @ 0x004FD9A0`, with `AI_Can_Make_Money
//! @ 0x004F6540`) and the rebuild it asks for (`HouseClass::
//! AI_Manage_Build_Queue @ 0x004FDD10`).
//!
//! Native owner: `HouseClass`. In a nonzero game mode the strategy tick
//! (`sim::house_strategy`) asks for the need before it acts (urgency slot 1,
//! `0x004FD86C`) and runs Manage_Build_Queue for it after the missing
//! factory's sell-off (`0x004FD8E8`); neither has another caller.
//!
//! A house that can no longer make money ([`can_make_money`]) and cannot pay
//! for its next refinery, war factory or harvester ([`check_build_need`])
//! picks one to rebuild, sells buildings from the end of its base plan until
//! its balance and the refunds to come exceed the price, abandons all its
//! production and chooses again: the harvester (production mode 2), or the
//! building at its first open plan node (mode 1, through
//! `AI_Choose_Building`). A house that sells down to its first node, or
//! cannot pay even then, sends everything to hunt ([`manage_build_queue`]).
//!
//! VERA: a computer that plays for a player who may come back
//! ([`HouseState::player_may_return`]) sells nothing of their base for it
//! ([`rebuild_for_player`]).
//!
//! Draws: none of their own; `AI_Choose_Building` draws as ported, and
//! All_To_Hunt's damage through ReceiveDamage. Timers: each sale starts the
//! Selling mission (`production::sell_back`), and the deleted factories'
//! step timers go with them. Detaches: each abandoned object's destruction
//! (`production::abandon_house_factories`) and a sold wall's cell (the sweep
//! after `begin_wall_sale`).
//!
//! Original RA2 (game.exe, [`rules.ra2()`](RuleSet::ra2)) asks its own
//! bodies ([`ra2_can_make_money`], [`ra2_check_build_need`], the rebuild of
//! [`ra2_rebuild`]): they read
//! `[AI] BuildRefinery=`'s, `BuildWeapons=`'s and `[General]
//! HarvesterUnit=`'s first two entries by index ([`Ra2Economy`]) and count
//! them on the map, where gamemd counts resource destinations, gatherers and
//! war factories.
//!
//! Evidence: instruction reading of the three bodies and the callees named
//! on each function.
//!
//! RESIDUALS:
//! - Native null dereferences VERA defines; no retail country reaches them.
//!   Can_Make_Money reads its country's first `[General] BaseUnit=`
//!   (`0x004F65BF`), its first buildable `[AI] BuildWeapons=`
//!   (`0x004F671D`) and, without a harvester, its first buildable
//!   `BuildRefinery=` (`0x004F6794`) unchecked: VERA counts no base unit and
//!   answers that a house missing either building cannot make money.
//!   Manage_Build_Queue reads the war factory it would rebuild unchecked
//!   (`0x004FDE63`): VERA rebuilds nothing. Yuri's country has no harvester
//!   (`HarvesterUnit=HARV,CMIN`) and a refinery (YAREFN), so its houses
//!   take the arms without a harvester.
//! - Check_Build_Need reads `BuildRefinery=`'s second entry unchecked
//!   (`0x004FDA8F`); VERA matches no entry past the list. Retail lists three.
//! - The sale's upgrade arm (`0x004FDEDE..0x004FDF27`) is dormant: no retail
//!   type sets `PowersUpBuilding=`, and VERA keeps no upgrade.
//! - Dormant in retail data, where every country can build a refinery:
//!   Can_Make_Money's arms without one, Manage_Build_Queue's harvester for a
//!   house with a war factory and no buildable refinery, and its war factory
//!   rebuild with the later nodes' dedupe (`0x004FDE51`,
//!   `0x004FE136..0x004FE2BD`).
//! - RA2 dereferences a missing second list entry, a missing ownable
//!   harvester (`0x004E2862`) and an empty `BuildWeapons=`
//!   (`0x004E2977`); VERA counts no missing entry and finds no price for it.
//!   Every retail RA2 list has two entries and each country a harvester.
//! - Manage_Build_Queue's exit for a plan vector of capacity (`+0x570C`)
//!   below 2 (`0x004FE14D`, `0x004FE2D5`) is not ported, as VERA keeps no
//!   capacity: nodes join through the vector's Add, which grows it by 10
//!   (`0x0042E709`), so a plan the sale walked has room for 10.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_building::{
    building_needs_power_splice, choose_building_with_alliances, node_building, node_satisfied,
};
use crate::sim::ai_buildable::{
    first_buildable_from_array, first_owner_compatible, first_owner_compatible_harvester,
};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::base_plan::{BasePlanNode, unpack_base_plan_cell};
use crate::sim::combat::TargetKind;
use crate::sim::credit_income::available_money;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::miner::no_ore_rescan::takes_no_ore_fixes;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::power_system::PowerState;
use crate::sim::production::ProductionState;
use crate::sim::production::{
    FactoryHolder, SellOrder, abandon_factories, can_sell_building, owns_prerequisites,
    player_factory_for_new_order, sell_back, techno_refund,
};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::begin_wall_sale;
use crate::sim::world::cost_of;
use crate::sim::world::{FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Observation only: the [`manage_build_queue`] calls on this thread
    /// while a test holds `Some`.
    pub static MANAGE_CALLS: std::cell::Cell<Option<u32>> =
        const { std::cell::Cell::new(None) };
}

/// The economy types of a house's country: its first buildable `[AI]
/// BuildRefinery=` and `BuildWeapons=` types (`HouseClass::
/// FirstBuildableFromArray @ 0x005051E0`) and its first `[General]
/// HarvesterUnit=` (the `Owner=` scan each body inlines).
pub struct EconomyTypes<'r> {
    pub refinery: Option<&'r ObjectType>,
    pub war_factory: Option<&'r ObjectType>,
    pub harvester: Option<&'r ObjectType>,
}

impl<'r> EconomyTypes<'r> {
    pub fn of(
        interner: &StringInterner,
        session: &ScenarioSession,
        rules: &'r RuleSet,
        house: &HouseState,
    ) -> Self {
        let country = interner.resolve(house.house_type_id());
        let super_weapons = session.game_options().super_weapons;
        Self {
            refinery: first_buildable_from_array(
                rules,
                &rules.build_refinery_types,
                country,
                house.side_index(),
                super_weapons,
            ),
            war_factory: first_buildable_from_array(
                rules,
                &rules.build_weapons_types,
                country,
                house.side_index(),
                super_weapons,
            ),
            harvester: first_owner_compatible_harvester(rules, rules.country_owner_mask(country)),
        }
    }
}

/// Original RA2's economy types: `[AI] BuildRefinery=`'s (`Rules+0x800`),
/// `BuildWeapons=`'s (`Rules+0x854`) and `[General] HarvesterUnit=`'s
/// (`Rules+0x9EC`) first two entries, which game.exe reads by index.
struct Ra2Economy<'r> {
    refineries: [Option<&'r ObjectType>; 2],
    war_factories: [Option<&'r ObjectType>; 2],
    harvesters: [Option<&'r ObjectType>; 2],
}

impl<'r> Ra2Economy<'r> {
    fn of(rules: &'r RuleSet) -> Self {
        let pair = |ids: &[String], category| {
            [0, 1].map(|index| {
                ids.get(index)
                    .and_then(|id| rules.object_in_category(category, id))
            })
        };
        Self {
            refineries: pair(&rules.build_refinery_types, ObjectCategory::Building),
            war_factories: pair(&rules.build_weapons_types, ObjectCategory::Building),
            harvesters: pair(&rules.harvester_unit_types, ObjectCategory::Vehicle),
        }
    }

    /// Whether `house` has one of `types` on the map (`CounterClass::
    /// GetItemCount @ 0x00491D10` of the building counts `+0x5460` or the
    /// unit counts `+0x5470`, signed above zero).
    fn any_on_map(
        interner: &StringInterner,
        house: &HouseState,
        category: EntityCategory,
        types: &[Option<&ObjectType>],
    ) -> bool {
        types
            .iter()
            .flatten()
            .filter_map(|object| interner.get(&object.id))
            .any(|id| house.tracking().active_count(category, id) > 0)
    }

    fn has_refinery(&self, interner: &StringInterner, house: &HouseState) -> bool {
        Self::any_on_map(interner, house, EntityCategory::Structure, &self.refineries)
    }
}

/// `AI_Can_Make_Money @ 0x004E27E0` of original RA2 (game.exe): whether house
/// `owner` still earns, or can buy its way back, by its money
/// (`Available_Money`, IHouse vt+0x18) against the prices (`Cost_Of`) of its
/// first buildable `BuildRefinery=` type (`0x004EF600`), its first
/// ownable harvester, and `BuildWeapons=`'s first type:
/// - with neither of [`Ra2Economy`]'s refineries on the map: more than the
///   refinery's price (`0x004E29B0`);
/// - else with one of its harvesters: always;
/// - else the harvester's price with any `BuildWeapons=` type on the map,
///   the war factory's and the harvester's (a dword ADD, `0x004E2996`), or
///   the refinery's.
fn ra2_can_make_money(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let economy = Ra2Economy::of(rules);
    let money = available_money(houses, owner);
    let price = |object: &ObjectType| cost_of(interner, houses, owner, object, rules);
    let country = interner.resolve(house.house_type_id());
    let refinery = first_buildable_from_array(
        rules,
        &rules.build_refinery_types,
        country,
        house.side_index(),
        session.game_options().super_weapons,
    )
    .map(price);
    if !economy.has_refinery(interner, house) {
        return refinery.is_some_and(|refinery| money > refinery);
    }
    if Ra2Economy::any_on_map(interner, house, EntityCategory::Unit, &economy.harvesters) {
        return true;
    }
    let harvester =
        first_owner_compatible_harvester(rules, rules.country_owner_mask(country)).map(price);
    let war_factory_on_map = rules
        .build_weapons_types
        .iter()
        .filter_map(|id| interner.get(id))
        .any(|id| house.tracking().active_count(EntityCategory::Structure, id) > 0);
    let war_factory = economy.war_factories[0].map(price);
    (war_factory_on_map && harvester.is_some_and(|harvester| money >= harvester))
        || war_factory
            .zip(harvester)
            .is_some_and(|(war_factory, harvester)| money >= war_factory.wrapping_add(harvester))
        || refinery.is_some_and(|refinery| money >= refinery)
}

/// `HouseClass::AI_Can_Make_Money @ 0x004F6540`: whether house `owner`
/// still earns, or can buy its way back. It does with a resource destination
/// (`+0x15C`) and a gatherer (`+0x158`) on the map. Otherwise its money
/// (`Available_Money`, IHouse vt+0x18) meets the prices (`Cost_Of`) of its
/// [`EconomyTypes`] (a missing harvester costs `0x7FFFFFFF`), and a base is a
/// Construction Yard (`+0x60`) or its country's first `[General] BaseUnit=`
/// on the map (`+0x5564`):
/// - no buildable refinery, a harvester: a gatherer; a war factory
///   (`+0x160`) and the harvester's price; or a base and the war factory's
///   and the harvester's;
/// - a buildable refinery, no harvester: a gatherer, or a base and the
///   refinery's price;
/// - both, with a destination: a war factory and the harvester's price, or a
///   base and the war factory's and the harvester's, or the refinery's;
/// - both, without one: a base and more than the refinery's price.
pub fn can_make_money(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let tracking = house.tracking();
    let destinations = tracking.resource_destinations() > 0;
    let gatherers = tracking.resource_gatherers() > 0;
    let war_factories = tracking.war_factories() > 0;
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    let base = !house.build_const_order().is_empty()
        || first_owner_compatible(
            rules,
            &rules.general.base_unit_types,
            ObjectCategory::Vehicle,
            country_bit,
        )
        .and_then(|unit| interner.get(&unit.id))
        .is_some_and(|unit| tracking.active_count(EntityCategory::Unit, unit) != 0);
    if destinations && gatherers {
        return true;
    }
    let money = available_money(houses, owner);
    let types = EconomyTypes::of(interner, session, rules, house);
    let price = |object: &ObjectType| cost_of(interner, houses, owner, object, rules);
    let harvester = types.harvester.map_or(i32::MAX, price);
    let Some(war_factory) = types.war_factory.map(price) else {
        return false;
    };
    let war_factory_and_harvester = war_factory.wrapping_add(harvester);
    match (types.refinery.map(price), types.harvester.is_some()) {
        (None, true) => {
            gatherers
                || (war_factories && money >= harvester)
                || (base && money >= war_factory_and_harvester)
        }
        (None, false) => false,
        (Some(refinery), false) => gatherers || (base && money >= refinery),
        (Some(refinery), true) if destinations => {
            (war_factories && money >= harvester)
                || (base && (money >= war_factory_and_harvester || money >= refinery))
        }
        (Some(refinery), true) => base && money > refinery,
    }
}

/// `HouseClass::AI_Check_Build_Need @ 0x004FD9A0`: whether house `owner`, no
/// human's and unable to make money ([`can_make_money`]), must rebuild
/// ([`manage_build_queue`]). Its money (`Available_Money`) decides:
/// - With a resource destination: not while one of the first `+0x78`
///   buildings of BuildingClass::Array, whoever owns them, is a
///   `BuildRefinery=` first or second type on Construction
///   ([`refinery_under_construction`]); always without a harvester type;
///   while the Unit choice (`+0x5650`) is another type, when the harvester's
///   price exceeds it; otherwise when the Balance still owed by the house's
///   first factory holding a `ResourceGatherer=` Unit does
///   ([`balance_owed`]), or without one.
/// - Without one: for its first buildable refinery, else war factory (always
///   without both): when that is the building choice (`+0x564C`), as for the
///   harvester with the factory holding that building; otherwise when its
///   price exceeds the money.
pub fn check_build_need(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    // VERA: a base its player may come back to watches its money for as long
    // as it has no income ([`rebuild_for_player`]).
    if house.player_may_return() {
        return !has_income(interner, rules, house);
    }
    if rules.ra2() {
        return ra2_check_build_need(
            entities, interner, production, session, houses, rules, owner,
        );
    }
    if house.is_controlled_by_human(session.rule_policy())
        || can_make_money(interner, session, houses, rules, owner)
    {
        return false;
    }
    let money = available_money(houses, owner);
    let types = EconomyTypes::of(interner, session, rules, house);
    if house.tracking().resource_destinations() > 0 {
        if refinery_under_construction(entities, interner, rules, house, owner) {
            return false;
        }
        let Some(harvester) = types.harvester else {
            return true;
        };
        let chosen = rules.type_array_index(ObjectCategory::Vehicle, &harvester.id)
            == Some(house.ai_unit_choices().get(UnitChoiceKind::Unit));
        if !chosen {
            return money < cost_of(interner, houses, owner, harvester, rules);
        }
        return balance_owed(interner, production, rules, owner, |object| {
            object.category == ObjectCategory::Vehicle && object.resource_gatherer
        })
        .is_none_or(|owed| money < owed);
    }
    let Some(building) = types.refinery.or(types.war_factory) else {
        return true;
    };
    if house.ai_production().building_choice() == building.base_plan_type_index {
        return balance_owed(interner, production, rules, owner, |object| {
            object.category == ObjectCategory::Building && object.id == building.id
        })
        .is_none_or(|owed| money < owed);
    }
    money < cost_of(interner, houses, owner, building, rules)
}

/// VERA: whether a base has a refinery and a miner for it.
fn has_income(interner: &StringInterner, rules: &RuleSet, house: &HouseState) -> bool {
    if rules.ra2() {
        let economy = Ra2Economy::of(rules);
        return economy.has_refinery(interner, house)
            && Ra2Economy::any_on_map(interner, house, EntityCategory::Unit, &economy.harvesters);
    }
    let tracking = house.tracking();
    tracking.resource_destinations() > 0 && tracking.resource_gatherers() > 0
}

/// `AI_Check_Build_Need @ 0x004E8D80` of original RA2 (game.exe): whether
/// house `owner`, no human's and unable to make money
/// ([`ra2_can_make_money`]), must rebuild. Its money (`Available_Money`)
/// decides, against [`Ra2Economy`]'s pairs:
/// - With one of its refineries on the map: not while one of the house's
///   buildings of either refinery type is on Construction (the whole
///   BuildingClass::Array, `0x004E8E15..0x004E8E5F`); while the Unit choice
///   (`+0x5540`) is neither harvester, when both harvesters' prices exceed
///   it; otherwise when the Balance (`Factory+0x5C`) still owed by the
///   house's first factory holding either harvester does, or without one.
/// - Without one: the same for the refineries, the building choice
///   (`+0x553C`) and the factory holding either refinery.
fn ra2_check_build_need(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.is_controlled_by_human(session.rule_policy())
        || ra2_can_make_money(interner, session, houses, rules, owner)
    {
        return false;
    }
    let money = available_money(houses, owner);
    let economy = Ra2Economy::of(rules);
    let ids = |types: &[Option<&ObjectType>; 2]| {
        types.map(|object| object.and_then(|object| interner.get(&object.id)))
    };
    // Neither price met (`0x004E8E87..0x004E8EC5`, `0x004E8FB9..0x004E8FF7`).
    let short_of_both = |types: &[Option<&ObjectType>; 2]| {
        types.iter().all(|object| {
            object.is_none_or(|object| money < cost_of(interner, houses, owner, object, rules))
        })
    };
    let refineries = ids(&economy.refineries);
    if economy.has_refinery(interner, house) {
        let construction = MissionId::from_known(MissionType::Construction);
        if entities
            .owned_ids(owner, EntityCategory::Structure)
            .iter()
            .any(|&id| {
                entities.get_with_hot(id).is_some_and(|(building, hot)| {
                    hot.mission().current() == construction
                        && refineries.contains(&Some(building.type_ref()))
                })
            })
        {
            return false;
        }
        let choice = house.ai_unit_choices().get(UnitChoiceKind::Unit);
        let chosen = economy.harvesters.iter().flatten().any(|harvester| {
            rules.type_array_index(ObjectCategory::Vehicle, &harvester.id) == Some(choice)
        });
        if !chosen {
            return short_of_both(&economy.harvesters);
        }
        let harvesters = ids(&economy.harvesters);
        return balance_owed(interner, production, rules, owner, |object| {
            object.category == ObjectCategory::Vehicle
                && harvesters.contains(&interner.get(&object.id))
        })
        .is_none_or(|owed| money < owed);
    }
    let choice = house.ai_production().building_choice();
    let chosen = economy
        .refineries
        .iter()
        .flatten()
        .any(|refinery| refinery.base_plan_type_index == choice);
    if !chosen {
        return short_of_both(&economy.refineries);
    }
    balance_owed(interner, production, rules, owner, |object| {
        object.category == ObjectCategory::Building
            && refineries.contains(&interner.get(&object.id))
    })
    .is_none_or(|owed| money < owed)
}

/// `0x004FDA56..0x004FDAA7`: among the first buildings of BuildingClass::Array
/// (construction order here), as many as the house has in its own list
/// (`+0x78`) and whoever owns them, one whose type is `[AI]
/// BuildRefinery=`'s first or second and whose mission (`+0xAC`) is
/// Construction.
fn refinery_under_construction(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    owner: InternedId,
) -> bool {
    // A commander may place its refinery after every other house opened.
    // The original global prefix can miss it before the free miner appears.
    if house.plays_commander() {
        return entities
            .owned_ids(owner, EntityCategory::Structure)
            .iter()
            .any(|&id| {
                entities.get_with_hot(id).is_some_and(|(b, hot)| {
                    hot.mission().current().known() == Some(MissionType::Construction)
                        && rules
                            .build_refinery_types
                            .iter()
                            .any(|ty| interner.get(ty) == Some(b.type_ref()))
                })
            });
    }
    let refineries: Vec<InternedId> = rules
        .build_refinery_types
        .iter()
        .take(2)
        .filter_map(|id| interner.get(id))
        .collect();
    let construction = MissionId::from_known(MissionType::Construction);
    for index in 0..house.base_projection().buildings().len() {
        let Some(id) = entities.building_registry_at(index) else {
            break;
        };
        let Some((building, hot)) = entities.get_with_hot(id) else {
            continue;
        };
        if hot.mission().current() == construction && refineries.contains(&building.type_ref()) {
            return true;
        }
    }
    false
}

/// The Balance (`Factory+0x60`) still owed by house `owner`'s first factory
/// in FactoryClass::Array order whose object (`FactoryClass::GetObject @
/// 0x004CA160`) `holds` accepts by its type (`0x004FDB0E..0x004FDB79`,
/// `0x004FDC0C..0x004FDC70`).
pub fn balance_owed(
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
    owner: InternedId,
    holds: impl Fn(&ObjectType) -> bool,
) -> Option<i32> {
    production
        .factories()
        .holders_insertion_ordered()
        .map(|(_, factory)| factory)
        .filter(|factory| factory.owner() == owner)
        .find(|factory| {
            factory
                .object()
                .as_ref()
                .and_then(|object| interner.object_type(object.type_id, rules))
                .is_some_and(&holds)
        })
        .map(|factory| factory.balance())
}

/// What Manage_Build_Queue rebuilds (`0x004FDD3F..0x004FDE96`).
#[derive(Clone, Copy)]
enum Rebuild<'r> {
    Harvester(&'r ObjectType),
    Refinery(&'r ObjectType),
    WarFactory(&'r ObjectType),
    /// VERA: the power that one of the buildings above lacks
    /// ([`rebuild_for_player`]).
    PowerPlant(&'r ObjectType),
}

impl<'r> Rebuild<'r> {
    fn object(self) -> &'r ObjectType {
        match self {
            Self::Harvester(object)
            | Self::Refinery(object)
            | Self::WarFactory(object)
            | Self::PowerPlant(object) => object,
        }
    }
}

/// `HouseClass::AI_Manage_Build_Queue @ 0x004FDD10` for house `owner`. It
/// rebuilds, at its price (`Cost_Of`), the harvester while the house has a
/// resource destination (`+0x15C`) and a war factory (`+0x160`), or has a
/// war factory and no buildable refinery; else the refinery; else the war
/// factory while it has none; else nothing. Original RA2 (game.exe
/// `AI_Manage_Build_Queue @ 0x004E90F0`) rebuilds what [`ra2_rebuild`]
/// names, by the same sale and restart.
///
/// From the last base node down (`0x004FDE9A..0x004FE04A`) it sells each
/// node's building ([`sell_node`]) until its Balance (`+0x30C`) and the
/// refunds to come exceed the price. Then ([`restart_production`]) it
/// abandons all its production and chooses again. When the money never
/// suffices, or suffices only at the first node, everything hunts
/// (All_To_Hunt, IHouse vt+0x38, `0x004FE3BA..0x004FE3C9`).
pub(crate) fn manage_build_queue(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    #[cfg(any(test, feature = "test-support"))]
    MANAGE_CALLS.with(|calls| calls.set(calls.get().map(|count| count + 1)));
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    let rebuild = if rules.ra2() {
        let Some(rebuild) = ra2_rebuild(&sim.interner, &sim.session, rules, house) else {
            return;
        };
        rebuild
    } else {
        let types = EconomyTypes::of(&sim.interner, &sim.session, rules, house);
        let war_factories = house.tracking().war_factories();
        let refinery_and_factory =
            house.tracking().resource_destinations() > 0 && war_factories > 0;
        match (types.harvester, types.refinery) {
            (Some(harvester), refinery)
                if refinery_and_factory || (refinery.is_none() && war_factories > 0) =>
            {
                Rebuild::Harvester(harvester)
            }
            (_, Some(refinery)) => Rebuild::Refinery(refinery),
            (_, None) if war_factories == 0 => match types.war_factory {
                Some(war_factory) => Rebuild::WarFactory(war_factory),
                None => return,
            },
            // `0x004FDE4B`.
            (_, None) => return,
        }
    };
    let price = cost_of(&sim.interner, &sim.houses, owner, rebuild.object(), rules);
    if sim
        .houses
        .get(&owner)
        .is_some_and(HouseState::player_may_return)
    {
        rebuild_for_player(sim, rules, owner, rebuild, price, registry, effects);
        return;
    }

    let nodes = sim
        .houses
        .get(&owner)
        .map_or(0, |house| house.base_plan().nodes().len());
    let mut index = nodes as i32 - 1;
    let mut sale = Sale::default();
    let paid = loop {
        let Ok(at) = usize::try_from(index) else {
            break false;
        };
        sell_node(sim, rules, owner, at, &mut sale, registry, effects);
        let balance = sim
            .houses
            .get(&owner)
            .map_or(0, |house| house.economy().credits());
        if balance.wrapping_add(sale.refunds) > price {
            break true;
        }
        index -= 1;
    };
    if paid
        && !restart_production(
            sim,
            rules,
            owner,
            rebuild,
            sale.slot_zero,
            registry,
            effects,
        )
    {
        crate::sim::house_strategy::all_to_hunt(sim, rules, owner, registry, effects);
        return;
    }
    if index <= 0 {
        crate::sim::house_strategy::all_to_hunt(sim, rules, owner, registry, effects);
    }
}

/// What a base without income keeps in hand beyond what it has ordered:
/// repairs go on, and a soldier can be begun and finished before the next look.
const SPARE_CREDITS: i32 = 500;

/// An order in one of the base's factories: what it has cost so far, and what
/// it still owes.
struct Order<'r> {
    holder: FactoryHolder,
    object: &'r ObjectType,
    paid: i32,
    owed: i32,
}

/// VERA: [`manage_build_queue`] for a base its player may come back to, for as
/// long as it has no income. It sells none of the base. Once the money no
/// longer covers everything it has ordered and the way back to an income, it
/// drops the other orders, as a cancelled one pays back all it has cost. The
/// way back is the rebuild or what is under way: that, a refinery that comes
/// with the harvester, or a unit that deploys into the refinery. Of several it
/// takes the one that still costs least. A building that lacks the power for it
/// takes a power plant first, if the money covers both. A base that can't pay
/// for any goes on as it is.
fn rebuild_for_player(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    rebuild: Rebuild<'_>,
    price: i32,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let wanted = rebuild.object();
    let is_wanted = |name: &str| name.eq_ignore_ascii_case(&wanted.id);
    let brings_income = |object: &ObjectType| {
        (object.category == wanted.category && is_wanted(&object.id))
            || object.free_unit.as_deref().is_some_and(is_wanted)
            || object.deploys_into.as_deref().is_some_and(is_wanted)
    };
    let house = &sim.houses[&owner];
    // Without ore in reach a harvester would only stand there.
    let no_ore = wanted.category == ObjectCategory::Vehicle
        && house.harvester_no_ore()
        && takes_no_ore_fixes(house, rules, sim.session.rule_policy());
    if no_ore || goes_up(sim, rules, owner, brings_income) {
        return;
    }

    let orders = orders_of(sim, rules, owner);
    let money = available_money(&sim.houses, owner);
    let in_all = orders
        .iter()
        .fold(money, |sum, order| sum.saturating_add(order.paid));
    // The way back by `next`, with `afterwards` to pay after it: the order it
    // goes on with, what it still costs and what it has cost.
    let way_back = |next: Rebuild<'_>, afterwards: i32| {
        let under_way = orders.iter().filter_map(|order| {
            let is_next = matches!(next, Rebuild::PowerPlant(_)) && order.object.power > 0;
            let still = if brings_income(order.object) {
                order.owed
            } else if is_next {
                order.owed.saturating_add(afterwards)
            } else {
                return None;
            };
            Some((Some(order), still, order.paid))
        });
        let afresh = can_start(sim, rules, owner, next.object()).then(|| {
            let cost = cost_of(&sim.interner, &sim.houses, owner, next.object(), rules);
            (None, cost.saturating_add(afterwards), 0)
        });
        under_way
            .chain(afresh)
            .filter(|&(_, still, paid)| still.saturating_add(paid) <= in_all)
            .min_by_key(|&(_, still, _)| still)
    };
    let plant = power_plant_ahead_of(sim, rules, owner, wanted).map(Rebuild::PowerPlant);
    let plant_first = plant.and_then(|plant| Some((plant, way_back(plant, price)?)));
    let Some((next, (begun, still, paid))) =
        plant_first.or_else(|| Some((rebuild, way_back(rebuild, 0)?)))
    else {
        return;
    };

    let others: Vec<&Order<'_>> = orders
        .iter()
        .filter(|order| begun.is_none_or(|begun| begun.holder != order.holder))
        .collect();
    let owed = others
        .iter()
        .fold(still, |sum, order| sum.saturating_add(order.owed));
    if money >= owed.saturating_add(SPARE_CREDITS) {
        return;
    }
    // Short of power, it goes on with a power plant as well if it can pay both.
    let is_plant = |order: &Order<'_>| order.object.power > 0;
    let plants = others
        .iter()
        .filter(|order| is_plant(order))
        .fold(0_i32, |sum, order| {
            sum.saturating_add(order.paid).saturating_add(order.owed)
        });
    let keeps_plants = plants <= in_all - still - paid
        && sim
            .power_states
            .get(&owner)
            .is_some_and(PowerState::is_low_power);
    let dropped: Vec<FactoryHolder> = others
        .iter()
        .filter(|order| !(keeps_plants && is_plant(order)))
        .map(|order| order.holder)
        .collect();

    let keeps_one = dropped.len() < others.len();
    let begun = begun.map(|order| order.object);
    abandon_factories(sim, rules, owner, &dropped, effects);
    let Some(house) = sim.houses.get_mut(&owner) else {
        return;
    };
    house.ai_unit_choices_mut().clear_all();
    // A building that is chosen already, or waits for the yard to finish the
    // power plant, isn't planned once more.
    let waits = next.object().category == ObjectCategory::Building
        && (keeps_one
            || next.object().base_plan_type_index == house.ai_production().building_choice());
    match begun {
        Some(unit) if unit.category == ObjectCategory::Vehicle => {
            choose_harvester(house, rules, unit);
        }
        None if !waits => {
            choose_rebuild(sim, rules, owner, next, None, registry);
        }
        _ => house.ai_production_mut().set_mode(1),
    }
}

/// Every order of `owner`'s factories.
fn orders_of<'r>(sim: &Simulation, rules: &'r RuleSet, owner: InternedId) -> Vec<Order<'r>> {
    let factories = sim.production.factories();
    let order = |holder| {
        let factory = factories.factory(holder)?;
        let object = sim.interner.object_type(factory.object()?.type_id, rules)?;
        let cost = cost_of(&sim.interner, &sim.houses, owner, object, rules);
        let owed = factory.balance();
        Some(Order {
            holder,
            object,
            paid: cost.saturating_sub(owed),
            owed,
        })
    };
    let holders = factories.owner_holders_last_first(owner);
    holders.into_iter().filter_map(order).collect()
}

/// Whether a building of `owner`'s that is still being put up `is_one`.
fn goes_up(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    is_one: impl Fn(&ObjectType) -> bool,
) -> bool {
    let entities = &sim.substrate.entities;
    let buildings = entities.owned_ids(owner, EntityCategory::Structure);
    buildings.iter().any(|&id| {
        entities.get_with_hot(id).is_some_and(|(building, hot)| {
            hot.mission().current().known() == Some(MissionType::Construction)
                && sim
                    .object_type(building.type_ref(), rules)
                    .is_some_and(&is_one)
        })
    })
}

/// The power plant that `object` takes first while the base lacks the power
/// for it.
fn power_plant_ahead_of<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> Option<&'r ObjectType> {
    let house = &sim.houses[&owner];
    let unpowered = PowerState::default();
    let power = sim.power_states.get(&owner).unwrap_or(&unpowered);
    if !building_needs_power_splice(power, rules, &sim.session, 0, object) {
        return None;
    }
    first_buildable_from_array(
        rules,
        &rules.build_power_types,
        sim.interner.resolve(house.house_type_id()),
        house.side_index(),
        sim.session.game_options().super_weapons,
    )
}

/// VERA: whether a base its player may come back to can start `object` as its
/// next order. A building takes the yard, the plan's first entry.
fn can_start(sim: &Simulation, rules: &RuleSet, owner: InternedId, object: &ObjectType) -> bool {
    let house = &sim.houses[&owner];
    let has_yard = || {
        let yard = house.base_plan().nodes().first();
        yard.is_some_and(|yard| node_building(&sim.substrate, owner, yard).is_some())
    };
    (object.category != ObjectCategory::Building || has_yard())
        && owns_prerequisites(&sim.substrate.entities, &sim.interner, rules, house, object)
        && player_factory_for_new_order(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            rules,
            owner,
            object,
        )
        .is_some()
}

/// The harvester becomes the Unit choice, in production mode 2.
fn choose_harvester(house: &mut HouseState, rules: &RuleSet, harvester: &ObjectType) {
    if let Some(index) = rules.type_array_index(ObjectCategory::Vehicle, &harvester.id) {
        house.ai_unit_choices_mut().set(UnitChoiceKind::Unit, index);
    }
    house.ai_production_mut().set_mode(2);
}

/// What original RA2's Manage_Build_Queue (game.exe `0x004E90F0..0x004E928B`)
/// rebuilds: the house's first ownable harvester while one of
/// [`Ra2Economy`]'s refineries and one of its war factories stand, else its
/// first buildable refinery (`0x004EF600`); never a war factory. Native
/// dereferences a missing type; VERA rebuilds nothing.
fn ra2_rebuild<'r>(
    interner: &StringInterner,
    session: &ScenarioSession,
    rules: &'r RuleSet,
    house: &HouseState,
) -> Option<Rebuild<'r>> {
    let economy = Ra2Economy::of(rules);
    let country = interner.resolve(house.house_type_id());
    if economy.has_refinery(interner, house)
        && Ra2Economy::any_on_map(
            interner,
            house,
            EntityCategory::Structure,
            &economy.war_factories,
        )
    {
        return first_owner_compatible_harvester(rules, rules.country_owner_mask(country))
            .map(Rebuild::Harvester);
    }
    first_buildable_from_array(
        rules,
        &rules.build_refinery_types,
        country,
        house.side_index(),
        session.game_options().super_weapons,
    )
    .map(Rebuild::Refinery)
}

/// What Manage_Build_Queue's sale has gathered.
#[derive(Default)]
struct Sale {
    /// The refunds to come (`[esp+0x1C]`).
    refunds: i32,
    /// Slot 0's bytes once the sale empties the plan: the vector's delete
    /// moves nothing past the count, so they stay the node last removed.
    slot_zero: Option<BasePlanNode>,
}

/// One node of Manage_Build_Queue's sale (`0x004FDEB4..0x004FE01C`), at
/// `index`. A node building (`0x0042E820`) that may be sold (CanSell, vt+0x98)
/// gets the computer's sale (`Sell_Back(1)`, vt+0x1A0), its `Gate=` node goes
/// (`Type+0x16B7`) and its refund ([`techno_refund`]) joins the sale's,
/// even when the sale stood down. Otherwise a built node (`0x0042E780`) has
/// its cell's wall sold (`Sell_Building_At_Cell(cell, 0)`) and goes.
/// Original RA2's sale (game.exe `0x004E91D5..0x004E9309`) asks no CanSell:
/// every node building gets `Sell_Back(1)` (vt+0x188) and adds its refund.
fn sell_node(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    sale: &mut Sale,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let node = sim.houses[&owner].base_plan().nodes()[index];
    let building = node_building(&sim.substrate, owner, &node);
    // The fallback for a satisfied wall node also removes it from the
    // plan. A protected bunker must keep its node and earn no refund.
    if building.is_some_and(|id| {
        crate::sim::house_strategy::keeps_manned_bunker(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            &sim.type_tech_levels,
            rules,
            id,
        )
    }) {
        return;
    }
    if let Some(id) = building.filter(|&id| rules.ra2() || can_sell_building(sim, rules, id)) {
        sell_back(sim, rules, id, SellOrder::Computer, registry, effects);
        let gate = sim
            .substrate
            .entities
            .get(id)
            .and_then(|building| sim.object_type(building.type_ref(), rules))
            .map(|object| object.gate);
        let (Some(gate), Some(refund)) = (
            gate,
            techno_refund(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                rules,
                id,
            ),
        ) else {
            return;
        };
        if gate {
            remove_node(&mut sim.houses, owner, index, sale);
        }
        sale.refunds = sale.refunds.wrapping_add(refund);
        return;
    }
    if !node_satisfied(
        &sim.substrate,
        sim.map.overlay_grid.as_ref(),
        rules,
        owner,
        &node,
        registry,
    ) {
        return;
    }
    if let Some(overlays) = registry {
        let (x, y) = unpack_base_plan_cell(node.packed_cell);
        // Original 0x4FDFC7 passes 0, as the Event SELL caller does.
        if let Some(wall) = begin_wall_sale(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            owner.into(),
            None,
            x,
            y,
            false,
            rules,
            overlays,
        ) {
            // House4FD018 calls 70D4A0, then the sale's tail
            // (`sell_wall_at_cell` is the tests' composite).
            sim.stop_all_targeting_target(TargetKind::Cell(wall.rx, wall.ry), rules, effects);
            wall.finish(sim.playfield_bounds(), &mut sim.map);
        }
    }
    remove_node(&mut sim.houses, owner, index, sale);
}

/// The ordered removal of node `index`.
fn remove_node(houses: &mut Houses, owner: InternedId, index: usize, sale: &mut Sale) {
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    let node = house.base_plan().nodes().get(index).copied();
    house.base_plan_mut().remove(index);
    if house.base_plan().nodes().is_empty() {
        sale.slot_zero = node;
    }
}

/// Manage_Build_Queue once the money suffices (`0x004FE04F..0x004FE3B5`):
/// every factory of the house is abandoned
/// ([`crate::sim::production::abandon_house_factories`]) and its four
/// choices cleared (`+0x564C..+0x5658`). A harvester becomes the Unit choice
/// in production mode 2. A building takes a new node (no cell) at the first
/// open node ([`find_node`]), or at 1 without one, and the house, in mode 1,
/// makes its building choice ([`choose_building_with_alliances`]). Returns false when the
/// first open node is the first node (`0x004FE143`, `0x004FE2CB`), where
/// native sends everything to hunt and stops.
fn restart_production(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    rebuild: Rebuild<'_>,
    slot_zero: Option<BasePlanNode>,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    crate::sim::production::abandon_house_factories(sim, rules, owner, effects);
    choose_rebuild(sim, rules, owner, rebuild, slot_zero, registry)
}

/// The choices of [`restart_production`], once the factories are free.
fn choose_rebuild(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    rebuild: Rebuild<'_>,
    slot_zero: Option<BasePlanNode>,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    let Some(house) = sim.houses.get_mut(&owner) else {
        return true;
    };
    house.ai_unit_choices_mut().clear_all();
    house.ai_production_mut().clear_building_choice();
    if let Rebuild::Harvester(harvester) = rebuild {
        choose_harvester(house, rules, harvester);
        return true;
    }
    let planned = sim.computer_rebuild(rules, owner, |sim| {
        plan_rebuild(sim, rules, owner, rebuild, slot_zero, registry)
    });
    if planned && let Some(house) = sim.houses.get_mut(&owner) {
        house.ai_production_mut().set_mode(1);
    }
    planned
}

/// The node and the building choice of [`restart_production`].
fn plan_rebuild(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    rebuild: Rebuild<'_>,
    slot_zero: Option<BasePlanNode>,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    let index = match crate::sim::ai_base_building::find_node_with(
        &sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.houses,
        sim.map.overlay_grid.as_ref(),
        rules,
        owner,
        -1,
        registry,
        None,
        Some(&sim.house_alliances),
    ) {
        Some(0) => return false,
        Some(index) => index,
        // Native first tests the vector's capacity (`+0x570C`) against 2;
        // with a node at entry it has grown by 10 (`0x0042E709`), so it goes
        // on at 1.
        None => 1,
    };
    let node = BasePlanNode {
        type_or_control: rebuild.object().base_plan_type_index,
        packed_cell: 0,
        filled: false,
        retry_count: 0,
    };
    // `0x004FE226..0x004FE2BD`: later nodes of the war factory's type go,
    // but only when `BuildRefinery=`'s first type is that type too. Original
    // RA2 (game.exe `0x004E9584..0x004E9622`) drops every later node of the
    // refinery's type.
    let refinery_first = rules
        .build_refinery_types
        .first()
        .and_then(|id| rules.object_in_category(ObjectCategory::Building, id))
        .map(|refinery| refinery.base_plan_type_index);
    let drop_later_same_type = match rebuild {
        Rebuild::PowerPlant(_) => false,
        Rebuild::WarFactory(_) => rules.ra2() || refinery_first == Some(node.type_or_control),
        _ => rules.ra2(),
    };
    let Some(house) = sim.houses.get_mut(&owner) else {
        return true;
    };
    house
        .base_plan_mut()
        .insert_rebuild_node(index, node, slot_zero, drop_later_same_type);
    house.ai_production_mut().set_mode(1);
    // VERA: [`rebuild_for_player`] has seen to the power it lacks.
    if house.player_may_return() {
        house
            .ai_production_mut()
            .choose_building(node.type_or_control);
        return true;
    }
    choose_building_with_alliances(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        registry,
        &sim.house_alliances,
    );
    true
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_build_need_tests.rs"]
mod tests;
