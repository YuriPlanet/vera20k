//! Production views, economy queries and changed-output publication.
//!
//! Strip readiness queues mobile PLACE for its frame's event tail; it retains the
//! factory-held identity. Factory accounting settles in factory_lifecycle.

use crate::sim::world::FrameEffects;

use crate::rules::object_type::{ObjectCategory, ObjectType, clamp_initial_strength};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

use super::PRODUCTION_STEPS;
use super::factory::FactoryHolder;
use super::production_spawn::{
    ExitArm, dock_exit, exit_arm, held_naval_unit_coord, mark_war_factory_spawn_contact,
    naval_exit_cell,
};
use super::production_tech::production_category_for_object;
use super::production_types::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::ground_pose::set_object_z;
use crate::sim::movement::queue_navigation_list;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::building_operational_state_with_power;
use crate::sim::world::control_projection;
use crate::sim::world::encode_place_mobile_record;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_return_cell;
use crate::sim::world::lifecycle::begin_mark_entity_put;
use crate::sim::world::lifecycle::mark_building_cell_put;
use crate::sim::world::lifecycle::unmark_entity_remove;

/// `owner`'s Available_Money, by house name; 0 for a house that does not
/// exist.
pub fn credits_for_owner(sim: &Simulation, owner: &str) -> i32 {
    sim.interner.get(owner).map_or(0, |id| {
        crate::sim::credit_income::available_money(&sim.houses, id)
    })
}

/// `owner`'s house, created as a human house holding [`STARTING_CREDITS`]
/// when the test never made one.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) fn house_for_test<'a>(
    interner: &'a mut StringInterner,
    houses: &'a mut Houses,
    owner: &str,
) -> &'a mut crate::sim::house_state::HouseState {
    let key = interner.intern(owner);
    houses.get_or_register_for_test(key, || {
        crate::sim::house_state::HouseState::new(key, 0, None, true, STARTING_CREDITS, 10)
    })
}

pub fn power_balance_for_owner(sim: &Simulation, _rules: &RuleSet, owner: &str) -> (i32, i32) {
    // Read from cached PowerState (health-scaled output, full-rated drain).
    // Updated each tick by power_system::tick_power_states().
    let Some(owner_id) = sim.interner.get(owner) else {
        return (0, 0);
    };
    sim.power_states
        .get(&owner_id)
        .map(|state| state.effective_totals())
        .unwrap_or((0, 0))
}

/// The options the player's sidebar shows for `owner`, by category
/// ([`BuildOption::visible_in_sidebar`]).
pub fn build_options_for_owner(sim: &Simulation, rules: &RuleSet, owner: &str) -> Vec<BuildOption> {
    super::production_tech::all_build_options_for_owner(sim, rules, owner)
        .into_iter()
        .filter(BuildOption::visible_in_sidebar)
        .collect()
}

/// StripClass::AI6A8DC6 visits the local sidebar's retained Factory links.
/// HasChanged4C9C60 is consumed before IsComplete4CA130, in entry order; a
/// remote or absent strip never consumes that Factory's notification. Mobile
/// completion6A8EB8 emits the existing EventCtor_Place4C6AE0 raw record and
/// clears the visited cameo request6A8F42 even when OutList's128 slots are full.
/// The held identity stays with the receiver Event4C710B -> House4FB0E0.
pub fn publish_production_changes(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(owner) = control_projection(&sim.session, &sim.houses).local_command_house() else {
        return;
    };
    let published = sim
        .production
        .collect_published_completions(owner, effects.production_factories());
    for item in published {
        if item.first_completion
            && sim
                .interner
                .object_type_in_category(
                    item.type_id,
                    item.visit.category.object_category(),
                    rules,
                )
                .is_some_and(|object| object.category == crate::rules::object_type::ObjectCategory::Building)
        {
            sim.sound_events.emit(crate::sim::world::SimSoundEvent::BuildingComplete {
                owner,
                type_id: item.type_id,
            });
        }
        if let Some(stable_id) = item
            .entity_id
            .filter(|&stable_id| sim.substrate.entities.contains(stable_id))
            && let Some(entity) = sim.substrate.entities.get(stable_id)
            && entity.category().is_structure()
            && let Some(object_type) = entity_object_type(&sim.interner, entity, rules)
        {
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionBuildingReady {
                    owner,
                    category: production_category_for_object(object_type),
                    stable_id,
                },
            );
            continue;
        }
        let Some(record) = encode_place_mobile_record(
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            owner,
            item.visit.category,
            rules,
        ) else {
            continue;
        };
        let _ = sim.issue_local_command(crate::sim::command::CommandEnvelope::synchronized(
            record,
            sim.session.tick(),
        ));
        effects.clear_production_request(item.visit.category.build_type(item.visit.type_id));
    }
}

/// Supply an explicit local strip in headless owner fixtures. App production
/// uses its actual retained sidebar, never this registry-derived fixture.
#[cfg(any(test, feature = "test-support"))]
pub fn publish_production_changes_for_tests(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
) {
    let previous = sim.session.current_house();
    sim.session.set_current_house_for_test(Some(owner));
    let visits = sim.production.factories().strip_visits_for_test(owner);
    publish_production_changes(
        sim,
        rules,
        &mut FrameEffects::default().with_production_strip(&visits),
    );
    sim.session.set_current_house_for_test(previous);
}

/// Exercise the next frame's prefix publication and its event tail in focused owner tests,
/// without running unrelated world AI. The ordinary production runtime uses
/// publish_production_changes plus the world's existing scheduled tail.
#[cfg(any(test, feature = "test-support"))]
pub fn dispatch_production_changes_for_tests(sim: &mut Simulation, rules: &RuleSet) -> bool {
    let session = &mut sim.session;
    session.set_tick_for_test(session.tick().saturating_add(1));
    session.set_binary_frame_for_test(session.binary_frame().wrapping_add(1));
    let owners: Vec<_> = sim.houses.iter().map(|(&owner, _)| owner).collect();
    for owner in owners {
        publish_production_changes_for_tests(sim, rules, owner);
    }
    let due = sim.take_due_commands();
    sim.transfer_local_commands();
    let (_, spawned) = sim.apply_due_commands(
        &due,
        rules,
        sim.session.tick().saturating_add(1),
        &mut crate::sim::world::FrameEffects::default(),
    );
    spawned
}

/// NPatch bug-fix item 49 (#2954): the exit owner runs before native
/// Factory_AI's constructing gate, so a war factory still under construction
/// (`Building+534` is 0) emitted its finished vehicle into its own footprint.
/// Only a war factory is held; cloning vats, hospitals, armories, transports
/// and reinforcement exits keep every native admission.
pub(in crate::sim) fn npatch_holds_unfinished_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    producer: u64,
) -> bool {
    rules.holds_unfinished_war_factory_exit()
        && entities.get(producer).is_some_and(|entity| {
            entity.in_construction_bstate()
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.weapons_factory)
        })
}

/// Phobos `BuildingClass_ExitObject_InitialClonedHealth` (`0x443C81`,
/// `Ext/Building/Hooks.cpp:87..104` and `Utilities/GeneralUtils.cpp:66..72`):
/// a `Cloning=yes` building's exiting infantry starts with a random percentage
/// of its type `Strength`. Only Phobos games and InfantryClass targets apply
/// it; the percentage draw precedes the exit's later RNG users.
fn apply_phobos_cloned_initial_strength(
    entities: &mut EntityStore,
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    producer_type: &ObjectType,
    product_type: &ObjectType,
    stable_id: u64,
) {
    if !rules.phobos()
        || producer_type.category != ObjectCategory::Building
        || !producer_type.cloning
        || product_type.category != ObjectCategory::Infantry
    {
        return;
    }
    let range = producer_type.initial_strength_cloning;
    let percentage = if range.is_single() {
        range.low
    } else {
        // Phobos truncates both percentages toward zero with C++ double->int,
        // draws inclusively, then divides the integer by 100.0.
        let min = (range.low * 100.0) as i32;
        let max = (range.high * 100.0) as i32;
        f64::from(scenario_rng.next_range_i32_inclusive(min, max)) / 100.0
    };
    let health = product_type.strength;
    // Phobos: Math::clamp(static_cast<int>(health * percentage), 1, health).
    // Rust's float-to-int cast truncates in range and saturates out of range
    // instead of invoking native UB on custom values.
    let scaled = (f64::from(health) * percentage) as i32;
    let strength = clamp_initial_strength(scaled, health);
    if let Some((_, health)) = entities.get_mut_with_health(stable_id) {
        health.set(strength);
    }
    if let Some(estimated) = entities.estimated_health_mut(stable_id) {
        estimated.reset(strength);
    }
}

/// One non-cloneable, frame-local ticket from a successful original
/// delivery. Its owner consumes it only after the paid slot settles.
pub(super) struct MatchCloneTicket {
    owner: InternedId,
    type_id: InternedId,
    category: ProductionCategory,
    producer: u64,
    original: u64,
}

/// Paid completion adapter, separate from generic ExitObject. The old
/// holder must still name this fully paid, limbo product. Reinforcement,
/// native clone and script spawn exits cannot enter this path.
pub(super) fn exit_paid_product(
    sim: &mut Simulation, rules: &RuleSet, holder: FactoryHolder,
    producer_id:u64, stable_id:u64, exit_cell:(i16,i16),
    overlay_registry:Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects:&mut FrameEffects<'_>,
)->(crate::sim::ai_base_building::BuildingExit,Option<MatchCloneTicket>,Option<u64>) {
    use crate::sim::ai_base_building::BuildingExit;
    let original=match_clone_original(&sim.substrate.entities,&sim.interner,&sim.session,&sim.houses,
        &sim.production,rules,holder,producer_id,stable_id);
    #[cfg(any(test, feature = "test-support"))]
    if rules.match_cheat().is_some_and(|p|p.any_mobile_clones()) {
        match_clone_trace_airfield(sim,rules,producer_id,"paid-before-exit");
    }
    let (result, receiver)=exit_produced_object_with_receiver(sim,rules,producer_id,stable_id,exit_cell,overlay_registry,effects);
    #[cfg(any(test, feature = "test-support"))]
    if rules.match_cheat().is_some_and(|p|p.any_mobile_clones())
        && sim.substrate.entities.get(producer_id).and_then(|b|entity_object_type(&sim.interner,b,rules))
            .is_some_and(|ty|ty.helipad && ty.number_of_docks>1) {
        eprintln!("R26-B2b2-C1 paid ticket: product={stable_id} producer={producer_id} qualified={} exit={result:?} witness={}",
            original.is_some(),match_clone_delivery_witness(&sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),ProductionCategory::Aircraft,producer_id,stable_id));
        match_clone_trace_airfield(sim,rules,producer_id,"paid-after-exit");
    }
    let ticket=original.filter(|(_,_,category)|result==BuildingExit::Placed
        && match_clone_delivery_witness(&sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),*category,producer_id,stable_id))
        .map(|(owner,type_id,category)|MatchCloneTicket{owner,type_id,category,producer:producer_id,original:stable_id});
    // The receiver is an observation of the exact successful exit, not a new
    // factory selection or gameplay change. Keep the existing clone ticket.
    (result,ticket,receiver)
}

/// Called after the original holder's native Complete/Abandon/promote tail.
/// The ticket is consumed once and never persists across committed frames.
pub(super) fn finish_match_clone(
    sim:&mut Simulation,rules:&RuleSet,ticket:Option<MatchCloneTicket>,
    overlay_registry:Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects:&mut FrameEffects<'_>,
) {
    let Some(MatchCloneTicket{owner,type_id,category,producer,original})=ticket else{return;};
    if sim.production.factories().holders_insertion_ordered().any(|(_,factory)|
        factory.object().is_some_and(|object|object.entity_id==Some(original))) {
        return; // Native settlement did not release the original.
    }
    if sim.substrate.entities.get_with_status(original).is_some_and(|(entity,status)|
        entity.owner()==owner && entity.type_ref()==type_id && status.is_object_alive() && !status.in_limbo()) {
        deliver_match_mobile_clones(sim,rules,owner,type_id,category,producer,original,overlay_registry,effects);
    }
}

fn match_clone_owner_admits(interner:&StringInterner,session:&ScenarioSession,houses:&Houses,
    rules:&RuleSet,owner:InternedId)->bool {
    let Some(profile)=rules.match_cheat().filter(|p|p.any_mobile_clones()) else{return false;};
    session.is_offline_skirmish()
        && !rules.ares_form() && !rules.npatch()
        && houses.order().get(profile.seat()).copied()==Some(owner)
        && interner.resolve(owner)==profile.owner()
        && houses.get(&owner).is_some_and(|house|
            !house.is_defeated() && !house.multiplay_passive()
                && if profile.computer_mobile_clones() {
                    !house.is_human() && !house.bot_seat()
                        && !house.is_controlled_by_human(session.rule_policy())
                } else {
                    house.is_human() && house.is_controlled_by_human(session.rule_policy())
                })
}

fn match_clone_class_admits(rules:&RuleSet,obj:&crate::rules::object_type::ObjectType)->bool {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    let Some(profile)=rules.match_cheat() else{return false;};
    // No building or special transform provenance in this mobile slice.
    if obj.deploys_into.is_some() || obj.is_simple_deployer || obj.deploy_to_land {return false;}
    // Lifetime BuildLimit uses the native paid produced counter, not an
    // owned-object count. Until that distinct contract is implemented,
    // don't bypass it by adding copies with no paid completion receipt.
    if obj.build_limit<=0 && !(obj.category==crate::rules::object_type::ObjectCategory::Aircraft && obj.airport_bound) {
        return false;
    }
    let bit=match production_category_for_object(obj) {
        ProductionCategory::Vehicle=>P::CLONE_LAND,
        ProductionCategory::Infantry if !obj.vehicle_thief && !obj.jumpjet && !obj.teleporter=>P::CLONE_INFANTRY,
        ProductionCategory::Ship if rules.general.ice.naval_production_speed(obj)
            == crate::rules::locomotor_type::SpeedType::Float => P::CLONE_NAVAL,
        // Only aircraft accounted for by the native PadAircraft limit, with
        // explicit dock types. Unbound aircraft qualification is deferred.
        ProductionCategory::Aircraft if obj.airport_bound && !obj.dock.is_empty()
            && rules.general.pad_aircraft_types.iter().any(|name|name.eq_ignore_ascii_case(&obj.id))=>P::CLONE_AIRCRAFT,
        _=>return false,
    };
    profile.mobile_clone_mask() & bit !=0
}

fn match_clone_factory_admits(obj:&crate::rules::object_type::ObjectType,
    factory:&crate::rules::object_type::ObjectType)->bool {
    let category=production_category_for_object(obj);
    if factory.cloning || factory.hospital || factory.armory() || factory.refinery || factory.weeder
        || super::routing::factory_category_for_building(factory)!=Some(category) {return false;}
    match category {
        ProductionCategory::Vehicle=>exit_arm(factory)==ExitArm::Land,
        ProductionCategory::Infantry=>exit_arm(factory)==ExitArm::Infantry,
        ProductionCategory::Ship=>exit_arm(factory)==ExitArm::Naval,
        ProductionCategory::Aircraft=>factory.helipad && factory.number_of_docks>0
            && obj.dock.iter().any(|name|name.eq_ignore_ascii_case(&factory.id)),
        _=>false,
    }
}

fn match_clone_delivery_witness(entities:&EntityStore,terrain:Option<&ResolvedTerrainGrid>,
    category:ProductionCategory,producer_id:u64,product:u64)->bool {
    let Some((entity,status))=entities.get_with_status(product) else{return false;};
    if status.in_limbo() || !status.is_object_alive() {return false;}
    if category==ProductionCategory::Ship {
        // Naval exit has no radio handoff. Its synchronous arm has no
        // alternate receiver; require the actual product to be on water.
        return (entity.position.rx(),entity.position.ry())!=(0,0)
            && terrain.and_then(|t|t.cell(entity.position.rx(),entity.position.ry()))
            .is_some_and(|cell|cell.land_type==crate::rules::terrain_rules::LandType::Water.as_index());
    }
    entity.has_live_contact_with(producer_id)
}

fn match_clone_original(entities:&EntityStore,interner:&StringInterner,session:&ScenarioSession,
    houses:&Houses,production:&ProductionState,rules:&RuleSet,holder:FactoryHolder,
    producer:u64,product:u64)->Option<(InternedId,InternedId,ProductionCategory)> {
    use crate::sim::mission::MissionType;
    let factory=production.factories().factory(holder)?;
    let owner=factory.owner();
    if !match_clone_owner_admits(interner,session,houses,rules,owner)
        || rules.match_cheat().is_some_and(|p|p.computer_mobile_clones()) && holder!=FactoryHolder::Building(producer)
        || factory.progress()!=PRODUCTION_STEPS || factory.balance()!=0
        || factory.object()?.entity_id!=Some(product) {return None;}
    let (entity,status)=entities.get_with_status(product)?;
    if entity.owner()!=owner || !status.in_limbo() || entities.production_start_price(product)<=0 {return None;}
    let obj=entity_object_type(interner,entity,rules)?;
    let category=production_category_for_object(obj);
    if factory.category()!=category || !match_clone_class_admits(rules,obj) {return None;}
    let (building,hot)=entities.get_with_hot(producer)?;
    if building.owner()!=owner || hot.status().in_limbo() || !hot.status().is_object_alive()
        || hot.mission().effective().known()==Some(MissionType::Unload)
        || hot.mission().queued().known()==Some(MissionType::Unload)
        || !match_clone_factory_admits(obj,entity_object_type(interner,building,rules)?)
    {return None;}
    Some((owner,entity.type_ref(),category))
}

/// Only the native HELLO slot selector owns pad assignment. With existing
/// aircraft contacts, require a real free slot and unambiguous pad geometry.
/// The stock aircraft exit first reveals at GetDockCoord's unlinked centre,
/// then HELLO selects the pad and the native receiver moves it there.
/// Refuse if another live aircraft occupies either of those XY positions.
/// Do not reserve a slot or synthesize radio links in the clone layer.
fn match_clone_dock_room(entities:&EntityStore,terrain:Option<&ResolvedTerrainGrid>,building:&crate::sim::game_entity::GameEntity,
    factory:&crate::rules::object_type::ObjectType,category:ProductionCategory)->bool {
    let contacts=&building.seldom.radio_contacts;
    if contacts.is_empty() {return true;}
    if category!=ProductionCategory::Aircraft || factory.number_of_docks<=1 {return false;}
    let Some(slot)=contacts.first_free() else{return false;};
    let count=factory.number_of_docks as usize;
    if slot>=count || contacts.capacity()!=count || factory.pads.len()<count {return false;}
    let Some(pad)=factory.pads.get(slot) else{return false;};
    let (dx,dy,_)=pad.lepton_offset;
    if (dx,dy)==(0,0) {return false;}
    for (index,other) in factory.pads.iter().take(count).enumerate() {
        let (ox,oy,_)=other.lepton_offset;
        if index!=slot && (ox,oy)==(dx,dy) {return false;}
    }
    if !contacts.iter_live().all(|id|entities.get_with_status(id)
        .is_some_and(|(e,status)|e.category().is_aircraft()
            && e.owner()==building.owner() && status.is_object_alive() && !status.in_limbo()
            && e.has_live_contact_with(building.stable_id()))) {return false;}
    let center=crate::sim::movement::ground_pose::object_get_coords(building,
        entities.on_bridge(building.stable_id()),terrain);
    let target=(center.x.wrapping_add(dx),center.y.wrapping_add(dy));
    // XY, not merely cell identity: native aircraft pads have subcell offsets.
    !entities.values().any(|e| {
        if !e.category().is_aircraft() {return false;}
        entities.get_with_status(e.stable_id()).is_some_and(|(_,status)| {
            if status.in_limbo() || !status.is_object_alive() {return false;}
            let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),terrain);
            (p.x,p.y)==(center.x,center.y) || (p.x,p.y)==target
        })
    })
}

/// Diagnostic reads for the new multi-dock path. These do not modify
/// mission, radio links, ownership, coordinates or production records.
#[cfg(any(test, feature = "test-support"))]
fn match_clone_trace_airfield(sim:&Simulation,rules:&RuleSet,id:u64,stage:&str) {
    let Some((building,hot))=sim.substrate.entities.get_with_hot(id) else{return;};
    let Some(ty)=entity_object_type(&sim.interner,building,rules) else{return;};
    if !ty.helipad || ty.number_of_docks<=1 {return;}
    let contacts=&building.seldom.radio_contacts;
    let pads:Vec<_>=ty.pads.iter().map(|p|p.lepton_offset).collect();
    let slots:Vec<_>=(0..contacts.capacity()).map(|i|contacts.slot(i)).collect();
    let center=crate::sim::movement::ground_pose::object_get_coords(
        building,hot.status().on_bridge(),sim.map.resolved_terrain.as_ref());
    use crate::sim::mission::MissionType;
    let mission_ok=hot.mission().effective().known()==Some(MissionType::Guard)
        && hot.mission().queued().known()!=Some(MissionType::Unload);
    let room=match_clone_dock_room(&sim.substrate.entities,
                            sim.map.resolved_terrain.as_ref(),building,ty,ProductionCategory::Aircraft);
    let operational=building_operational_state_with_power(&sim.substrate.entities,&sim.interner,
        &sim.power_states,sim.session.binary_frame(),id,rules,true);
    let building_holder=sim.production.factories().building_factory(id).is_some();
    let player_holder=sim.production.factories().factory(FactoryHolder::PlayerBuilding(id,ProductionCategory::Aircraft)).is_some();
    eprintln!("R26-B2b2-C1 clone gate: stage={stage} frame={} factory={id} mission={} queued={} mission_ok={mission_ok} room={room} operational={operational:?} hp={} limbo={} offline={} warped={} holders={building_holder}/{player_holder} center=({},{},{}) slots={slots:?} pads={pads:?} first_free={:?}",
        sim.session.binary_frame(),hot.mission().effective().raw(),hot.mission().queued().raw(),
        hot.health().current(),hot.status().in_limbo(),hot.status().is_offline(),hot.status().is_warped_out(),
        center.x,center.y,center.z,contacts.first_free());
    for e in sim.substrate.entities.values() {
        if !e.category().is_aircraft() {continue;}
        if let Some((_,status))=sim.substrate.entities.get_with_status(e.stable_id()) {
            let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.map.resolved_terrain.as_ref());
            eprintln!("R26-B2b2-C1 gate aircraft: id={} free={} alive={} limbo={} xyz=({},{},{}) owner_match={} reciprocal={}",
                e.stable_id(),sim.substrate.entities.is_match_free_clone(e.stable_id()),status.is_object_alive(),status.in_limbo(),p.x,p.y,p.z,
                e.owner()==building.owner(),e.has_live_contact_with(id));
        }
    }
}

fn deliver_match_mobile_clones(
    sim:&mut Simulation,rules:&RuleSet,owner:InternedId,type_id:InternedId,category:ProductionCategory,
    producer:u64,original:u64,
    overlay_registry:Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects:&mut FrameEffects<'_>,
) {
    use crate::sim::ai_base_building::BuildingExit;
    use crate::sim::mission::MissionType;
    if !match_clone_owner_admits(&sim.interner,&sim.session,&sim.houses,rules,owner) {return;}
    let Some(obj)=sim.interner.object_type_in_category(type_id,category.object_category(),rules) else{return;};
    if !match_clone_class_admits(rules,obj) {return;}
    let eligible=|sim:&Simulation|{
        super::can_build::available_factories(
            &sim.substrate.entities,&sim.interner,&sim.type_tech_levels,&sim.production,
            &sim.session,&sim.debug_tools,&sim.houses,&sim.trigger_runtime,&sim.ext_modules,
            rules,owner,obj,false,true,false)
    };
    // Stable-ID ordering is independent of UI selection and hash maps.
    // Capture the roster once; recheck admission after every native exit.
    let mut candidates=eligible(sim);
    candidates.sort_unstable();
    candidates.dedup();
    #[cfg(any(test, feature = "test-support"))]
    if category==ProductionCategory::Aircraft {
        eprintln!("R26-B2b2-C1 clone roster: original={original} producer={producer} candidates={candidates:?}");
    }
    for source in candidates {
        if !match_clone_owner_admits(&sim.interner,&sim.session,&sim.houses,rules,owner) {break;}
        if source==producer {continue;}
        #[cfg(any(test, feature = "test-support"))]
        if category==ProductionCategory::Aircraft {
            match_clone_trace_airfield(sim,rules,source,"clone-before-admission");
        }
        if !eligible(sim).contains(&source) {continue;}
        if super::can_build::can_build(&sim.substrate.entities,&sim.interner,
            &sim.type_tech_levels,&sim.production,&sim.session,&sim.debug_tools,
            &sim.houses,&sim.trigger_runtime,&sim.ext_modules,rules,owner,obj,false,true)
            !=super::can_build::CanBuild::Yes {
            #[cfg(any(test, feature = "test-support"))]
            if category==ProductionCategory::Aircraft {
                eprintln!("R26-B2b2-C1 clone refused: original={original} factory={source} CanBuild");
            }
            break;
        }
        // No paid holder or queued work is replaced or consumed. A busy
        // door receives no free product and is never retried. Native
        // ExitObject's alternate path is avoided by the idle mission gate.
        let free=|sim:&Simulation|sim.substrate.entities.get_with_hot(source).is_some_and(|(building,hot)| {
            building.owner()==owner
                && hot.health().current()>0 && !hot.status().in_limbo()
                && hot.status().is_object_alive() && !hot.status().is_warped_out()
                && !hot.status().is_offline()
                && hot.mission().effective().known()==Some(MissionType::Guard)
                && hot.mission().queued().known()!=Some(MissionType::Unload)
                && entity_object_type(&sim.interner,building,rules).is_some_and(|ty|
                    match_clone_factory_admits(obj,ty)
                        && match_clone_dock_room(&sim.substrate.entities,
                            sim.map.resolved_terrain.as_ref(),building,ty,category))
        }) && sim.production.factories().building_factory(source).is_none()
            && sim.production.factories().factory(FactoryHolder::PlayerBuilding(source,category)).is_none()
            && building_operational_state_with_power(&sim.substrate.entities,&sim.interner,
                &sim.power_states,sim.session.binary_frame(),source,rules,true)==Some(true);
        if !free(sim) {
            #[cfg(any(test, feature = "test-support"))]
            if category==ProductionCategory::Aircraft {
                eprintln!("R26-B2b2-C1 clone refused: original={original} factory={source} busy_or_ineligible");
            }
            log::info!(target:"match_cheat","R26-B2a clone skip original={original} factory={source} busy_or_ineligible");
            continue;
        }
        // The same native constructor + ExitObject + scalar disposal used
        // by existing Ares cloning. No naked spawn, no credit mutation,
        // no Factory record and no recursive paid completion call.
        let Some(copy)=sim.construct_resolved_object_limbo_at_height(obj,owner,0,0,0,0,rules,effects) else{
            #[cfg(any(test, feature = "test-support"))]
            if category==ProductionCategory::Aircraft {
                eprintln!("R26-B2b2-C1 clone refused: original={original} factory={source} constructor");
            }
            continue;
        };
        sim.substrate.entities.record_match_free_clone(copy);
        if !match_clone_owner_admits(&sim.interner,&sim.session,&sim.houses,rules,owner) || !free(sim) {
            #[cfg(any(test, feature = "test-support"))]
            if category==ProductionCategory::Aircraft {
                eprintln!("R26-B2b2-C1 clone refused: original={original} factory={source} copy={copy} changed_during_constructor");
                match_clone_trace_airfield(sim,rules,source,"clone-after-constructor");
            }
            let _=sim.discard_constructed_limbo(copy,rules,effects);
            log::info!(target:"match_cheat","R26-B2a clone skip original={original} factory={source} changed_during_constructor");
            continue;
        }
        let result=exit_produced_object(sim,rules,source,copy,(0,0),overlay_registry,effects);
        #[cfg(any(test, feature = "test-support"))]
        if category==ProductionCategory::Aircraft {
            eprintln!("R26-B2b2-C1 clone exit: original={original} factory={source} copy={copy} native={result:?}");
            match_clone_trace_airfield(sim,rules,source,"clone-after-exit");
        }
        if result==BuildingExit::Placed {
            if matches!(rules.match_cheat(),Some(p) if p.computer_mobile_clones()) {
                sim.note_mission_spawned_entities();
            }
            log::info!(target:"match_cheat","R26-B2a clone delivered original={original} factory={source} copy={copy} price=0 category={category:?}");
        } else {
            let _=sim.discard_constructed_limbo(copy,rules,effects);
            log::info!(target:"match_cheat","R26-B2a clone refused original={original} factory={source} copy={copy} result={result:?}");
        }
    }
}

/// BuildingClass::ExitObject_Main443C60 for one retained object.
/// Human House PLACE and AI Building::Factory_AI use this same exit owner;
/// their refund/retry/release policies remain with their respective callers.
/// A Building or Aircraft takes its own class's arm; a Unit or Infantry the
/// arm its producer's type picks ([`exit_arm`]).
pub fn exit_produced_object(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    exit_cell: (i16, i16),
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    exit_produced_object_with_receiver(sim, rules, producer_id, stable_id, exit_cell, overlay_registry, effects).0
}

/// Exact receiver of a successful physical exit. A busy land factory can
/// delegate to another building; only that recursive receiver is the witness.
/// Failed/TryLater exits never supply a producer. No state, RNG or order
/// selection is added by this observation.
pub(super) fn exit_produced_object_with_receiver(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    exit_cell: (i16, i16),
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> (crate::sim::ai_base_building::BuildingExit, Option<u64>) {
    let mut redirected = None;
    let result = exit_produced_object_inner(sim, rules, producer_id, stable_id, exit_cell,
        overlay_registry, effects, &mut redirected);
    let receiver = if result == crate::sim::ai_base_building::BuildingExit::Placed {
        redirected.or(Some(producer_id))
    } else { None };
    (result, receiver)
}

fn exit_produced_object_inner(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    exit_cell: (i16, i16),
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    redirected: &mut Option<u64>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::{self, BuildingExit};
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    // NPatch item 49 (#2954): an unfinished war factory holds its finished
    // vehicle instead of emitting it. The caller's retry policy keeps it.
    if npatch_holds_unfinished_factory(&sim.substrate.entities, &sim.interner, rules, producer_id) {
        return BuildingExit::TryLater;
    }
    // Non-waking column read, captured before the hand-out below.
    let match_free_copy = rules.match_cheat().is_some_and(|p|p.any_mobile_clones())
        && sim.substrate.entities.is_match_free_clone(stable_id);
    let Some((entity, status)) = sim.substrate.entities.get_mut_with_status(stable_id) else {
        return BuildingExit::Failed;
    };
    // Exit443C81 sets Techno+3D5 before RTTI, admission or Unlimbo.
    status.in_playfield_mut().enter();
    let product_type_id = entity.type_ref();
    let product_category = entity.category();
    let Some(product_type) =
        sim.interner
            .object_type_in_category(product_type_id, product_category.into(), rules)
    else {
        return BuildingExit::Failed;
    };
    // The native RTTI6 jump-table arm delegates to the existing building
    // exit owner. Human sentinel-cell PLACE and AI Factory_AI share this
    // dispatch instead of copying either class's exit path.
    if product_type.category == crate::rules::object_type::ObjectCategory::Building {
        return ai_base_building::exit_building(
            sim,
            rules,
            producer_id,
            stable_id,
            overlay_registry,
            effects,
        );
    }
    let Some((owner_id, producer_type)) =
        sim.substrate
            .entities
            .get(producer_id)
            .and_then(|producer| {
                entity_object_type(&sim.interner, producer, rules)
                    .map(|object| (producer.owner(), object))
            })
    else {
        return BuildingExit::Failed;
    };
    // Phobos `BuildingClass_ExitObject_InitialClonedHealth` (`0x443C81`,
    // `Ext/Building/Hooks.cpp:87..104`): runs at this point of the exit,
    // before the Factory/AI accounting that follows.
    apply_phobos_cloned_initial_strength(
        &mut sim.substrate.entities,
        &mut sim.scenario_rng,
        rules,
        producer_type,
        product_type,
        stable_id,
    );
    // NPSE 2.0 Exit_Object C33940..C33998 reads the producer's Naval,
    // unlike capped starts and abandonment, which read the product's type.
    let Some(kind) = UnitChoiceKind::of(product_type.category, producer_type.naval, rules.npatch())
    else {
        return BuildingExit::Failed;
    };
    //444096..4440D7 skips FreeRadio65ADC0 for Hospital, Armory and WeaponsFactory.
    //The direct4440BC call accepts any NULL contact slot; stock GAPILE has1.
    // Ordinary barracks return1 while occupied; land war factories reach
    // their own native busy/alternate-receiver arm instead.
    if product_type.category != crate::rules::object_type::ObjectCategory::Aircraft
        && !producer_type.hospital
        && !producer_type.armory()
        && !producer_type.weapons_factory
        && sim
            .substrate
            .entities
            .get(producer_id)
            .is_some_and(|producer| producer.seldom.radio_contacts.first_free().is_none())
    {
        return BuildingExit::TryLater;
    }
    //443CBC/4440FB use the producer's House, even when a reinforcement
    //belongs to another House. Hospital/Armory skip this Unit/Infantry
    //prelude (4440DD..444137); the earlier Aircraft arm always runs it.
    // A match copy has no paid holder or AI choice to settle. Execute the
    // native physical arm, not a second paid-production prefix.
    if !match_free_copy && (kind == UnitChoiceKind::Aircraft || !producer_type.hospital && !producer_type.armory()) {
        ai_base_building::economy_state_machine(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &sim.power_states,
            rules,
            owner_id,
            false,
        );
        if let Some(house) = sim.houses.get_mut(&owner_id) {
            house.ai_unit_choices_mut().clear(kind);
            // `BuildingClass_KickOutUnit_UnitType/InfantryType/AircraftType`
            // (`0x444119`, `0x444131`, `0x443CCA`) clears the house's factory
            // slot at this prefix, before FreeRadio and placement retries can
            // leave the product held. Ares (`10024DC0`, `10024DA0`,
            // `10024D60`) clears it whoever holds it, a Unit's by its own
            // `Naval=`; Phobos only while it names this producer.
            if rules.serial_ai_queues_act() {
                let slot = crate::sim::ai_base_building::AiFactorySlot::for_product(
                    product_type.category,
                    product_type.naval,
                );
                house.ai_production_mut().set_parallel_factory(slot, None);
            } else if rules.parallel_ai_queues_act() {
                let slot = crate::sim::ai_base_building::AiFactorySlot::for_product(
                    product_type.category,
                    producer_type.naval,
                );
                house
                    .ai_production_mut()
                    .clear_parallel_factory(slot, producer_id);
            }
            // NPSE 2.0 C2EF95 (aircraft), C3395E/C3397F (vehicle),
            // C2F184 (infantry): release at this prefix, before later
            // placement/FreeRadio retries can leave the object held.
            if rules.npatch() {
                house
                    .ai_production_mut()
                    .release_parallel(product_type.category, producer_type.naval);
            }
        }
    }
    if kind == UnitChoiceKind::Aircraft {
        let airport_bound = product_type.airport_bound;
        return exit_aircraft(
            sim,
            rules,
            producer_id,
            stable_id,
            airport_bound,
            overlay_registry,
            effects,
        );
    }
    match exit_arm(producer_type) {
        ExitArm::Refinery => {
            if kind == UnitChoiceKind::Infantry {
                //444EF8..444F16: a non-Unit scatters with the empty
                //coordinate, forced=1/noKidding=0, then returns0. Its caller
                //owns deletion; constructor and Scatter RNG stay spent.
                if let Err(error) = sim.scatter(
                    stable_id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                    rules,
                    overlay_registry,
                    effects,
                ) {
                    log::warn!("refinery exit Scatter for {stable_id}: {error}");
                }
            }
            //RESIDUAL: the Unit arm444DF4..444EF5 places at GetCoords Cell
            //plus the native SW/S offsets, facing0xA0, then queues Harvest;
            //it also returns0. Ordinary retail producing factories have no
            //Refinery/Weeder flag. The reinforcement route admits Infantry
            //only, so it uses the complete non-Unit arm above. GAREFN/NAREFN
            //themselves do have retail Refinery=yes.
            BuildingExit::Failed
        }
        ExitArm::Naval => exit_naval(
            sim,
            rules,
            producer_id,
            stable_id,
            rules.general.ice.naval_production_speed(product_type),
            match_free_copy,
            overlay_registry,
            effects,
        ),
        ExitArm::Land => exit_land(
            sim,
            rules,
            producer_id,
            stable_id,
            overlay_registry,
            effects,
            redirected,
        ),
        arm @ (ExitArm::Infantry | ExitArm::Generic) => exit_at_dock(
            sim,
            rules,
            arm,
            producer_id,
            stable_id,
            exit_cell,
            product_type,
            match_free_copy,
            overlay_registry,
            effects,
        ),
    }
}

/// ExitObject's naval arm (`0x00444175..0x00444492`): an uncontacted yard
/// requests deferred Unload before finding an exit, then successful Unlimbo
/// and rally assignment end with Mark(0), Cell center SetLocation, Mark(1).
/// Original execution on stock GAYARD/DEST and its deferred animation cleanup:
/// `tools/sidebar_oracle/factory_naval_output.md` (gamemd).
fn exit_naval(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    speed_type: crate::rules::locomotor_type::SpeedType,
    match_free_copy: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    // 444175/65AE30 scans every actual radio slot. This request precedes
    // FNPC and Unlimbo, so even a refused delivery leaves it queued.
    if sim
        .substrate
        .entities
        .get(producer_id)
        .is_some_and(|producer| producer.seldom.radio_contacts.is_empty())
    {
        let _ = sim.mission_queue_exact(
            producer_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Unload),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }
    let Some(cell) = naval_exit_cell(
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
        producer_id,
        speed_type,
    ) else {
        return BuildingExit::Failed;
    };
    // The native no-nearby-cell fallback is (0,0). A free copy must
    // not interpret that sentinel or dry land as a real naval exit.
    if match_free_copy && (cell==(0,0) || !sim.map.resolved_terrain.as_ref()
        .and_then(|terrain|terrain.cell(cell.0,cell.1))
        .is_some_and(|cell|cell.land_type==crate::rules::terrain_rules::LandType::Water.as_index())) {
        return BuildingExit::Failed;
    }
    let coord = held_naval_unit_coord(&sim.map, cell);
    let Some(spawned) = sim.reveal_constructed_object_at_coord_with_overlay_context(
        stable_id,
        coord,
        0x40,
        crate::sim::world::PlacementEvidence::EvaluateMark,
        rules,
        overlay_registry,
        effects,
    ) else {
        return BuildingExit::Failed;
    };
    // Ares BuildingClass_KickOutUnit_Clone_NavalUnit (hook 0x0044441A ->
    // 10041590) clones before the rally, inside the current scope.
    if rules.ares_form() {
        kick_out_ares_clones(sim, rules, producer_id, spawned, overlay_registry, effects);
    }
    // 0x0044441A..0x00444439: with a rally (the producer's ArchiveTarget,
    // `+0x218`) the arm calls the class setter Assign_Destination(rally, 1)
    // (vt+0x480), then Queue_Mission(Move, 0) (vt+0x1E8).
    let rally = sim
        .substrate
        .entities
        .get(producer_id)
        .and_then(|producer| producer.rally_cell());
    if let Some((tx, ty)) = rally {
        if let Err(cause) = sim.assign_destination_represented(
            spawned,
            Some(crate::sim::components::NavTargetRef::cell(tx, ty)),
            rules,
            effects,
        ) {
            log::warn!("Rally destination {spawned}: {cause}");
        }
        let _ = sim.mission_queue_exact(
            spawned,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }
    // 44443F..44447A: the explicit outer marks repeat Cell list/raw
    // occupation effects, even though Unlimbo already placed this ship.
    sim.foot_mark_remove(spawned, rules, overlay_registry);
    let coord = crate::sim::movement::target_cell_coord(
        cell.0,
        cell.1,
        sim.map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    );
    sim.foot_set_location_marked(spawned, coord, rules, overlay_registry);
    sim.foot_mark_put(spawned, rules, overlay_registry);
    BuildingExit::Placed
}

/// ExitObject's land arm (`0x00444492..0x004445F6`): Unlimbo at the
/// producer's ExitCoord, then HELLO and TETHER from the producer and its
/// Unload. Unit PerCell takes the object on when it clears the producer
/// (`movement::per_cell`).
fn exit_land(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    redirected: &mut Option<u64>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    let Some(producer) = sim.substrate.entities.get(producer_id) else {
        return BuildingExit::Failed;
    };
    let producer_type = producer.type_ref();
    let producer_owner = producer.owner();
    let archive = producer.archive_target();
    //444492/70C610 publishes Techno+218 before the busy test and Unlimbo.
    //A refused alternate also publishes its own archive through this same
    //entry. Unit PerCell consumes the retained value after clearance.
    sim.substrate
        .entities
        .get_mut(stable_id)
        .expect("held product remains live")
        .set_archive_target(archive);
    // Phobos hook `0x004444A0` treats a factory still being built as busy.
    let mission = sim
        .substrate
        .entities
        .mission(producer_id)
        .expect("the producer remains live");
    let busy = mission.effective().known() == Some(crate::sim::mission::MissionType::Unload)
        || rules.phobos() && mission.is_construction();
    if busy {
        //4444B3..44451F walks the selected producer's House+68 in order:
        //identical BuildingType, another receiver, effective Guard5 and
        //Building+524 NULL. It calls the first eligible receiver once;
        //its return does not trigger a search for another receiver.
        // Ares 3.0 BuildingClass_KickOutUnit_FindAlternateKickout (100415E0,
        // hook 0x4444E2) replaces the type match: the receiver's type has
        // the producer's `Factory=` and `Naval=` and the product
        // `CanBeBuiltAt` it.
        let ares_types = if rules.ares_form() {
            let producer = sim.object_type(producer_type, rules);
            let product = sim
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| sim.object_type(entity.type_ref(), rules));
            let (Some(producer), Some(product)) = (producer, product) else {
                return BuildingExit::Failed;
            };
            Some((producer, product))
        } else {
            None
        };
        let admits_type = |candidate: &crate::sim::game_entity::GameEntity| match ares_types {
            Some((producer_object, product_object)) => sim
                .object_type(candidate.type_ref(), rules)
                .is_some_and(|object| {
                    object.factory_type() == producer_object.factory_type()
                        && object.naval == producer_object.naval
                        && super::can_build::ares_can_be_built_at(rules, product_object, object)
                }),
            None => candidate.type_ref() == producer_type,
        };
        let Some(house) = sim.houses.get(&producer_owner) else {
            return BuildingExit::Failed;
        };
        let Some(alternate_id) = house
            .base_projection()
            .buildings()
            .iter()
            .copied()
            .find(|&id| {
                sim.substrate
                    .entities
                    .get_with_hot(id)
                    .is_some_and(|(candidate, hot)| {
                        admits_type(candidate)
                            && id != producer_id
                            && hot.mission().effective().known()
                                == Some(crate::sim::mission::MissionType::Guard)
                            && sim.production.factories().building_factory(id).is_none()
                    })
            })
        else {
            return BuildingExit::TryLater;
        };
        //44451F..444552 lends and restores the existing +524 attachment.
        //A player's held object lives in the House slot, so its producer's
        //+524 can be NULL. Do not move that House factory to a building.
        let attached = sim
            .production
            .factories()
            .building_factory(producer_id)
            .is_some();
        if attached
            && !sim
                .production
                .edit_factories()
                .transfer_building_factory_attachment(producer_id, alternate_id)
        {
            return BuildingExit::Failed;
        }
        let (result, receiver) = exit_produced_object_with_receiver(
            sim,
            rules,
            alternate_id,
            stable_id,
            //444535 offers the native empty Cell to the alternate.
            (0, 0),
            overlay_registry,
            effects,
        );
        if attached {
            assert!(
                sim.production
                    .edit_factories()
                    .transfer_building_factory_attachment(alternate_id, producer_id),
                "ExitObject must restore its lent factory attachment"
            );
        }
        *redirected = receiver;
        return result;
    }
    let (producer, producer_status) = sim
        .substrate
        .entities
        .get_with_status(producer_id)
        .expect("the producer remains live");
    let coord = crate::sim::movement::building_exit_coordinate(
        crate::sim::movement::ground_pose::position_world_coord(&producer.position),
        sim.interner
            .object_type_in_category(producer.type_ref(), producer.category().into(), rules)
            .expect("the producer has a type"),
        || {
            crate::sim::movement::ground_pose::object_get_coords(
                producer,
                producer_status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            )
        },
    );
    let bracket = sim.object_placement_scope.open();
    let placed = 'placement: {
        let Some(spawned) = sim.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            64,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        ) else {
            break 'placement None;
        };
        // The native successful suffix44459F..4445C9 re-marks around the
        // second coordinate write. Use the shared Mark/SetLocation owners.
        let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
        unmark_entity_remove(
            sim.playfield_bounds(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.lifecycle_test_events,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &mut sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            sim.map.bridge_state.as_ref(),
            &mut sim.map.overlay_grid,
            spawned,
            context.reborrow(),
        );
        crate::sim::movement::ground_pose::foot_set_location(
            &mut sim.substrate.entities,
            spawned,
            coord,
            rules,
            &sim.interner,
        );
        // Test composite: `Simulation::mark_entity_put`.
        if let crate::sim::world::lifecycle::MarkPut::Building(put) = begin_mark_entity_put(
            sim.playfield_bounds(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.object_placement_scope,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.map,
            &mut sim.power_states,
            &sim.trigger_runtime,
            spawned,
            context.reborrow(),
        ) {
            for index in 0..put.linked_cell_count() {
                mark_building_cell_put(
                    &mut sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &sim.object_placement_scope,
                    &sim.fog,
                    &mut sim.houses,
                    &sim.map,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    spawned,
                    &put,
                    index,
                    context.reborrow(),
                );
                sim.apply_call_follow_ups(context.rules(), context.effects());
            }
            let _ = sim.finish_building_put(spawned, put, context);
        }
        mark_war_factory_spawn_contact(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            producer_id,
            spawned,
            rules,
        );
        //4445F0 queues producer Unload16. Its existing Building mission
        //owner opens the shared Door and forces the native exit track.
        let _ = sim.mission_queue_exact(
            producer_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Unload),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        // Ares BuildingClass_KickOutUnit_Clone_NonNavalUnit (hook
        // 0x004445F6 -> 100415B0) clones outside the A8E7AC scope, then
        // resumes at the common return 0x00444971.
        if rules.ares_form() {
            let suspended = sim.object_placement_scope.suspend();
            {
                kick_out_ares_clones(sim, rules, producer_id, spawned, overlay_registry, effects);
            }
            sim.object_placement_scope.resume(suspended);
        }
        Some(spawned)
    };
    sim.object_placement_scope.close(bracket);
    if placed.is_some() {
        BuildingExit::Placed
    } else {
        BuildingExit::Failed
    }
}

/// ExitObject's Infantry (`0x0044498E..0x00444DDF`) and generic
/// (`0x00444638..0x00444984`) arms: Unlimbo at the producer's [`dock_exit`],
/// then each arm's tail. ExitObject's placement scope (A8E7AC) stays
/// incremented through the tail, until the common return (`0x00444971`,
/// also `0x00444EDE` on refusal).
fn exit_at_dock(
    sim: &mut Simulation,
    rules: &RuleSet,
    arm: ExitArm,
    producer_id: u64,
    stable_id: u64,
    exit_cell: (i16, i16),
    product_type: &crate::rules::object_type::ObjectType,
    match_free_copy: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    if arm == ExitArm::Infantry {
        // 44498E..999 precedes GetDock, including its refusal path.
        let archive = sim
            .substrate
            .entities
            .get(producer_id)
            .and_then(|producer| producer.archive_target());
        if let Some(entity) = sim.substrate.entities.get_mut(stable_id) {
            entity.set_archive_target(archive);
        }
    }
    let offered = if arm == ExitArm::Generic {
        exit_cell
    } else {
        (0, 0)
    };
    let Some(exit) = dock_exit(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        rules,
        arm,
        producer_id,
        stable_id,
        offered,
    ) else {
        return BuildingExit::Failed;
    };
    // Ares BuildingClass_KickOutUnit_PreventClone (hook 0x004449DF ->
    // 10041690) jumps past this loop to 0x00444A53; its clones come from
    // `kick_out_ares_clones` in the tail.
    // A paid original retains stock Cloning Vat behavior. A new free
    // barracks copy must never produce another native Vat copy.
    if !match_free_copy && !rules.ares_form() && arm == ExitArm::Infantry {
        // The coordinate and facing `dock_exit` derived read only the
        // producer and the dock Cell (`0x00444A53..0x00444C7C`), which the
        // copies' exits leave unchanged.
        exit_cloning_vat_copies(
            sim,
            rules,
            producer_id,
            product_type,
            overlay_registry,
            effects,
        );
    }
    let bracket = sim.object_placement_scope.open();
    let placed = 'placement: {
        let Some(spawned) = sim.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            exit.coordinate,
            exit.facing,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        ) else {
            break 'placement None;
        };
        if arm == ExitArm::Infantry {
            infantry_exit_tail(
                sim,
                rules,
                producer_id,
                spawned,
                exit.cell,
                product_type,
                overlay_registry,
                effects,
            );
            sim.apply_call_follow_ups(rules, effects);
        } else {
            generic_exit_tail(sim, rules, producer_id, spawned, exit.cell, effects);
        }
        Some(spawned)
    };
    sim.object_placement_scope.close(bracket);
    if placed.is_some() {
        BuildingExit::Placed
    } else {
        BuildingExit::Failed
    }
}

fn ares_clone_type<'r>(rules: &'r RuleSet, product: &'r ObjectType) -> Option<&'r ObjectType> {
    let ext = product.ares_production();
    if !ext.cloneable() {
        return None;
    }
    match ext.cloned_as() {
        Some(target) if target.category == product.category => {
            rules.object_in_category(target.category, &target.id)
        }
        Some(_) => None,
        None => Some(product),
    }
}

fn ares_clone_source(
    product: &ObjectType,
    source: &ObjectType,
    vehicle_naval: Option<bool>,
) -> bool {
    let listed = product.ares_production().cloned_at();
    if !listed.is_empty() {
        source.category == ObjectCategory::Building
            && listed.iter().any(|id| id.eq_ignore_ascii_case(&source.id))
    } else if let Some(naval) = vehicle_naval {
        source.naval == naval && source.ares_production().cloning_facility()
    } else {
        source.cloning
    }
}

fn ares_clone_source_ready(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &crate::sim::power_system::PowerStates,
    frame: u32,
    rules: &RuleSet,
    source: u64,
) -> bool {
    let Some((building, hot)) = entities.get_with_hot(source) else {
        return false;
    };
    let requires_power = !rules.phobos()
        || entity_object_type(interner, building, rules).is_none_or(|ty| ty.cloning_powered);
    hot.health().current() > 0
        && entities.status(source).is_some_and(|status| {
            !status.in_limbo() && status.is_object_alive() && !status.is_warped_out()
        })
        && building_operational_state_with_power(
            entities,
            interner,
            power_states,
            frame,
            source,
            rules,
            requires_power,
        ) == Some(true)
}

/// Predict one extra infantry unit from a normal barracks order. Source
/// availability is checked now. Successful placement still depends on the exit.
pub fn expected_infantry_clone<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    owner: InternedId,
    product: &'r ObjectType,
) -> Option<&'r ObjectType> {
    if product.category != ObjectCategory::Infantry {
        return None;
    }
    let ares = rules.ares_form();
    let copy = if ares {
        ares_clone_type(rules, product)?
    } else {
        product
    };
    // Mobile delivery chooses the online factory again at placement.
    // A cloning building cannot make a copy of its own product.
    let factory = sim.find_factory(rules, owner, product, false, true, false)?;
    let producer = entity_object_type(&sim.interner, sim.substrate.entities.get(factory)?, rules)?;
    if producer.cloning {
        return None;
    }
    let sources = sim.houses.get(&owner)?.base_projection().buildings();
    sources
        .iter()
        .any(|&id| {
            let Some(building) = sim.substrate.entities.get(id) else {
                return false;
            };
            let Some(source) = entity_object_type(&sim.interner, building, rules) else {
                return false;
            };
            if ares {
                ares_clone_source(product, source, None)
                    && ares_clone_source_ready(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.power_states,
                        sim.session.binary_frame(),
                        rules,
                        id,
                    )
            } else {
                source.cloning && building.building_online() && !building.in_construction_bstate()
            }
        })
        .then_some(copy)
}

/// Ares `BuildingExt::ExtData::KickOutClones` (`100127C0`) for `product`,
/// which `producer` just placed. It replaces the stock Cloning Vat loop
/// ([`exit_cloning_vat_copies`]) and also clones vehicles:
/// - a `Cloning=` producer, one that is neither `Factory=InfantryType` nor
///   `UnitType`, and a product type without `Cloneable` make none; the clone
///   type is `ClonedAs`, which must be of the product's class, else the
///   product's own;
/// - an infantry producer whose product lists no `ClonedAt` clones at its
///   House's Cloning Vats (House+68 filtered by `Cloning=`); otherwise each
///   building of the House (House+68 order) whose type `ClonedAt` lists or,
///   with none listed, a `CloningFacility` of the vehicle producer's `Naval=`;
/// - the lambda (`100112D0`) skips a source in limbo, dead, with zero health,
///   not operational (`0x004555D0`) or warped out; the clone belongs to the
///   PRODUCER's House (not the source's, as the stock loop) and is deleted
///   when the source does not place it (`KickOutUnit` other than Succeeded).
///   Phobos `Cloning.Powered=false` removes the operational/power requirement
///   and keeps the limbo, alive, positive-health and warped-out checks.
fn kick_out_ares_clones(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    product_id: u64,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    use crate::rules::object_type::FactoryType;
    let Some(producer) = sim.substrate.entities.get(producer_id) else {
        return;
    };
    let owner = producer.owner();
    let Some(producer_type) = entity_object_type(&sim.interner, producer, rules) else {
        return;
    };
    let factory = producer_type.factory_type();
    let vehicle_factory = factory == Some(FactoryType::UnitType);
    if producer_type.cloning || !(vehicle_factory || factory == Some(FactoryType::InfantryType)) {
        return;
    }
    let Some(product_type) = sim
        .substrate
        .entities
        .get(product_id)
        .and_then(|product| entity_object_type(&sim.interner, product, rules))
    else {
        return;
    };
    let Some(clone_type) = ares_clone_type(rules, product_type) else {
        return;
    };
    // A copy of the House's Building vector, as `vat_ids` below: each
    // clone's constructor and exit run through the whole simulation, whose
    // callbacks (a Unlimbo's triggers among them) can add or remove buildings
    // while it is walked.
    let sources: Vec<u64> = sim
        .houses
        .get(&owner)
        .map(|house| house.base_projection().buildings())
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|&id| {
            sim.substrate
                .entities
                .get(id)
                .and_then(|building| entity_object_type(&sim.interner, building, rules))
                .is_some_and(|source| {
                    ares_clone_source(
                        product_type,
                        source,
                        vehicle_factory.then_some(producer_type.naval),
                    )
                })
        })
        .collect();
    for source in sources {
        if !ares_clone_source_ready(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            rules,
            source,
        ) {
            continue;
        }
        let Some(clone_id) = sim.construct_resolved_object_limbo_at_height(
            clone_type, owner, 0, 0, 0, 0, rules, effects,
        ) else {
            continue;
        };
        let exit = exit_produced_object(
            sim,
            rules,
            source,
            clone_id,
            (0, 0),
            overlay_registry,
            effects,
        );
        if exit != crate::sim::ai_base_building::BuildingExit::Placed {
            let _ = sim.discard_constructed_limbo(clone_id, rules, effects);
        }
    }
}

/// The Infantry arm's Cloning Vat loop (`0x004449D9..0x00444A53`), between
/// its GetDock (`0x004449AF`) and its Unlimbo (`0x00444C95`). A
/// `Factory=InfantryType` producer without `Cloning=` (`+0xEB8`, `+0x16AC`)
/// has the product's type make one object (Create_Object, vt+0x8C) for each
/// Cloning Vat of the producer's House, owned by the vat's House, and hands it
/// to that vat's ExitObject (vt+0x100) with the empty Cell. The return is
/// ignored, so a copy the vat refuses stays in limbo.
///
/// The vats are House+0xFC (count +0x108). A vat joins it at Unlimbo
/// (`0x004413F2..0x00441443`) and ChangeOwner (`0x0044903A`) and leaves it
/// through `0x004FB9B0` (`0x004FBB6D`) and ChangeOwner (`0x00448939`), the
/// same events that move a building through House+68, so House+68 filtered by
/// `Cloning=` holds the same vats in the same order.
fn exit_cloning_vat_copies(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    product_type: &crate::rules::object_type::ObjectType,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(producer) = sim.substrate.entities.get(producer_id) else {
        return;
    };
    let owner = producer.owner();
    let clones = entity_object_type(&sim.interner, producer, rules).is_some_and(|producer_type| {
        producer_type.factory_type() == Some(crate::rules::object_type::FactoryType::InfantryType)
            && !producer_type.cloning
    });
    if !clones {
        return;
    }
    // A copy of the House's Building vector: each clone's constructor and
    // exit run through the whole simulation, whose callbacks (a Unlimbo's
    // triggers among them) can add or remove buildings while it is walked.
    let vat_ids = sim
        .houses
        .get(&owner)
        .map(|house| house.base_projection().buildings().to_vec())
        .unwrap_or_default();
    for vat_id in vat_ids {
        let Some((vat_owner, is_cloning_vat)) =
            sim.substrate.entities.get(vat_id).and_then(|vat| {
                let object = entity_object_type(&sim.interner, vat, rules)?;
                Some((vat.owner(), object.cloning))
            })
        else {
            continue;
        };
        if !is_cloning_vat {
            continue;
        }
        // Create_Object takes only the vat's House (`0x00444A24..0x00444A2B`);
        // the new object waits in limbo for the vat's exit to place it.
        let Some(clone_id) = sim.construct_resolved_object_limbo_at_height(
            product_type,
            vat_owner,
            0,
            0,
            0,
            0,
            rules,
            effects,
        ) else {
            continue;
        };
        let _ = exit_produced_object(
            sim,
            rules,
            vat_id,
            clone_id,
            (0, 0),
            overlay_registry,
            effects,
        );
    }
}

/// The Infantry arm's tail (`0x00444CA3..0x00444DDF`). An object with a
/// NavCom whose type is neither `JumpJet=` (`+0xD94`) nor `Teleporter=`
/// (`+0xCD4`) archives that NavCom, queues Move and takes the dock Cell as
/// its destination (`0x00444CDF..0x00444D0B`). Then a producer whose House
/// is not controlled by a human (`0x0050B730` on the producer's `+0x21C`),
/// or any producer with `Hospital=` (`+0x16C1`), posts it ([`exit_post`],
/// `0x00444D11..0x00444DB7`), and the post joins its navigation list
/// ([`Simulation::queue_navigation_list`], `0x00444DAC`). The producer then
/// sends it HELLO, and on ROGER message 9 (`0x00444DBC..0x00444DD9`).
fn infantry_exit_tail(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    spawned: u64,
    dock: (u16, u16),
    product_type: &crate::rules::object_type::ObjectType,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let nav = sim
        .substrate
        .entities
        .get(spawned)
        .and_then(|entity| entity.navigation.nav_com());
    // Unlimbo's idle mode sets the NavCom of an object leaving with a
    // rally; one leaving without it has none and skips this whole step.
    if !product_type.jumpjet
        && !product_type.teleporter
        && let Some(nav) = nav
    {
        if let Some(entity) = sim.substrate.entities.get_mut(spawned) {
            entity.set_archive_target(Some(nav.into()));
        }
        let _ = sim.mission_queue_exact(
            spawned,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        if let Err(cause) = sim.assign_destination_represented(
            spawned,
            Some(crate::sim::components::NavTargetRef::cell(dock.0, dock.1)),
            rules,
            effects,
        ) {
            log::debug!("{spawned} factory exit destination: {cause}");
        }
    }
    infantry_exit_post(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &mut sim.substrate.entities,
        &sim.substrate.miners,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules,
        producer_id,
        spawned,
    );
    // Sim-scale deviation (notes wait for the world caller): what the post
    // leaves (0x00444D11..0x00444DB7) applies after the HELLO and TetherBack
    // below (0x00444DBC..0x00444DD9), or with Ares during the clones' exits,
    // which may apply waiting notes.
    // Ares BuildingClass_KickOutUnit_Infantry (hook 0x00444DBC -> 10041660)
    // clones before the HELLO, with the A8E7AC scope lowered around them.
    if rules.ares_form() {
        let suspended = sim.object_placement_scope.suspend();
        {
            kick_out_ares_clones(sim, rules, producer_id, spawned, overlay_registry, effects);
        }
        sim.object_placement_scope.resume(suspended);
    }
    // Shared radio owner supplies HELLO bookkeeping and the
    // literal9 receiver; neither is an invented contact write.
    if crate::sim::radio::transmit_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        producer_id,
        spawned,
        crate::sim::radio::RadioMessage::Hello,
        crate::sim::radio::RadioPayload::default(),
        rules,
    ) == crate::sim::radio::RadioResponse::Roger
    {
        crate::sim::radio::transmit_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            producer_id,
            spawned,
            crate::sim::radio::RadioMessage::TetherBack,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );
    }
}

/// The Infantry tail's post (`0x00444D11..0x00444DB7`); see
/// [`infantry_exit_tail`].
fn infantry_exit_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    producer_id: u64,
    spawned: u64,
) {
    let Some(producer) =
        ExitProducer::of(&*entities, interner, session, houses, rules, producer_id)
    else {
        return;
    };
    if !producer.computer && !producer.hospital {
        return;
    }
    if let Some(post) = exit_post(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &mut *entities,
        miners,
        interner,
        terrain_objects,
        &mut *rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        &producer,
        spawned,
    ) {
        queue_navigation_list(
            &mut *entities,
            &mut *call_follow_ups,
            interner,
            spawned,
            post,
            rules,
        );
    }
}

/// What ExitObject's posts read from the producer.
struct ExitProducer {
    /// `+0x21C`, the House House500200 runs on.
    house: crate::sim::intern::InternedId,
    /// That House is not controlled by a human (`0x0050B730`); a missing
    /// House counts as human.
    computer: bool,
    /// BuildingType `Hospital=` (`+0x16C1`); with Ares also `Armory=`.
    hospital: bool,
    /// BuildingType `Factory=` (`+0xEB8`) is set.
    factory: bool,
}

impl ExitProducer {
    fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        rules: &RuleSet,
        producer_id: u64,
    ) -> Option<Self> {
        let producer = entities.get(producer_id)?;
        let house = producer.owner();
        let object = entity_object_type(interner, producer, rules);
        Some(Self {
            house,
            computer: houses
                .get(&house)
                .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy())),
            // Ares 3.0 BuildingClass_KickOutUnit_ArmoryExitBug 10014100
            // (hook 0x00444D26) tests `Hospital= || Armory=` here, so an
            // Armory's trainee also takes the post.
            hospital: if rules.ares_form() {
                object.is_some_and(|object| object.hospital || object.armory())
            } else {
                object.is_some_and(|object| object.hospital)
            },
            factory: object.is_some_and(|object| object.has_factory()),
        })
    }
}

/// The post both ExitObject arms inline (generic `0x00444907..0x0044496C`,
/// Infantry `0x00444D34..0x00444DB7`): Queue_Mission(Area_Guard, 0), then
/// House500200 on the producer's House for the object
/// ([`Simulation::house_return_cell`]). A post that is not the zero Cell
/// (`0x0089C818`, written only by its static initializer `0x0043B0E0`) from
/// a producer with `Factory=` becomes the object's ArchiveTarget and is
/// returned; otherwise the ArchiveTarget is cleared.
fn exit_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    producer: &ExitProducer,
    spawned: u64,
) -> Option<crate::sim::components::NavTargetRef> {
    use crate::sim::mission::{MissionId, MissionType, authority::LiveReadyInputProvider};
    let _ = mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        spawned,
        MissionId::from_known(MissionType::AreaGuard),
        0,
        binary_frame,
        &LiveReadyInputProvider { rules },
    );
    let post = house_return_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        terrain_objects,
        rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        producer.house,
        spawned,
        rules.ra2(),
    )
    .filter(|_| producer.factory)
    .map(|(x, y)| crate::sim::components::NavTargetRef::cell(x, y));
    if let Some(entity) = entities.get_mut(spawned) {
        entity.set_archive_target(post.map(Into::into));
    }
    post
}

/// The generic arm's tail (`0x004448CE..0x0044496C`): Queue_Mission(Move)
/// (`0x004448D6`) and the dock Cell as the object's destination (vt+0x480,
/// `0x004448F2`). A producer whose House is not controlled by a human
/// (`0x0050B730`) then posts the object ([`exit_post`]); no VERA caller
/// passes a producer without `Factory=`.
fn generic_exit_tail(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    spawned: u64,
    dock: (u16, u16),
    effects: &mut FrameEffects<'_>,
) {
    use crate::sim::mission::{MissionId, MissionType, authority::LiveReadyInputProvider};
    let _ = sim.mission_queue_exact(
        spawned,
        MissionId::from_known(MissionType::Move),
        0,
        sim.session.binary_frame(),
        &LiveReadyInputProvider { rules },
    );
    if let Err(cause) = sim.assign_destination_represented(
        spawned,
        Some(crate::sim::components::NavTargetRef::cell(dock.0, dock.1)),
        rules,
        effects,
    ) {
        log::debug!("{spawned} factory exit destination: {cause}");
    }
    if let Some(producer) = ExitProducer::of(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        producer_id,
    ) && producer.computer
    {
        exit_post(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.scenario_rng,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            rules,
            &producer,
            spawned,
        );
    }
}

/// The aircraft arm of `BuildingClass::ExitObject_Main @ 0x00443C60`
/// (`0x00443CB4..`), after the production-mode step and the unit-choice
/// clear: with a contact slot free or already its own (`0x0065ADF0`,
/// `0x00443CD4`) the aircraft is unlimboed at the factory's dock coordinate
/// for it (vt+0xA8, `0x00447B20`) facing stock Rules PoseDir (`0x00417FD0`), its
/// Z first zeroed (`ObjectClass::SetZ @ 0x005F6060`). Phobos `0x443FC7` keeps
/// that stock direction while `AircraftDockingDir.DefaultToPoseDir` is its
/// `true` default and the dock has no `AircraftDockingDir*`; its `0x44402E`
/// hook then writes `PoseDir.Production` to SecondaryFacing, the facing a Fly
/// locomotor draws with. The factory then sends
/// it HELLO and TETHER (vt+0x278, answers ignored): HELLO links the slot,
/// TETHER tethers only an aircraft that is not `AirportBound=`
/// (`0x006F4B4B`). The aircraft moves to the dock coordinate of that slot
/// (vt+0x1B4) and takes the factory as its dock (`+0x6CC`). One that is not
/// `AirportBound=` also takes the factory's rally point (`+0x218`) as its
/// destination and queues Move. Unlimbo's own idle mode
/// (`TechnoClass::Unlimbo @ 0x006F6E2A`) picks its mission before the link.
///
/// Without a slot an `AirportBound=` aircraft fails (`0x00443D12`).
/// RESIDUAL: any other flies in from the map edge (`0x00443D18..`: a cell
/// off the house's edge with one Scenario `RandomRanged(0, height)` draw,
/// Unlimbo there, the rally point or the cell near the factory as its
/// destination, `Assign_Mission(Move)`); VERA fails it too. Dormant: every
/// buildable retail aircraft is `AirportBound=`.
fn exit_aircraft(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    airport_bound: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    use crate::sim::radio::{self, RadioMessage, RadioPayload};
    let linkable = sim
        .substrate
        .entities
        .get(producer_id)
        .is_some_and(|producer| producer.seldom.radio_contacts.has_free_or(stable_id));
    if !linkable {
        return BuildingExit::Failed;
    }
    set_object_z(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        stable_id,
        0,
        rules,
        overlay_registry,
    );
    let dock_coordinate = |entities: &EntityStore,
                           terrain: Option<&ResolvedTerrainGrid>,
                           interner: &StringInterner| {
        crate::sim::movement::building_dock_coordinate(
            entities,
            producer_id,
            Some(stable_id),
            terrain,
            rules,
            interner,
        )
        .expect("an aircraft factory has a dock coordinate")
    };
    let bracket = sim.object_placement_scope.open();
    let placed = 'placement: {
        let dock = dock_coordinate(
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            &sim.interner,
        );
        // Phobos `BuildingClass_ExitObject` asks `GetLandingDir` twice. At
        // `0x443FC7` (`isProduction` false) it first honors the factory
        // building's `AircraftDockingDir` (slot 0 while the new aircraft is not
        // linked yet); without one, `AircraftDockingDir.DefaultToPoseDir=no`
        // uses the building's current facing, otherwise it reaches stock
        // `PoseDir`. At `0x44402E` (`isProduction` true) the same explicit
        // building override comes before `PoseDir.Production`; the false
        // default is not consulted there. Phobos writes the result to
        // SecondaryFacing, the facing a Fly locomotor draws with, and also to
        // PrimaryFacing when the aircraft's effective
        // `ExtendedAircraftMissions` is on. A stock game writes stock
        // `PoseDir` to both.
        let dock_dir = sim.substrate.entities.get(producer_id).map(|building| {
            crate::sim::aircraft::landing_base::phobos_dock_direction(
                building,
                Some(stable_id),
                false,
                rules,
                &sim.interner,
            )
        });
        let landing_dir = sim
            .substrate
            .entities
            .get(stable_id)
            .and_then(|aircraft| sim.interner.object_type(aircraft.type_ref(), rules))
            .and_then(|object| {
                let facing = sim
                    .substrate
                    .entities
                    .body_facing_current(stable_id, sim.session.binary_frame());
                crate::sim::aircraft::landing_base::phobos_type_landing_dir(object, facing)
            });
        let production_dir = dock_dir
            .and_then(|direction| direction.override_dir())
            .or(landing_dir)
            .unwrap_or_else(|| rules.pose_dir_production());
        let unlimbo_dir = match dock_dir {
            Some(crate::sim::aircraft::landing_base::PhobosDockDirection::Override(dir)) => dir,
            Some(crate::sim::aircraft::landing_base::PhobosDockDirection::BuildingFacing) => sim
                .substrate
                .entities
                .body_facing_current(producer_id, sim.session.binary_frame())
                .map_or(rules.general.pose_dir as u8, |facing| (facing >> 8) as u8),
            _ => landing_dir.unwrap_or(rules.general.pose_dir as u8),
        };
        let Some(spawned) = sim.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            dock,
            unlimbo_dir,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        ) else {
            break 'placement None;
        };
        if let Some((plane, facing)) = sim.substrate.entities.get_mut_with_body_facing(spawned) {
            let production_facing = u16::from(production_dir) << 8;
            let extended_aircraft_missions = sim
                .interner
                .object_type(plane.type_ref(), rules)
                .is_some_and(|object| {
                    object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
                });
            if extended_aircraft_missions {
                facing.snap(production_facing, sim.session.binary_frame());
            }
            if let Some(barrel) = plane.barrel_facing.as_mut() {
                barrel.snap(production_facing, sim.session.binary_frame());
            }
        }
        for message in [RadioMessage::Hello, RadioMessage::Tether] {
            radio::transmit(
                sim,
                producer_id,
                spawned,
                message,
                RadioPayload::default(),
                rules,
                effects,
            );
        }
        let pad = dock_coordinate(
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            &sim.interner,
        );
        sim.foot_set_location_marked(spawned, pad, rules, overlay_registry);
        sim.substrate.set_aircraft_dock(spawned, Some(producer_id));
        let rally = sim
            .substrate
            .entities
            .get(producer_id)
            .and_then(|producer| producer.archive_target());
        if let Some(rally) = rally
            && !airport_bound
        {
            sim.assign_aircraft_destination(spawned, Some(rally.into()), rules, effects);
            let _ = sim.mission_queue_exact(
                spawned,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
                0,
                sim.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        Some(spawned)
    };
    sim.object_placement_scope.close(bracket);
    if placed.is_some() {
        BuildingExit::Placed
    } else {
        BuildingExit::Failed
    }
}

/// Build a queue snapshot for one owner, including progress metadata for UI.
///
/// Projects the player-visible build queue from the registry (the queue-of-record).
/// Per factory: the active build (head) then its FIFO tail, sorted by `(category,
/// stamp)` where stamp is the factory's construction stamp for the head (older than
/// every entry queued behind it) or a tail entry's `enqueue_order`.
///
/// `state` shares the linked FactoryView's native rate/+70/IsComplete decision
/// with sidebar drawing and input; a cash stall still has a running rate.
/// A tail is Queued and has not started; head progress is the factory's stage.
pub fn queue_view_for_owner(sim: &Simulation, rules: &RuleSet, owner: &str) -> Vec<QueueItemView> {
    let Some(owner_id) = sim.interner.get(owner) else {
        return Vec::new();
    };
    // (category, stamp, type_id, state, progress, source); progress feeds
    // only the test-support view field.
    let mut items: Vec<(
        ProductionCategory,
        u64,
        InternedId,
        BuildQueueState,
        u16,
        QueueItemSource,
    )> = Vec::new();
    for (holder, f) in sim.production.factories().holders_insertion_ordered() {
        if f.owner() != owner_id {
            continue;
        }
        let source = match holder {
            FactoryHolder::PlayerBuilding(building, _) => QueueItemSource::Factory(building),
            _ => QueueItemSource::House,
        };
        if let Some(obj) = f.object() {
            let state = f.view().cameo_state();
            items.push((
                f.category(),
                f.insertion_seq(),
                obj.type_id,
                state,
                f.progress().min(PRODUCTION_STEPS),
                source.clone(),
            ));
        }
        for e in f.queue() {
            items.push((
                f.category(),
                e.enqueue_order,
                e.type_id,
                BuildQueueState::Queued,
                0,
                source.clone(),
            ));
        }
    }
    // VERA `PerFactoryQueues=yes`: the orders still waiting for a factory.
    for demand in sim.production.demands() {
        if demand.owner() == owner_id {
            items.push((
                demand.category(),
                demand.enqueue_order(),
                demand.type_id(),
                BuildQueueState::Queued,
                0,
                QueueItemSource::Demand(demand.scope().to_vec()),
            ));
        }
    }
    items.sort_by_key(|&(category, stamp, ..)| (category, stamp));
    items
        .into_iter()
        .map(
            |(queue_category, _stamp, type_id, state, progress, source)| {
                let type_str = sim.interner.resolve(type_id);
                let display_name = rules
                    .object(type_str)
                    .and_then(|obj| obj.name.clone())
                    .unwrap_or_else(|| type_str.to_string());
                QueueItemView::new(
                    type_id,
                    display_name,
                    queue_category,
                    state,
                    source,
                    progress,
                )
            },
        )
        .collect()
}

/// The owner's completed buildings waiting for placement: the object of its
/// Buildings and Defenses factories once `FactoryClass::IsComplete @
/// 0x004CA130` answers, which the sidebar strip also reads to draw "Ready".
pub fn ready_buildings_for_owner(
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
    owner: &str,
) -> Vec<ReadyBuildingView> {
    let Some(owner_id) = interner.get(owner) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut push_ready = |category: ProductionCategory, type_id: InternedId| {
        if out
            .iter()
            .any(|v: &ReadyBuildingView| v.queue_category == category && v.type_id == type_id)
        {
            return;
        }
        let type_str = interner.resolve(type_id);
        let Some(obj) = rules.object(type_str) else {
            return;
        };
        out.push(ReadyBuildingView {
            type_id,
            display_name: obj.name.clone().unwrap_or_else(|| type_str.to_string()),
            queue_category: category,
        });
    };
    for category in [ProductionCategory::Building, ProductionCategory::Defense] {
        if let Some(type_id) = production
            .factories()
            .view(owner_id, category)
            .and_then(|f| f.complete_object().map(|o| o.type_id))
        {
            push_ready(category, type_id);
        }
        for (_, factory) in production
            .factories()
            .player_building_factories(owner_id, category)
        {
            if let Some(object) = factory.view().complete_object() {
                push_ready(category, object.type_id);
            }
        }
    }
    out
}
