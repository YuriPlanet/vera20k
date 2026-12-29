//! A computer house's production at its own factory buildings:
//! `BuildingClass::Factory_AI @ 0x004500F0`, run in the building's Update
//! right after UpdateRepairAndPower when its type has a `Factory=`
//! (`0x004401BB..0x004401CD`). The building's factory
//! (`BuildingClass+0x524`) sits in the registry under
//! [`FactoryHolder::Building`] and steps with every other factory in
//! construction order; before each try at placing its object it waits for
//! the building's `ai_placement_timer` (`+0x550`).
//!
//! A new Brutal VERA commander submits its choices to the player's house-owned
//! queues. An eligible surviving producer delivers the paid object through the
//! same physical exit as the retail building-owned path below.
//!
//! Each visit, in order:
//! - A finished object (`FactoryClass::IsComplete @ 0x004CA130`) whose wait
//!   is over leaves through `Exit_Object` (`vt+0x100`: a building through
//!   [`ai_base_building::exit_building`], any other object through
//!   [`exit_produced_object`]). Placed: `Record_Last_Built @ 0x004FB6B0` and
//!   `CompletedProduction @ 0x004CA1A0`, which lets the object go, then the
//!   factory is deleted. Try later: the wait restarts for `[General]
//!   PlacementDelay=`. Failed: a naval building turns the house's naval
//!   choices off, then `AbandonProduction @ 0x004C9FF0` refunds and destroys
//!   the object and the factory is deleted.
//! - Then, for a house whose Production latch is set (`+0x1EE`) and a
//!   building neither building up nor selling (`Get_Mission` 0x12/0x13; a
//!   yard whose build-up ends this frame already reads Guard, as the repair
//!   step does, `MissionCom::is_constructing_or_selling`): a
//!   factory whose wait is over with no rate or stopped is abandoned; with
//!   no factory, a house holding more than 10 credits makes one for its
//!   choice (`Suggest_New_Object @ 0x004FBD80`) and starts it
//!   (`FactoryClass::StartProduction @ 0x004C9C70`, then the build start
//!   `0x004C9EA0`; the call between, `0x004FF540`, is an empty body); a
//!   failed start deletes it unrefunded. A war factory makes no Unit whose
//!   `Naval=` differs from its own (`0x00450343..0x0045036A`).
//!
//! The same factory also goes, abandoned, with its building's
//! `Detach_All(1)` (a kill, a sale's completion or a Limbo, [`detach_all`])
//! and `ChangeOwner` (`0x004486DF..0x00448701`).
//!
//! Evidence: instruction reading of the bodies named here. The retry wait
//! (`ftol(PlacementDelay * 900.0)`, `RuleSet::placement_delay_frames`) is
//! executed by `tools/ai_base_building_oracle.py`.
//!
//! RESIDUALS:
//! - A placed object plays the building type's `CreateUnitSound=`
//!   (`+0xE74`, read at `0x004607C8..0x004607F8`) at the building
//!   (`0x00450198`); among retail types only the Cloning Vats set it, which
//!   have no `Factory=`. `HouseClass::Place_Production` plays the same key
//!   for a player's delivery (`0x004FB50D`), also unported.
//! - The try-later branch also copies an uninitialised stack word into the
//!   timer's middle field (`+0x554`, `0x004501F1`), which no reader uses.
//! - Mobile products leave through [`exit_produced_object`], the same
//!   `Exit_Object` arms a human's placement takes, including the Infantry
//!   arm's Cloning Vat copies. Its residual: the refinery arm's Unit exit.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_building::{self, BuildingExit};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::intern::InternedId;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::PRODUCTION_STEPS;
use super::factory::FactoryHolder;
use super::factory_lifecycle::{
    BuiltObject, abandon_production, record_last_built, start_active_production,
};
use super::production_queue::{exit_paid_product, finish_match_clone};
use super::production_tech::{factory_category_for_building, production_category_for_object};
use super::{ProductionCancellation, ProductionCategory, ProductionSelection};
use crate::sim::ai_observation;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_claims;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::cost_of;
use crate::sim::world::entity_object_type;

/// `BuildingClass::Factory_AI @ 0x004500F0` for building `building`.
pub(crate) fn factory_ai(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(owner) = sim.substrate.entities.get(building).map(|b| b.owner()) else {
        return;
    };
    let player_rules = sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.commander_uses_player_rules(sim.session.rule_policy()));
    if player_rules {
        let Some(category) = sim
            .substrate
            .entities
            .get(building)
            .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
            .and_then(factory_category_for_building)
        else {
            return;
        };
        // The player's queue belongs to the house. A surviving eligible
        // producer can deliver it even if the original factory was destroyed.
        let categories = if category == ProductionCategory::Building {
            &[ProductionCategory::Building, ProductionCategory::Defense][..]
        } else {
            std::slice::from_ref(&category)
        };
        for &category in categories {
            exit_finished_object(
                sim,
                rules,
                building,
                owner,
                FactoryHolder::House(owner, category),
                overlay_registry,
                effects,
            );
        }
    } else {
        exit_finished_object(
            sim,
            rules,
            building,
            owner,
            FactoryHolder::Building(building),
            overlay_registry,
            effects,
        );
    }

    // Phobos hooks `0x00450248` and visits on every 15th frame.
    if rules.phobos() && sim.session.binary_frame() % 15 == 0 {
        release_stuck_unit(sim, rules, building, effects);
    }

    // `0x00450248..0x0045028C`.
    let Some(mission) = sim.substrate.entities.mission(building) else {
        return;
    };
    let production = sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.ai_activation().production);
    if !production || mission.is_constructing_or_selling() {
        return;
    }
    // The second raw gate (450286) precedes the existing-factory abandon
    // branch (450292); finished-object exit above remains unconditional.
    let Some(factory_rtti) = sim
        .substrate
        .entities
        .get(building)
        .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
        .map(|ty| ty.factory_rtti())
        .filter(|&factory| factory != 0)
    else {
        return;
    };
    if sim
        .production
        .factories()
        .building_factory(building)
        .is_some()
    {
        abandon_stopped_factory(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.production,
            sim.session.binary_frame(),
            building,
            owner,
        );
        sim.apply_call_follow_ups(rules, effects);
        return;
    }
    // VERA: a Wasm module that claimed `Production` starts the house's
    // production itself, through orders (RFC 0001 6i,
    // `sim::ext_modules::claims`).
    if module_claims(
        &sim.houses,
        &sim.ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
    ) {
        return;
    }
    start_factory(
        sim,
        rules,
        building,
        owner,
        factory_rtti,
        player_rules,
        effects,
    );
}

/// Integration fixture: set one stock AI's retained vehicle choice and
/// invoke the real BuildingClass::Factory_AI entry. Disable further AI
/// starts after this visit so the fixture observes exactly one paid order.
/// The fixture must supply IQ Production above CurrentIQ, and advance the
/// actual world; normal paid stepping, completion and exit remain untouched.
#[cfg(any(test, feature = "test-support"))]
pub fn start_one_stock_ai_vehicle_for_test(
    sim:&mut Simulation,rules:&RuleSet,building:u64,choice:i32,
    effects:&mut FrameEffects<'_>,
)->Option<u64> {
    start_one_stock_ai_mobile_for_test(sim,rules,building,ProductionCategory::Vehicle,choice,effects)
}

/// Test-only retained choice input. All costs, holder construction,
/// stepping and completion remain the production Factory_AI's work.
#[cfg(any(test, feature = "test-support"))]
pub fn start_one_stock_ai_mobile_for_test(
    sim:&mut Simulation,rules:&RuleSet,building:u64,category:ProductionCategory,choice:i32,
    effects:&mut FrameEffects<'_>,
)->Option<u64> {
    assert!(!rules.ares_form() && !rules.npatch());
    let factory=sim.substrate.entities.get(building)?;
    let ty=entity_object_type(&sim.interner,factory,rules)?;
    assert_eq!(factory_category_for_building(ty),Some(category));
    let owner=factory.owner();
    let kind=match category {
        ProductionCategory::Vehicle | ProductionCategory::Ship=>UnitChoiceKind::Unit,
        ProductionCategory::Infantry=>UnitChoiceKind::Infantry,
        ProductionCategory::Aircraft=>UnitChoiceKind::Aircraft,
        _=>return None,
    };
    let house=sim.houses.get_mut(&owner)?;
    assert!(!house.is_human());
    house.set_current_iq_for_test(0);
    house.set_ai_activation_for_test(crate::sim::house_state::HouseAiActivationLatches{
        production:true,..Default::default()
    });
    house.ai_unit_choices_mut().set(kind,choice);
    factory_ai(sim,rules,building,Some(rules.overlay_registry()),effects);
    sim.houses.get_mut(&owner)?.set_ai_activation_for_test(Default::default());
    sim.production.factories().building_factory(building)
        .and_then(|f|f.object()).and_then(|o|o.entity_id)
}

/// `0x004500FA..0x00450242`: the finished object's exit once the wait is
/// over, whatever the house.
fn exit_finished_object(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    owner: InternedId,
    holder: FactoryHolder,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(product) = sim
        .production
        .factories()
        .factory(holder)
        .filter(|factory| factory.progress() >= PRODUCTION_STEPS)
        .and_then(|factory| factory.object())
        .filter(|object| matches!(holder, FactoryHolder::Building(_)) || object.commander_order)
        .and_then(|object| object.entity_id)
    else {
        return;
    };
    if !placement_wait_over(
        &sim.substrate.entities,
        sim.session.binary_frame(),
        building,
    ) {
        return;
    }
    let Some(product_type) = sim
        .substrate
        .entities
        .get(product)
        .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
    else {
        return;
    };
    let is_building = product_type.category == ObjectCategory::Building;
    if let FactoryHolder::House(_, _) = holder {
        if sim.houses[&owner].tech_recheck_pending() && !sim.strip_keeps(rules, owner, product_type)
        {
            return;
        }
        let producer = if is_building {
            sim.ready_product_factory(rules, product).flatten()
        } else {
            sim.object_find_factory(rules, product, false, true)
                .or_else(|| {
                    (product_type.category == ObjectCategory::Aircraft)
                        .then(|| sim.object_find_factory(rules, product, true, true))
                        .flatten()
                })
        };
        if producer != Some(building) {
            return;
        }
    }
    let (exit, clone_ticket) = exit_paid_product(
        sim,
        rules,
        holder,
        building,
        product,
        (0, 0),
        overlay_registry,
        effects,
    );
    if !is_building && exit == BuildingExit::Placed {
        sim.note_mission_spawned_entities();
    }
    match exit {
        BuildingExit::Placed => {
            if let FactoryHolder::House(_, category) = holder {
                super::factory_lifecycle::release_delivered_mobile(
                    sim,
                    rules,
                    owner,
                    category,
                    ProductionCancellation::Category(category),
                    effects,
                );
                finish_match_clone(sim,rules,clone_ticket,overlay_registry,effects);
                return;
            }
            // Ares' and Phobos' `BuildingClass_KickOutUnit_BuildingType`
            // (0x44531F, Ares `10024D80`) never run: the building arm sets
            // the house's choice to -1 at its start (0x444F3F), so the compare
            // at 0x44531B never reaches them. A placed structure keeps the
            // building slot; abandonment and removal free it. Unit, Infantry
            // and Aircraft clear in Exit_Object's prelude.
            //4501A4 reads after exit. A consumed wall is still retained at
            //its constructor Location until the frame's shared725C70 drain.
            let object = BuiltObject::capture(&sim.substrate.entities, product);
            record_last_built(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                rules,
                owner,
                object,
            );
            // Wasm module `Birth` (RFC 0001 appendix 4.3), the factory as
            // producer.
            sim.raise_module_event(rules, effects, ModuleEvent::birth(product, Some(building)));
            // CompletedProduction lets the placed object go; the delete
            // finds none to abandon.
            sim.production
                .edit_factories()
                .remove_building_factory(building);
            finish_match_clone(sim,rules,clone_ticket,overlay_registry,effects);
        }
        BuildingExit::TryLater => {
            let frame = sim.session.binary_frame() as i32;
            let delay = rules.general.placement_delay_frames();
            if let Some(entity) = sim.substrate.entities.get_mut(building) {
                entity.building.ai_placement_timer.restart(frame, delay);
            }
        }
        BuildingExit::Failed => {
            if let FactoryHolder::House(_, category) = holder {
                // Give up this failed order as a player can. Another shore
                // may become usable as the commander's base expands.
                if super::cancel_production_notes(
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.interner,
                    &mut sim.production,
                    &sim.session,
                    &mut sim.lifecycle_outputs,
                    &mut sim.houses,
                    rules,
                    owner,
                    ProductionCancellation::Category(category),
                    false,
                ) {
                    sim.apply_call_follow_ups(rules, effects);
                }
                return;
            }
            // `0x004501FF..0x00450220`: the object's owner stops choosing
            // naval buildings.
            let naval_building = sim
                .substrate
                .entities
                .get(product)
                .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
                .is_some_and(|ty| ty.category == ObjectCategory::Building && ty.naval);
            if naval_building && let Some(house) = sim.houses.get_mut(&owner) {
                house.ai_production_mut().forbid_naval();
            }
            abandon_production(
                &mut sim.substrate.call_follow_ups,
                &sim.production,
                FactoryHolder::Building(building),
                owner,
            );
            sim.apply_call_follow_ups(rules, effects);
        }
    }
}

/// `0x00450292..0x004502E7`: a factory whose wait is over with no rate or
/// stopped (`+0x38`, `+0x70`) is abandoned.
fn abandon_stopped_factory(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    binary_frame: u32,
    building: u64,
    owner: InternedId,
) {
    if !placement_wait_over(entities, binary_frame, building) {
        return;
    }
    let stopped = production
        .factories()
        .building_factory(building)
        .is_some_and(|factory| !factory.view().is_running());
    if stopped {
        abandon_production(
            &mut *call_follow_ups,
            production,
            FactoryHolder::Building(building),
            owner,
        );
    }
}

/// `0x004502F4..0x004503C5`: with more than 10 credits, a new factory for
/// the house's choice, started at once. Brutal VERA can queue a player's
/// legal order with any balance and uses the same production charges.
fn start_factory(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    owner: InternedId,
    factory_rtti: i32,
    player_rules: bool,
    effects: &mut FrameEffects<'_>,
) {
    // The producing building's `Naval=` decides which vehicle choice
    // `Suggest_New_Object` reads (NPSE `0xC2F130`), so resolve it first.
    let factory_naval = sim
        .substrate
        .entities
        .get(building)
        .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
        .is_some_and(|ty| ty.naval);
    // The `0x4502F4` hooks run before the money gate, so a claimed slot
    // survives a start that stops here.
    if !player_rules
        && !parallel_start_allowed(
            &mut sim.houses,
            rules,
            building,
            owner,
            factory_rtti,
            factory_naval,
        )
    {
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "parallel_queue_refused",
            None,
            building as i64,
            i64::from(factory_rtti),
            0,
        );
        return;
    }
    if !player_rules {
        let money = crate::sim::credit_income::available_money(&sim.houses, owner);
        if money <= 10 {
            ai_observation::record_transition_scoped(
                owner,
                "production",
                building as i64,
                "low_credits",
                None,
                i64::from(money),
                building as i64,
                i64::from(factory_rtti),
            );
            return;
        }
    }
    let Some(object) = ai_base_building::suggest_new_object(
        &sim.houses,
        rules,
        owner,
        factory_rtti,
        factory_naval,
    ) else {
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "no_production_choice",
            None,
            building as i64,
            i64::from(factory_rtti),
            i64::from(factory_naval),
        );
        return;
    };
    let category = production_category_for_object(object);
    if player_rules
        && sim
            .production
            .factories()
            .view(owner, category)
            .is_some_and(|f| f.object.is_some())
    {
        return;
    }
    // A capture can satisfy a queued choice before the yard starts work.
    if object.category == ObjectCategory::Building
        && ai_base_building::redundant_tech(
            &sim.substrate,
            &sim.interner,
            &sim.houses[&owner],
            rules,
            owner,
            object,
        )
    {
        clear_rejected_choice(&mut sim.houses, owner, object, rules.npatch());
        return;
    }
    if player_rules {
        let producer = super::can_build::player_factory_for_new_order(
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
        );
        if producer.is_none() {
            clear_rejected_choice(&mut sim.houses, owner, object, rules.npatch());
        } else if producer == Some(building)
            && let Some(selection) = ProductionSelection::for_type(rules, object)
        {
            if super::enqueue_selected(sim, rules, owner, selection, effects, false).is_ok() {
                sim.production
                    .edit_factories()
                    .mark_commander_order(owner, category);
            } else if let Some(kind) =
                UnitChoiceKind::of(object.category, object.naval, rules.npatch())
            {
                sim.computer_production(rules, owner, Some(kind), |sim| {
                    crate::sim::ai_unit_choice::advance_refused_choice(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.type_tech_levels,
                        &sim.production,
                        &sim.session,
                        &sim.debug_tools,
                        &mut sim.scenario_rng,
                        &mut sim.houses,
                        &sim.trigger_runtime,
                        &sim.ext_modules,
                        rules,
                        owner,
                        kind,
                    );
                });
            } else {
                let node = ai_base_building::find_node(
                    &sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &mut sim.houses,
                    sim.map.overlay_grid.as_ref(),
                    rules,
                    owner,
                    object.base_plan_type_index,
                    Some(rules.overlay_registry()),
                );
                if let Some(house) = sim.houses.get_mut(&owner) {
                    house.ai_production_mut().clear_building_choice();
                    if let Some(index) = node {
                        house.base_plan_mut().move_to_end(index);
                    }
                }
            }
        }
        return;
    }
    // A legacy building-owned factory can start a retained choice without
    // calling CanBuild again.
    if super::can_build::brutal_vera_bans_civilian(
        &sim.houses,
        sim.session.rule_policy(),
        owner,
        object,
    )
        || npatch_ai_limit_reached(&sim.interner, &sim.houses, rules, owner, object)
    {
        clear_rejected_choice(&mut sim.houses, owner, object, rules.npatch());
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "rejected_by_rule",
            sim.interner.get(&object.id),
            building as i64,
            i64::from(factory_rtti),
            0,
        );
        return;
    }
    // NPSE 2.0 Factory_AI C2F07C..C2F11F reserves the fetched type's
    // class before naval admission, allocation and construction. The House
    // owner retains failed-start/expired reservations until a native release.
    if rules.general.disable_parallel_ai_queues
        && !sim.houses.get_mut(&owner).is_some_and(|house| {
            house
                .ai_production_mut()
                .reserve_parallel(object.category, object.naval)
        })
    {
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "parallel_reservation_failed",
            sim.interner.get(&object.id),
            building as i64,
            i64::from(factory_rtti),
            0,
        );
        return;
    }
    if object.category == ObjectCategory::Vehicle && object.naval != factory_naval {
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "naval_category_mismatch",
            sim.interner.get(&object.id),
            building as i64,
            i64::from(factory_rtti),
            0,
        );
        return;
    }
    // VERA: a Wasm module `ProductionQueued` decision may refuse the start
    // before the FactoryClass constructor (RFC 0001 6f,
    // `sim::ext_modules::decide`).
    if crate::sim::ext_modules::production_queued_ask(
        &sim.trigger_runtime,
        &sim.houses,
        rules,
        owner,
        object,
    )
    .is_some_and(|ask| sim.decide(rules, ask).refuses())
    {
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "module_refused",
            sim.interner.get(&object.id),
            building as i64,
            i64::from(factory_rtti),
            0,
        );
        return;
    }
    let type_id = sim.interner.intern(&object.id);
    let cost = cost_of(&sim.interner, &sim.houses, owner, object, rules);
    // The FactoryClass constructor joins the factory vector
    // (`0x004C9974..0x004C9989`) before StartProduction constructs the object.
    sim.production
        .create_building_factory(building, owner, category, type_id, cost);
    if start_active_production(
        sim,
        rules,
        FactoryHolder::Building(building),
        type_id,
        effects,
        false,
    )
    .is_none()
    {
        // `0x004503A7 -> 0x004502DC`: deleted, nothing held to abandon.
        sim.production
            .edit_factories()
            .remove_building_factory(building);
        ai_observation::record_transition_scoped(
            owner,
            "production",
            building as i64,
            "start_failed",
            Some(type_id),
            building as i64,
            i64::from(factory_rtti),
            0,
        );
    } else {
        ai_observation::record(
            owner,
            "production",
            "production_started",
            Some(type_id),
            i64::from(cost),
            building as i64,
            i64::from(factory_rtti),
        );
    }
}

/// The `0x4502F4` hooks: the first factory building of a category claims
/// the house's slot, and a second one may be refused, which skips to the
/// function's exit `0x4503CA`.
/// - Ares `BuildingClass_Update_Factory` (Ares.dll `10024E00`), with
///   `AllowParallelAIQueues=no`: refused whenever another building holds the
///   slot, so the house produces one per category at a time.
/// - Phobos `BuildingClass_Update_Factory_Phobos`, with the gate on: refused
///   while the category or the type in current production forbids parallel
///   queues. The type check reads the same native `Producing*TypeIndex`
///   choice fields that [`ai_base_building::suggest_new_object`] consumes.
///
/// Ares raises an error for a `Factory=` of no category
/// ([`AiFactorySlot::for_producer`] `None`); VERA lets that factory start.
fn parallel_start_allowed(
    houses: &mut Houses,
    rules: &RuleSet,
    building: u64,
    owner: InternedId,
    factory_rtti: i32,
    naval: bool,
) -> bool {
    use crate::sim::ai_base_building::AiFactorySlot;
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    let serial = rules.serial_ai_queues_act();
    if !serial && !rules.parallel_ai_queues_act() {
        return true;
    }
    let switches = rules.parallel_ai_queues();
    let Some(slot) = AiFactorySlot::for_producer(factory_rtti, naval) else {
        return true;
    };
    let current = houses
        .get(&owner)
        .and_then(|house| house.ai_production().parallel_factory(slot));
    let Some(current) = current else {
        if let Some(house) = houses.get_mut(&owner) {
            house
                .ai_production_mut()
                .set_parallel_factory(slot, Some(building));
        }
        return true;
    };
    if current == building {
        return true;
    }
    if serial {
        return false;
    }
    let category = match slot {
        AiFactorySlot::Building => ObjectCategory::Building,
        AiFactorySlot::Infantry => ObjectCategory::Infantry,
        AiFactorySlot::Vehicle | AiFactorySlot::Navy => ObjectCategory::Vehicle,
        AiFactorySlot::Aircraft => ObjectCategory::Aircraft,
    };
    if switches.forbids_category(category, naval) {
        return false;
    }
    let choice = match slot {
        AiFactorySlot::Building => rules.building_type_at(
            houses
                .get(&owner)
                .map_or(-1, |house| house.ai_production().building_choice()),
        ),
        AiFactorySlot::Infantry => choice_product(&*houses, rules, owner, UnitChoiceKind::Infantry),
        AiFactorySlot::Aircraft => choice_product(&*houses, rules, owner, UnitChoiceKind::Aircraft),
        AiFactorySlot::Vehicle | AiFactorySlot::Navy => {
            let Some(kind) = UnitChoiceKind::of(ObjectCategory::Vehicle, naval, rules.npatch())
            else {
                return true;
            };
            choice_product(&*houses, rules, owner, kind)
        }
    };
    !choice.is_some_and(|object| object.forbid_parallel_ai_queues)
}

fn choice_product<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
    kind: crate::sim::ai_unit_choice::UnitChoiceKind,
) -> Option<&'r ObjectType> {
    let index = houses.get(&owner)?.ai_unit_choices().get(kind);
    rules.type_array_at(kind.category(), index)
}

/// `CDTimerClass` at `+0x550` has run out (`0x00450115..0x00450136`).
fn placement_wait_over(entities: &EntityStore, binary_frame: u32, building: u64) -> bool {
    let frame = binary_frame as i32;
    entities
        .get(building)
        .is_some_and(|entity| entity.building.ai_placement_timer.expired(frame))
}

/// Both NP generations gate the computer's fetched type before naval
/// admission: #359 C335A0 reads AIBuildLimit; legacy ext173 C2D15A/C2CF67
/// uses BuildLimit when EnableAIBuildLimitation is set. Both constraints
/// apply when a ruleset explicitly combines the compatibility keys.
pub(crate) fn npatch_ai_limit_reached(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> bool {
    rules.npatch()
        && (ai_build_limit_blocks(interner, houses, rules, owner, object, object.aibuild_limit)
            || rules.general.enable_ai_build_limitation
                && ai_build_limit_blocks(
                    interner,
                    houses,
                    rules,
                    owner,
                    object,
                    object.build_limit,
                ))
}

/// NP `BuildingClass::Factory_AI` count comparison: NPSE #359
/// C335A0..C33726 for AIBuildLimit, NPExt ext173 C2CF67..C2D129 for the
/// global switch's BuildLimit. Positive limits compare tracking directly;
/// Add_Tracking4FF700 already includes limbo factory objects. Non-positive
/// limits compare both produced and tracked counts after wrapping NEG, with
/// signed JLE; zero therefore blocks. Reuse the same history/count owners,
/// without the stock CheckBuildLimit50B370 factory/pad adjustments.
fn ai_build_limit_blocks(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
    limit: i32,
) -> bool {
    let owned = interner
        .get(&object.id)
        .zip(houses.get(&owner))
        .map_or(0, |(type_id, house)| {
            house
                .tracking()
                .owned_count(EntityCategory::from(object.category), type_id)
        });
    if limit > 0 {
        return owned >= limit;
    }
    let produced = rules
        .type_array_index(object.category, &object.id)
        .zip(houses.get(&owner))
        .map_or(0, |(index, house)| {
            house.produced_count(object.category, index)
        });
    produced.wrapping_neg() <= limit || owned.wrapping_neg() <= limit
}

/// The at-limit arm: the native hook writes `-1` into the category's
/// production choice slot before the start skips — `+0x564C` building
/// (`0xC3371C`), `+0x5654` infantry (`0xC3360C`), `+0x5658` aircraft, and for
/// a unit `+0x5650` or the naval queue's `+0x16130` by `UnitType+0xCCE`
/// (`0xC33570..0xC33592`, NPSE 2.0; legacy ext173 C2D039 uses +160F8).
/// A capped building consumes its building-queue head, which is the stock
/// clear when the structure queue is off, and its plan node stays
/// unsatisfied, so `choose_building` can return the same type again: that is
/// the manual's warning (`AI克隆生产`) that a building at its limit leaves the
/// computer unable to build anything, not a recovery.
fn clear_rejected_choice(
    houses: &mut Houses,
    owner: InternedId,
    object: &ObjectType,
    npatch: bool,
) {
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    match UnitChoiceKind::of(object.category, object.naval, npatch) {
        Some(kind) => house.ai_unit_choices_mut().clear(kind),
        // A refused building start clears the choice and tail so
        // `choose_building` re-evaluates plan order, prerequisites, and power.
        None => house.ai_production_mut().clear_building_choice(),
    }
}

/// `BuildingClass::Detach_All(1) @ 0x0044EBF0`'s factory arm
/// (`0x0044EC01..0x0044EC21`) and `BuildingClass::ChangeOwner`'s
/// (`0x004486DF..0x00448701`): the building's factory is abandoned, its
/// object refunded and destroyed, and deleted. Under VERA's
/// `PerFactoryQueues=yes` the building's player factory slots go the same way
/// ([`super::per_factory::detach_building`]).
pub(crate) fn detach_all(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    building: u64,
) {
    super::per_factory::detach_building(call_follow_ups, production, building);
    let Some(factory) = production.factories().building_factory(building) else {
        return;
    };
    let owner = factory.owner();
    abandon_production(
        call_follow_ups,
        production,
        FactoryHolder::Building(building),
        owner,
    );
}

/// A land War Factory with nothing to deliver that a vehicle is stuck in: its
/// first radio contact, standing still and untethered, is let go to Guard.
/// Without one, the first own vehicle on the exit cell or the cell east of it
/// is linked again and the factory queues Unload, which drives it out. One
/// vehicle per visit.
fn release_stuck_unit(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    effects: &mut FrameEffects<'_>,
) {
    use crate::rules::object_type::FactoryType;
    use crate::sim::mission::{MissionId, MissionType, authority::LiveReadyInputProvider};
    use crate::sim::movement::{self, ground_pose, locomotor::MovementLayer};
    use crate::sim::radio::{self, RadioMessage, RadioPayload};

    let Some((factory, hot)) = sim.substrate.entities.get_with_hot(building) else {
        return;
    };
    let Some(ty) = entity_object_type(&sim.interner, factory, rules) else {
        return;
    };
    let mission = hot.mission();
    if ty.factory_type() != Some(FactoryType::UnitType)
        || !ty.weapons_factory
        || ty.naval
        || mission.queued().known() == Some(MissionType::Unload)
        || !match mission.current().known() {
            Some(MissionType::Guard) => !hot.status().in_limbo(),
            Some(MissionType::Unload) => mission.handler_state() == 1,
            _ => false,
        }
    {
        return;
    }

    // Slot zero has priority and no owner, distance or height test.
    let stopped = factory.seldom.radio_contacts.slot(0).filter(|&id| {
        sim.substrate.entities.get(id).is_some_and(|unit| {
            unit.category() == EntityCategory::Unit
                && unit.seldom.tether.partner().is_none()
                && movement::owner_current_speed(
                    unit,
                    sim.interner.object_type(unit.type_ref(), rules),
                    rules.general.veteran_speed,
                    &sim.houses,
                ) <= 0
        })
    });
    let (unit, message, receiver, next) = if let Some(id) = stopped {
        (id, RadioMessage::Break, id, MissionType::Guard)
    } else {
        let terrain = sim.map.resolved_terrain.as_ref();
        let exit = movement::building_exit_coordinate(
            ground_pose::position_world_coord(&factory.position),
            ty,
            || ground_pose::object_get_coords(factory, hot.status().on_bridge(), terrain),
        );
        let (x, y) = movement::coord_cell(exit);
        let Some(id) = [x, x.wrapping_add(1)].into_iter().find_map(|cx| {
            sim.substrate
                .occupancy
                .get(cx as u16, y as u16)?
                .iter_layer(MovementLayer::Ground)
                .find_map(|entry| {
                    let (unit, status) = sim.substrate.entities.get_with_status(entry.entity_id)?;
                    if unit.category() != EntityCategory::Unit
                        || unit.owner() != factory.owner()
                        || unit.seldom.tether.partner().is_some()
                    {
                        return None;
                    }
                    let height = movement::air_movement::current_fly_height(
                        unit,
                        status.on_bridge(),
                        terrain,
                    );
                    (0..=crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
                        .contains(&height)
                        .then_some(entry.entity_id)
                })
        }) else {
            return;
        };
        (id, RadioMessage::Hello, building, MissionType::Unload)
    };

    if sim.team_script_vm.team_of(unit).is_some() {
        crate::sim::teams::leave_team(
            sim.object_placement_scope_depth(),
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &mut *sim.team_script_vm,
            &sim.houses,
            &mut sim.trigger_runtime,
            unit,
            false,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    // Queue even if the link request failed. The next mission tick commences it.
    radio::transmit(
        sim,
        building,
        unit,
        message,
        RadioPayload::default(),
        rules,
        effects,
    );
    let _ = sim.mission_queue_exact(
        receiver,
        MissionId::from_known(next),
        0,
        sim.session.binary_frame(),
        &LiveReadyInputProvider { rules },
    );
}

#[cfg(all(test, tests_sim_production))]
#[path = "factory_ai_tests.rs"]
mod tests;
