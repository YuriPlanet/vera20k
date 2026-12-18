use super::*;

use crate::sim::world::Simulation;

/// The retail rival arena, needed to field real object types.
///
/// The rules come from the repository's own `ini/` snapshot rather than a
/// retail install, so this order — the thing a play test measures — is
/// regression tested wherever the sources are checked out.
fn arena(seed: u64) -> Option<(Simulation, RuleSet)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
    let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, seed);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    Some((sim, rules))
}

/// The ledger the order is decided from, built the way `think` builds it.
fn ledger(rules: &RuleSet, sim: &Simulation, owner: InternedId) -> Census {
    let mut census = Census::default();
    census.refresh(
        &crate::rules::unit_role::RoleTable::build(rules),
        rules,
        &Observation::new(sim, owner),
    );
    census
}

#[test]
fn ap020_r5a_generator_placement_is_not_a_second_purchase(){
    let (mut sim,rules)=arena(0xA205).expect("retail fixture required");
    let house=sim.interner.intern("Americans");
    let power=sim.interner.intern("GAPOWR");
    let refinery=sim.interner.intern("GAREFN");
    let obs=Observation::new(&sim,house);
    let mut out=Outbox::default();
    assert!(!generator_placement_pending(&rules,&obs,&out));
    out.intent(Intent::QueueProduction{type_id:power});
    assert!(!generator_placement_pending(&rules,&obs,&out));
    out.intent(Intent::PlaceBuilding{type_id:refinery,cell:(20,20)});
    assert!(!generator_placement_pending(&rules,&obs,&out));
    out.intent(Intent::PlaceBuilding{type_id:power,cell:(12,12)});
    assert!(generator_placement_pending(&rules,&obs,&out));
}

#[test]
fn ap020_r5b_grid_wait_is_bounded_and_receipt_scoped(){
    assert!(grid_still_settling(515,694,true,true,0,0));
    assert!(grid_still_settling(516,694,true,false,0,0));
    assert!(!grid_still_settling(517,694,false,false,0,0));
    assert!(!grid_still_settling(600,694,true,false,0,200));
    assert!(!grid_still_settling(694,694,true,true,0,0));
}

#[test]
fn ap020_r5b_first_core_can_use_commissioning_window(){
    let (mut sim,rules)=arena(0xA206).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    let plant_id=sim.interner.intern("GAPOWR");
    for (name,x,y) in [("GACNST",8u16,8u16),("GAPOWR",16,8)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("opening core");
    }
    let obs=Observation::new(&sim,owner);
    let mut brain=AssistBrain::new(0xA206);
    brain.census=ledger(&rules,&sim,owner);
    let at=obs.own_entities().find(|e|e.type_id==plant_id).expect("owned generator").cell;
    brain.grid_settle=Some(GridSettle{type_id:plant_id,cell:at,before:0,
        until:obs.tick().saturating_add(GRID_SETTLE_LIMIT)});
    let plant=rules.object("GAPOWR").unwrap();
    assert!(!available_structure(&brain,&rules,&obs,plant,plant_id));
    let chosen=settling_core(&brain,&rules,&obs).expect("legal first essential facility");
    assert_eq!(chosen.item,Item::Refinery);
    assert!(grid_can_wait_for_core(&brain,&rules,&obs,chosen.item,chosen.ty));
    assert!(!grid_can_wait_for_core(&brain,&rules,&obs,Item::Tech,chosen.ty));
}

#[test]
fn ap020_r5e_live_tech_preserves_defaults_and_native_authority(){
    let (mut sim,rules)=arena(0xA215).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    {
        let obs=Observation::new(&sim,owner);
        for category in [ObjectCategory::Building,ObjectCategory::Vehicle,
            ObjectCategory::Infantry,ObjectCategory::Aircraft]{
            for name in rules.type_array_ids(category){
                let ty=rules.object_in_category(category,name).unwrap();
                assert_eq!(obs.object_tech_level(ty),ty.tech_level,"unchanged {}",ty.id);
            }
        }
    }
    sim.houses.get_mut(&owner).unwrap().set_tech_level_for_test(3);
    let lab=rules.object("GATECH").expect("retail lab");
    let initial=lab.tech_level;
    sim.supply_object_tech_level_for_test(lab,-1);
    {
        let obs=Observation::new(&sim,owner);
        assert_eq!(obs.object_tech_level(lab),-1);
        assert!(explicit_tech_exclusion(obs.tech_level(),obs.object_tech_level(lab)));
        assert!(!automatic_tech_allowed(obs.tech_level(),obs.object_tech_level(lab)));
        assert_eq!(obs.can_build(&rules,lab,true),CanBuild::No);
    }
    sim.supply_object_tech_level_for_test(lab,2);
    let obs=Observation::new(&sim,owner);
    assert_eq!(obs.object_tech_level(lab),2);
    assert!(automatic_tech_allowed(obs.tech_level(),obs.object_tech_level(lab)));
    assert_eq!(obs.can_build(&rules,lab,true),CanBuild::No,
        "a lowered TypeTechLevel is not permission without native prerequisites");
    assert_eq!(lab.tech_level,initial,"the reader projection is immutable");
    assert!(!explicit_tech_exclusion(None,5));
    assert!(!explicit_tech_exclusion(Some(3),-2));
}

#[test]
fn ap020_r5e_refinery_exception_requires_explicit_exclusion_and_no_product(){
    let (mut sim,rules)=arena(0xA216).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    sim.spawn_object("GACNST","Americans",8,8,255,&rules).expect("yard");
    let bay=rules.object("GAREFN").expect("retail unloading bay");
    let bay_id=sim.interner.intern(&bay.id);
    let mut brain=AssistBrain::new(0xA216);
    brain.census=ledger(&rules,&sim,owner);
    let mut out=Outbox::default();
    {
        let obs=Observation::new(&sim,owner);
        // In particular, a missing power prerequisite cannot count as
        // permission to spend the wallet reserved for the first refinery.
        assert!(!refinery_tech_excluded(&brain,&rules,&obs,&out));
    }
    for name in rules.type_array_ids(ObjectCategory::Building){
        let ty=rules.object_in_category(ObjectCategory::Building,name).unwrap();
        if ty.resource_destination{sim.supply_object_tech_level_for_test(ty,-1);}
    }
    {
        let obs=Observation::new(&sim,owner);
        assert!(refinery_tech_excluded(&brain,&rules,&obs,&out));
        // The finished paid product remains owned by native construction.
        brain.census.lines[super::super::census::LINE_BUILDING].ready=Some(bay_id);
        assert!(!refinery_tech_excluded(&brain,&rules,&obs,&out));
        brain.census.lines[super::super::census::LINE_BUILDING].ready=None;
        out.intent(Intent::QueueProduction{type_id:bay_id});
        assert!(!refinery_tech_excluded(&brain,&rules,&obs,&out));
        assert!(out.intents.iter().any(|i|matches!(i,Intent::QueueProduction{type_id} if *type_id==bay_id)));
    }
    out=Outbox::default();
    sim.supply_object_tech_level_for_test(bay,bay.tech_level);
    let obs=Observation::new(&sim,owner);
    assert!(!refinery_tech_excluded(&brain,&rules,&obs,&out),
        "one plausible restored provider is enough to retain recovery");
}

#[test]
fn ap020_r5e_capped_yard_maker_does_not_request_a_support_building(){
    let (mut sim,rules)=arena(0xA217).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    for (name,x,y) in [("GACNST",8,8),("GAPOWR",16,8),("GAREFN",8,16),("GAWEAP",16,16)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("base fixture");
    }
    let census=ledger(&rules,&sim,owner);
    {
        let obs=Observation::new(&sim,owner);
        assert!(super::super::expand::yard_maker_support(&rules,&obs,&census).is_some(),
            "a normal native missing support prerequisite remains useful");
    }
    for name in rules.type_array_ids(ObjectCategory::Vehicle){
        let ty=rules.object_in_category(ObjectCategory::Vehicle,name).unwrap();
        if super::super::expand::makes_a_yard(&rules,ty){
            sim.supply_object_tech_level_for_test(ty,-1);
        }
    }
    let obs=Observation::new(&sim,owner);
    assert!(super::super::expand::yard_maker_support(&rules,&obs,&census).is_none());
}

#[test]
fn ap020_r5f_excluded_bay_ignores_unrelated_paid_product(){
    let (mut sim,rules)=arena(0xA220).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    sim.spawn_object("GACNST","Americans",8,8,255,&rules).expect("yard");
    let bay=sim.interner.intern("GAREFN");
    let barracks=sim.interner.intern("GAPILE");
    for name in rules.type_array_ids(ObjectCategory::Building){
        let ty=rules.object_in_category(ObjectCategory::Building,name).unwrap();
        if ty.resource_destination{sim.supply_object_tech_level_for_test(ty,-1);}
    }
    let obs=Observation::new(&sim,owner);
    let mut brain=AssistBrain::new(0xA220);
    brain.census=ledger(&rules,&sim,owner);
    let mut out=Outbox::default();
    let line=super::super::census::LINE_BUILDING;
    brain.census.lines[line].product=Some(barracks);
    assert!(refinery_tech_excluded(&brain,&rules,&obs,&out));
    brain.census.lines[line].ready=Some(barracks);
    assert!(refinery_tech_excluded(&brain,&rules,&obs,&out));
    brain.census.lines[line].ready=Some(bay);
    assert!(!refinery_tech_excluded(&brain,&rules,&obs,&out));
    brain.census.lines[line].ready=None;
    out.intent(Intent::PlaceBuilding{type_id:bay,cell:(10,10)});
    assert!(!refinery_tech_excluded(&brain,&rules,&obs,&out));
}

#[test]
fn ap020_r5f_recovery_wallet_requires_known_unfundability(){
    let (mut sim,rules)=arena(0xA221).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    for (name,x,y) in [("GACNST",8,8),("GAPOWR",16,8),("GAPILE",8,16)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("base fixture");
    }
    sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(500);
    let bay=rules.object("GAREFN").expect("bay type");
    let bay_id=sim.interner.intern(&bay.id);
    let mut brain=AssistBrain::new(0xA221);
    brain.census=ledger(&rules,&sim,owner);
    let zero=Budget{free:500,committed:0,income:Some(0)};
    let mut out=Outbox::default();
    {
        let obs=Observation::new(&sim,owner);
        let price=obs.cost_of(&rules,bay);
        assert!(price>500);
        assert!(recovery_price_unfundable(&brain,&rules,&obs,&zero,&out,price));
        assert_eq!(refinery_recovery_hold(&brain,&rules,&obs,&Budget{income:None,..zero},&out),500);
        assert!(!recovery_price_unfundable(&brain,&rules,&obs,&Budget{income:None,..zero},&out,price));
        assert!(!recovery_price_unfundable(&brain,&rules,&obs,&Budget{income:Some(1),..zero},&out,price));
        assert!(!recovery_price_unfundable(&brain,&rules,&obs,&zero,&out,500));
        out.intent(Intent::QueueProduction{type_id:bay_id});
        assert!(!recovery_price_unfundable(&brain,&rules,&obs,&zero,&out,price));
    }
    out=Outbox::default();
    sim.spawn_object("CAOILD","Americans",24,24,255,&rules).expect("owned cash asset");
    sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(500);
    brain.census=ledger(&rules,&sim,owner);
    let obs=Observation::new(&sim,owner);
    assert!(!recovery_price_unfundable(&brain,&rules,&obs,&zero,&out,obs.cost_of(&rules,bay)),
        "a live recurring income source retains the old recovery priority");
}

#[test]
fn ap020_r5f_site_pages_do_not_mark_partial_search_exhausted(){
    let mut job=SiteJob::default();
    job.continue_exit_scan(128,100);
    assert_eq!(job.exit_page,128);
    assert!(job.exhausted_since.is_none());
    assert!(!job.ready(249));
    assert!(job.ready(250));
    job.continue_exit_scan(256,250);
    assert_eq!(job.exit_page,256);
    assert!(job.exhausted_since.is_none());
    job.no_space(400);
    assert_eq!(job.exit_page,0);
    assert_eq!(job.exhausted_since,Some(400));
    job.propose_placement((11,12),600);
    assert_eq!(job.exhausted_since,Some(400),"proposal is not a receipt");
    job.no_space(900);
    assert_eq!(job.exhausted_since,Some(400));
    job.exit_next=Some(128);
    job.attempt=PLACEMENT_ATTEMPTS-1;
    job.advance(1000);
    assert_eq!(job.attempt,0);
    assert_eq!(job.exit_page,128);
}

#[test]
fn ap020_r5f_native_role_preference_only_falls_back_on_failure(){
    assert_eq!(prefer_native_candidate([1,2,3].into_iter(),|_|true),Some(1));
    assert_eq!(prefer_native_candidate([1,2,3].into_iter(),|n|n==2),Some(2));
    assert_eq!(prefer_native_candidate([1,2,3].into_iter(),|n|n==3),Some(3));
    assert_eq!(prefer_native_candidate([1,2,3].into_iter(),|_|false),Some(1),
        "preserve the old nominal pre-factory estimate, not purchase permission");
    assert_eq!(prefer_native_candidate(std::iter::empty::<u8>(),|_|true),None);
}

#[test]
fn ap020_r5f_alternate_income_and_single_line_require_rule_evidence(){
    let (mut sim,rules)=arena(0xA222).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    for (name,x,y) in [("GACNST",8,8),("GAPOWR",16,8),("GAPILE",8,16),
        ("CAOILD",24,24)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("base fixture");
    }
    let census=ledger(&rules,&sim,owner);
    {
        let obs=Observation::new(&sim,owner);
        assert!(!alternate_income(&rules,&obs,&census,Some(1200)),
            "ordinary temporarily missing refinery must not change economy mode");
        assert!(!can_replace_units(&rules,&obs,&census),
            "ordinary temporarily missing factory keeps its old gate");
    }
    for name in rules.type_array_ids(ObjectCategory::Building){
        let ty=rules.object_in_category(ObjectCategory::Building,name).unwrap();
        if ty.resource_destination||core_role(&rules,ty,Group::Factory){
            sim.supply_object_tech_level_for_test(ty,-1);
        }
    }
    let obs=Observation::new(&sim,owner);
    assert!(!alternate_income(&rules,&obs,&census,None));
    assert!(!alternate_income(&rules,&obs,&census,Some(0)));
    assert!(alternate_income(&rules,&obs,&census,Some(1200)));
    assert!(can_replace_units(&rules,&obs,&census));
    assert_eq!(census.refineries,0);
    assert_eq!(census.harvesters,0);
}

#[test]
fn ap020_r5b_declared_cap_never_unlocks_research(){
    assert!(automatic_tech_allowed(Some(3),3));
    assert!(!automatic_tech_allowed(Some(3),5));
    assert!(!automatic_tech_allowed(Some(3),-1));
    assert!(automatic_tech_allowed(None,5)); // still requires native Yes
    assert!(!declared_tech_allowed(None,5)); // speculation fails closed
    assert!(!declared_tech_allowed(Some(3),5));
    assert!(declared_tech_allowed(Some(3),2));
}

#[test]
fn ap020_r5b_research_appointment_does_not_renew_same_type(){
    let mut brain=AssistBrain::new(0xA207);
    let a=InternedId::from_index(22);
    let b=InternedId::from_index(23);
    note_research_wait(&mut brain,a,100);
    note_research_wait(&mut brain,a,800);
    assert_eq!(brain.research_wait,Some((a,100+RESEARCH_WAIT_LIMIT)));
    note_research_wait(&mut brain,b,850);
    assert_eq!(brain.research_wait,Some((b,850+RESEARCH_WAIT_LIMIT)));
}

/// A placement click does not mean an object has appeared. The job must
/// keep its candidate while the native queue and 15-frame L2 dedupe run,
/// then move on only when the ready product is still present.
#[test]
fn site_job_waits_for_place_feedback_before_advancing() {
    let mut job = SiteJob::default();
    job.propose_placement((18, 22), 100);
    assert!(matches!(job.phase, SitePhase::PlacementProposed { cell: (18, 22), tick: 100 }));
    job.placement_admission((18, 22), 100, crate::sim::control::intent::AdmissionStatus::Queued);
    assert!(matches!(job.phase, SitePhase::AwaitingPlacement { cell: (18, 22) }));
    assert!(!job.ready(115));
    assert_eq!(job.attempt, 0, "no candidate is skipped by a new frame");
    assert!(job.ready(116));
    job.advance(116);
    assert_eq!(job.attempt, 1, "a tried location is not retried immediately");
    assert!(matches!(job.phase, SitePhase::Search));
}

/// A full command budget or native admission failure means the cell was
/// never attempted. L2 tells the brain; only that exact queued cell may
/// be reset, not an older refusal after the mission changed target.
#[test]
fn l2_refusal_keeps_the_same_building_site() {
    let ty = InternedId::from_index(22);
    let mut brain = AssistBrain::new(0xA17);
    brain.last_tick = 100;
    let mut job = SiteJob::default();
    job.propose_placement((18, 22), 100);
    brain.site_jobs.insert(ty, job);
    <AssistBrain as crate::sim::control::brain::Brain>::intents_refused(
        &mut brain,
        &[Intent::PlaceBuilding { type_id: ty, cell: (99, 99) }],
    );
    assert!(matches!(brain.site_jobs[&ty].phase, SitePhase::PlacementProposed { .. }),
        "a stale refusal must not touch a newer mission");
    <AssistBrain as crate::sim::control::brain::Brain>::intents_refused(
        &mut brain,
        &[Intent::PlaceBuilding { type_id: ty, cell: (18, 22) }],
    );
    let job = brain.site_jobs[&ty];
    assert_eq!(job.attempt, 0, "the rejected location was not tried");
    assert!(matches!(job.phase, SitePhase::Search));
    assert!(!job.ready(115), "a budget rejection must not cause a storm");
    assert!(job.ready(116));
}

#[test]
fn ap021_typed_placement_receipts_preserve_candidate_on_wait_and_reject_stale_evidence() {
    use crate::sim::control::brain::Brain;
    use crate::sim::control::intent::{AdmissionDelay, AdmissionStatus, IntentReceipt};
    let mut brain = AssistBrain::new(0xA17);
    let ty = InternedId::from_index(22);
    let cell = (18, 22);
    let mut job = SiteJob::default();
    job.propose_placement(cell, 100);
    brain.site_jobs.insert(ty, job);
    let receipt = |tick, status| IntentReceipt {
        tick,
        intent: Intent::PlaceBuilding { type_id: ty, cell },
        status,
    };
    brain.intent_receipts(&[receipt(99, AdmissionStatus::Queued)]);
    assert!(matches!(brain.site_jobs[&ty].phase, SitePhase::PlacementProposed { tick: 100, .. }));
    brain.intent_receipts(&[receipt(100, AdmissionStatus::Deferred(AdmissionDelay::BoardBudget))]);
    let job = brain.site_jobs.get_mut(&ty).unwrap();
    assert_eq!(job.phase, SitePhase::Search);
    assert_eq!(job.attempt, 0);
    assert!(!job.ready(115));
    job.propose_placement(cell, 116);
    brain.intent_receipts(&[receipt(116, AdmissionStatus::Queued)]);
    assert_eq!(brain.site_jobs[&ty].phase, SitePhase::AwaitingPlacement { cell });
    // A second late receipt must not erase already established admission.
    brain.intent_receipts(&[receipt(116, AdmissionStatus::Deferred(AdmissionDelay::Cooldown))]);
    assert_eq!(brain.site_jobs[&ty].phase, SitePhase::AwaitingPlacement { cell });
}

/// Repeated Scatter requests cannot consume a whole match. The job keeps
/// one foundation while clearing, then chooses a different one if the
/// blocker has made no progress after the timeout. It never refunds the
/// finished product.
#[test]
fn site_job_clearing_has_a_bound_and_preserves_the_ready_product() {
    let mut job = SiteJob::default();
    job.clear((21, 24), 100);
    assert!(!job.ready(129));
    assert!(job.ready(130));
    job.retried_clear(130);
    assert!(matches!(job.phase, SitePhase::Clearing { cell: (21, 24), since: 100 }));
    assert!(!job.ready(159));
    job.advance(280);
    assert_eq!(job.attempt, 1);
    assert!(matches!(job.phase, SitePhase::Search));
    job.no_space(300);
    assert!(matches!(job.phase, SitePhase::WaitingForSpace));
    assert!(!job.ready(449));
    assert!(job.ready(450));
}

/// Moving a tank out of a foundation is a separate Forces operation.
/// Production-only never obtains permission to move any unit, even though
/// the building itself may be ready to place.
#[test]
fn production_only_site_clearing_never_scatter_orders_units() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(""))
        .expect("synthetic rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC1EA);
    let owner = sim.interner.intern("Americans");
    let obs = Observation::new(&sim, owner).with_work_scope(true, false, false);
    let mut out = Outbox::default();
    scatter_blockers(&obs, &mut out, &[77, 78]);
    assert!(out.orders.is_empty(), "site clearing cannot bypass Forces OFF");
    assert!(out.intents.is_empty(), "clearing must not synthesize a house click");
}

/// Congestion or a temporarily absent build area must never destroy a
/// *completed and already-paid-for* structure. Without a construction
/// yard there are no candidate anchors at all, so this is a reliable
/// no-site regression without guessing about native placement geometry.
#[test]
fn a_finished_structure_without_any_site_waits_instead_of_cancelling() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    let plant = sim.interner.get("GAPOWR").expect("power plant type");
    let mut brain = AssistBrain::new(0xA17);
    brain.census.ready.push(plant);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    place_finished(&mut brain, &rules, &obs, &mut out);
    assert!(out.intents.is_empty(),
        "no room is a pause, never a refund or a new building");
    assert!(!out.intents.iter().any(|intent| matches!(intent,
        Intent::CancelProduction { .. }
    )));
    assert!(brain.site_jobs.get(&plant).is_some_and(|job| job.retry_at > obs.tick()),
        "the completed plant is retained for a scheduled retry");
    assert_eq!(brain.census.ready, vec![plant]);
}

#[test]
fn a_stalled_autoplay_wall_releases_its_native_strip_after_the_site_timeout() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};

    let rules = crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rules");
    let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, 0xA17);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.session_mut_for_test().set_current_house_for_test(Some(owner));
    let type_id = sim.interner.get("GAWALL").expect("retail wall");
    for (name, x) in [("GACNST", 8), ("GAPILE", 16)] {
        sim.spawn_object(name, "Americans", x, 8, 255, &rules)
            .expect("production prerequisite");
    }
    sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(1_000);
    let frame = |sim: &mut Simulation, commands: &[CommandEnvelope]| {
        let visits = sim.production().factories().strip_visits_for_test(owner);
        sim.advance_app_frame(commands, &rules, 67, TickLane::Ordinary,
            &mut FrameEffects::default().with_production_strip(&visits)).expect("native frame");
    };
    let queue = CommandEnvelope::new(owner, 1, Command::QueueProduction { type_id });
    frame(&mut sim, &[queue]);

    let mut brain = AssistBrain::new(0xA17);
    brain.wall_build = Some(WallBuild { type_id, entity_id: None, ready_since: None, release_requested_at: None });
    observe_wall_build(&mut brain, &Observation::new(&sim, owner));
    assert!(brain.wall_build.as_ref().and_then(|wall| wall.entity_id).is_some());
    for _ in 0..1_200 {
        if Observation::new(&sim, owner).finished_product(ProductionCategory::Defense)
            == Some(type_id)
        {
            break;
        }
        frame(&mut sim, &[]);
    }
    let obs = Observation::new(&sim, owner);
    assert_eq!(obs.finished_product(ProductionCategory::Defense), Some(type_id));
    let paid = obs.credits();
    let ready_at = obs.tick();
    brain.census.ready.push(type_id);
    let mut out = Outbox::default();
    place_finished(&mut brain, &rules, &obs, &mut out);
    assert!(out.intents.is_empty());

    sim.session_mut_for_test().set_tick_for_test(ready_at + WALL_SITE_TIMEOUT_FRAMES);
    let obs = Observation::new(&sim, owner);
    let mut manual = AssistBrain::new(0xA17);
    manual.census.ready.push(type_id);
    place_finished(&mut manual, &rules, &obs, &mut out);
    assert!(out.intents.is_empty(), "a manually queued wall stays in the strip");
    place_finished(&mut brain, &rules, &obs, &mut out);
    assert_eq!(out.intents, vec![Intent::CancelProduction { type_id, all: false }]);
    assert!(brain.wall_order_after > obs.tick());

    let cancel = CommandEnvelope::new(owner, obs.tick() + 1, out.intents[0].clone().command());
    frame(&mut sim, &[cancel]);
    let obs = Observation::new(&sim, owner);
    assert_eq!(obs.finished_product(ProductionCategory::Defense), None);
    assert_eq!(obs.credits() - paid, obs.cost_of(&rules, rules.object("GAWALL").unwrap()));
    observe_wall_build(&mut brain, &obs);
    assert!(brain.wall_build.is_none(), "the observed native product left the leased strip");
}

/// The opening is the plant, then the barracks, then the income, then the
/// tech: power is what every other structure's `Prerequisite=` asks for, the
/// barracks is the cheaper production building and the one the engineer and
/// the dog come out of, and the tree is unlocked before a second line or a
/// second tower is bought.
/// The industrial plant is selected by `FactoryPlant=yes`, not by name, and
/// only for a house whose tree can reach it: `Prerequisite=NATECH,PROC` is
// the Soviet tree, so an American house has no answer and is not offered
// one.
#[test]
fn the_industrial_plant_is_chosen_by_its_factory_flag() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let soviet = sim.interner.intern("Russians");
    // Spread out: each foundation has to fit, and a yard's is 3x3.
    for (name, cell) in [
        ("NACNST", (16u16, 16u16)),
        ("NAREFN", (24, 16)),
        ("NATECH", (16, 24)),
    ] {
        sim.spawn_object(name, "Russians", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("place {name}"));
    }
    let obs = Observation::new(&sim, soviet);
    let (ty, _) = industrial_plant_building(&rules, &obs).expect("the plant is buildable");
    assert_eq!(ty.id.as_str(), "NAINDP", "`FactoryPlant=yes` names it");
    assert!(ty.factory_plant, "and the flag is what selected it");

    let american = sim.interner.intern("Americans");
    let obs = Observation::new(&sim, american);
    assert!(
        industrial_plant_building(&rules, &obs).is_none(),
        "the Allied house cannot build the Soviet plant"
    );
}

/// Each advanced structure is selected by the rules' own key, not by name,
/// and only for a house whose tree can reach it.
#[test]
fn the_advanced_structures_are_chosen_by_their_own_keys() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let soviet = sim.interner.intern("Russians");
    // Spread out: each foundation has to fit, and a yard's is 3x3.
    for (name, cell) in [
        ("NACNST", (16u16, 16u16)),
        ("NAREFN", (24, 16)),
        ("NATECH", (16, 24)),
    ] {
        sim.spawn_object(name, "Russians", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("place {name}"));
    }
    let obs = Observation::new(&sim, soviet);
    let (ty, _) = industrial_plant_building(&rules, &obs).expect("the plant is buildable");
    assert_eq!(ty.id.as_str(), "NAINDP", "`FactoryPlant=yes` names it");
    assert!(ty.factory_plant, "and the flag is what selected it");
    let (ty, _) = cloning_vats_building(&rules, &obs).expect("the vats are buildable");
    assert_eq!(ty.id.as_str(), "NACLON", "`Cloning=yes` names it");
    assert!(ty.cloning, "and the flag is what selected it");
    // The uplink's `Owner=` list names every house in the retail rules, so
    // the Soviet house may build it too: the flag, not the faction, decides.
    let (ty, _) = spy_satellite_building(&rules, &obs).expect("the uplink is buildable");
    assert_eq!(ty.id.as_str(), "GASPYSAT", "`SpySat=yes` names it");
    assert!(ty.spy_sat);

    // An American house has neither tree and is offered neither.
    let american = sim.interner.intern("Americans");
    let obs = Observation::new(&sim, american);
    assert!(
        industrial_plant_building(&rules, &obs).is_none(),
        "the Allied house cannot build the Soviet plant"
    );
    assert!(
        cloning_vats_building(&rules, &obs).is_none(),
        "and it cannot build the Yuri vats"
    );
}

#[test]
fn a_towers_armament_comes_from_its_own_weapons() {
    let Some((_sim, rules)) = arena(0xA17) else {
        return;
    };
    // The prism tower's `Primary=PrismShot` names `InvisibleHigh`, whose
    // `AA=` is no: it is a ground weapon, and the reading has to say so.
    let prism = rules.object("ATESLA").expect("the prism tower");
    let prism = armament(&rules, prism);
    assert!(prism.anti_ground, "the prism tower shoots ground");
    assert!(!prism.anti_air, "and it does not shoot aircraft");
    assert_eq!(prism.range, 8, "`Range=8` is eight cells");

    // The patriot's `Primary=RedEye2` names `AAHeatSeeker`, whose `AA=` is
    // yes: the anti-air tower the mix asks for.
    let patriot = rules.object("NASAM").expect("the patriot");
    let patriot = armament(&rules, patriot);
    assert!(patriot.anti_air, "the patriot shoots aircraft");
    assert!(!patriot.anti_ground, "and `AAHeatSeeker` is air-only");
    assert_eq!(patriot.range, 12, "`Range=12` is twelve cells");
}

#[test]
fn the_opening_is_power_then_barracks_then_income_then_tech() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("an Allied Construction Yard");
    // `GAREFN` and `GAPILE` both want `Prerequisite=POWER,GACNST`
    // (ini/rulesmd.ini:11731, :11692), so the plant is the first thing the
    // list can answer at all.
    let ty = {
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = plan::budget(&rules, &obs, &census, None);
        plan::answer(&rules, &obs, &census, &budget, None)
            .expect("a base with nothing but a yard wants something")
            .ty
    };
    assert!(
        rules.build_power_types.iter().any(|name| name == &ty.id),
        "the first structure is the plant: {}",
        ty.id
    );

    sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
        .expect("a power plant");
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(5_000);

    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    let ty = plan::answer(&rules, &obs, &census, &budget, None)
        .expect("a base with power wants the next thing")
        .ty;
    assert!(
        rules.build_barracks_types.iter().any(|name| name == &ty.id),
        "the first production building is the barracks: {}",
        ty.id
    );

    // The barracks on the map: the income, because the production building
    // now stands there.
    sim.spawn_object("GAPILE", "Americans", 24, 24, 255, &rules)
        .expect("a barracks");
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    let ty = plan::answer(&rules, &obs, &census, &budget, None)
        .expect("a base with soldiers wants the next thing")
        .ty;
    assert!(
        rules.build_refinery_types.iter().any(|name| name == &ty.id),
        "the bay comes before the war factory: {}",
        ty.id
    );

    // With the opening in place and money in the wallet, the list answers
    // the tech chain and not a tower: the war factory first, because the
    // lab's own `Prerequisite=GAWEAP,RADAR,GACNST`, and then the aircraft
    // plant that stands in for the radar.
    sim.spawn_object("GAREFN", "Americans", 20, 20, 255, &rules)
        .expect("a refinery");
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    let chosen = plan::answer(&rules, &obs, &census, &budget, None)
        .expect("an open tree is what the house buys next");
    assert_eq!(
        chosen.item,
        plan::Item::Weapons,
        "the war factory is the lab's own prerequisite"
    );
    assert!(
        !base_defenses(&rules, &obs)
            .iter()
            .any(|name| name == &chosen.ty.id),
        "not a tower: {}",
        chosen.ty.id
    );

    sim.spawn_object("GAWEAP", "Americans", 28, 24, 255, &rules)
        .expect("a war factory");
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    let chosen = plan::answer(&rules, &obs, &census, &budget, None)
        .expect("the aircraft plant is what the tree asks for next");
    assert_eq!(chosen.item, plan::Item::Aircraft, "the tech stage");
    assert_eq!(chosen.ty.id, "AMRADR", "the Americans' aircraft plant");
}

/// The ring is chosen by what a tower can shoot, not by what it costs.
///
/// Measured defect, 1v29 (team 3): every `Defense` answer was `NASAM`, the
/// anti-air launcher, because the pick was `max_by_key(cost)` and the
/// launcher is the dearer of the two cheap Allied towers. Its missile is
/// `AG=no`, so the ring could not touch the ground, and the loss ledger is
/// 31 riflemen killed by `HTNK` and 20 objects by `NABNKR`. `[GAPILL]` is
/// the Allied tower that shoots ground.
#[test]
fn a_ground_tower_is_preferred_to_a_dearer_anti_air_one() {
    let Some((mut sim, rules)) = arena(0xDEF1) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    // The yard and a barracks: `[GAPILL] Prerequisite=BARRACKS,GACNST` and
    // `[NASAM]` the same list, so both are buildable and the choice is the
    // pick's own.
    sim.spawn_object("GACNST", "Americans", 12, 12, 255, &rules)
        .expect("a construction yard");
    sim.spawn_object("GAPILE", "Americans", 20, 20, 255, &rules)
        .expect("a barracks");
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let (ty, _) = defense_building(&rules, &obs, &census).expect("a tower the house can build");
    let armed = armament(&rules, ty);
    assert!(
        armed.anti_ground,
        "the ring has to answer armour; {} only reaches the air \
         (anti_air={}, range={})",
        ty.id, armed.anti_air, armed.range
    );
}

/// A structure the yard has finished and not yet put down is a structure the
/// house owns. Counting the map was how an opening bought two power plants:
/// the second was queued in the frames the first spent waiting for its cell.
#[test]
fn a_structure_waiting_for_a_cell_is_not_bought_again() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("an Allied Construction Yard");
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(5_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    // The plant is built and standing in the yard, waiting for its cell.
    let plant = sim.interner().get("GAPOWR").expect("the power plant type");
    brain.census.lines[crate::sim::strategy::assist::census::LINE_BUILDING].ready = Some(plant);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &brain.census, None);
    let mut out = Outbox::default();
    spend(&mut brain, &rules, &obs, &budget, &mut out);

    assert!(
        !out.intents
            .iter()
            .any(|intent| matches!(intent, Intent::QueueProduction { .. })),
        "the yard is holding a plant, not asking for a second: {:?}",
        out.intents
    );
}

#[test]
fn ap020_r2_blocked_refinery_yields_to_legal_barracks(){
    let (mut sim,rules)=arena(0xA202).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    for (name,x,y) in [("GACNST",8u16,8u16),("GAPOWR",16,8)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("opening core");
    }
    let obs=Observation::new(&sim,owner);
    let census=ledger(&rules,&sim,owner);
    let budget=Budget{free:10000,committed:0,income:Some(0)};
    assert_eq!(next_building(&rules,&obs,&census,&budget,None).unwrap().item,Item::Refinery);
    let blocked=|ty:&ObjectType,_:InternedId|!ty.resource_destination;
    let next=next_building_for(&rules,&obs,&census,&budget,Some(2),|_|true,false,&blocked)
        .expect("a blocked refinery must not hide a legal next step");
    // A blocked refinery must no longer be the answer. A power plant may come
    // first: the native power-reserve rule now lets spare capacity decide
    // order, and one plant does not clear it. What matters here is that the
    // blocked refinery yielded rather than being repeated.
    assert_ne!(next.item,Item::Refinery);
}

#[test]
fn ap020_r2_captured_radar_provider_counts_even_without_named_preference(){
    let (mut sim,rules)=arena(0xA203).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    let provider=rules.prerequisite_list(Group::Radar).iter().find_map(|entry|{
        let Prerequisite::Building(index)=*entry else{return None;};
        rules.type_array_at(ObjectCategory::Building,index)
    }).expect("a native RADAR prerequisite provider");
    sim.spawn_object(&provider.id,"Americans",24,24,255,&rules).expect("captured provider");
    let obs=Observation::new(&sim,owner);
    let census=ledger(&rules,&sim,owner);
    assert!(owned_core(&rules,&obs,&census,&[],Group::Radar)>0);
}

#[test]
fn ap020_r5b_restricted_optional_tree_yields_to_native_core(){
    let (mut sim,rules)=arena(0xA208).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    for (name,x,y) in [("GACNST",8u16,8u16),("GAPOWR",16,8)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("opening core");
    }
    let obs=Observation::new(&sim,owner);
    let census=ledger(&rules,&sim,owner);
    let budget=Budget{free:10000,committed:0,income:Some(0)};
    let limited=|ty:&ObjectType,_:InternedId|!research_type(&rules,ty);
    let chosen=next_building_for(&rules,&obs,&census,&budget,Some(6),|_|true,false,&limited)
        .expect("legal economy must not wait for a prohibited lab");
    assert_eq!(chosen.item,Item::Refinery);
}

/// Losing the *last* refinery is an emergency even when advanced tech and
/// barracks still stand. A passive defense tower cannot precede recovery.
#[test]
fn a_base_without_a_refinery_rebuilds_income_before_defenses() {
    let Some((mut sim, rules)) = arena(0xB17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, rx, ry) in [
        ("GACNST", 8u16, 8u16),
        ("GAPOWR", 16, 8),
        ("GAPILE", 8, 16),
        ("GAWEAP", 16, 16),
    ] {
        sim.spawn_object(name, "Americans", rx, ry, 255, &rules)
            .unwrap_or_else(|| panic!("spawn {name}"));
    }
    let census = ledger(&rules, &sim, owner);
    assert_eq!(census.refineries, 0);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, Some(0));
    let chosen = next_building(&rules, &obs, &census, &budget, None)
        .expect("refinery can be rebuilt");
    assert_eq!(chosen.item, Item::Refinery,
        "income restoration must outrank a first turret");
}

/// A surviving refinery with no miner and no vehicle factory needs the
/// factory that makes miners *before* the normal tech or turret plan.
#[test]
fn zero_harvesters_without_a_war_factory_rebuilds_the_miner_line() {
    let Some((mut sim, rules)) = arena(0xC17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, x, y) in [
        ("GACNST", 8_u16, 8_u16),
        ("GAPOWR", 16, 8),
        ("GAREFN", 8, 16),
    ] {
        sim.spawn_object(name, "Americans", x, y, 255, &rules)
            .unwrap_or_else(|| panic!("spawn {name}"));
    }
    let census = ledger(&rules, &sim, owner);
    assert_eq!(census.harvesters, 0);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, Some(0));
    let chosen = next_building(&rules, &obs, &census, &budget, None)
        .expect("a war factory can restart the mine supply");
    assert_eq!(chosen.item, Item::Weapons);
}

/// The tech buildings are not what the harvester reserve is holding money
/// back for.
///
/// `earns_its_keep` knew only about power, income and the war factory, so a
/// house short of a harvester refused to buy the lab — and a house that
/// never buys the lab never gets the rest of the tree, which is how a match
/// ended with no lab and no aircraft either. The lab is income one step
/// removed: `[GAOREP] Prerequisite=GATECH,PROC,GACNST` is the oil derrick.
#[test]
fn the_tech_buildings_are_not_what_the_harvester_reserve_holds_money_for() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    let obs = Observation::new(&sim, owner);
    for name in ["GATECH", "AMRADR"] {
        let ty = obs
            .type_id(name)
            .and_then(|type_id| obs.object_type(&rules, type_id))
            .unwrap_or_else(|| panic!("{name} is in the rules"));
        assert!(
            earns_its_keep(&rules, ty),
            "{name} is not paid for out of the harvester reserve"
        );
    }
}

/// The aircraft plant comes from the rules, not from a name list: the only
/// two buildings with `Factory=AircraftType` in the retail rules are
/// `GAAIRC` and `AMRADR`, and which one a house may build is `CanBuild`'s
/// answer. A side with neither — the Soviets, whose "air headquarters" is
/// the `NARADR` radar tower with no production — gets no aircraft, because
/// the rules give it none.
#[test]
fn the_aircraft_plant_is_the_rules_aircraft_factory() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (8u16, 8u16)),
        ("GAPOWR", (12, 8)),
        // `[AMRADR] Prerequisite=GAREFN,GACNST`.
        ("GAREFN", (16, 8)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let (plant, _) = line_factory(&rules, &obs, &census, ProductionCategory::Aircraft)
        .expect("the Americans have an aircraft plant");
    assert_eq!(plant.id, "AMRADR");
    assert_eq!(plant.factory_type(), Some(FactoryType::AircraftType));

    // Once it stands there is nothing more to build for that line.
    sim.spawn_object("AMRADR", "Americans", (16u16, 16u16).0, 16, 255, &rules)
        .expect("the plant");
    let census = ledger(&rules, &sim, owner);
    assert!(
        line_factory(
            &rules,
            &Observation::new(&sim, owner),
            &census,
            ProductionCategory::Aircraft
        )
        .is_none(),
        "the line's plant already stands"
    );
}

/// Two refineries are the cap. A third bay is the dearest structure in the
/// game and pays only once the harvesters to fill it exist, so a house that
/// keeps buying them never gets an army.
#[test]
fn the_third_refinery_is_off_the_table() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    sim.spawn_object("GAPOWR", "Americans", 12, 16, 255, &rules)
        .expect("a power plant");
    for cell in [(20u16, 20u16), (24, 24)] {
        sim.spawn_object("GAREFN", "Americans", cell.0, cell.1, 255, &rules)
            .expect("a refinery");
    }
    let census = ledger(&rules, &sim, owner);
    assert_eq!(census.refineries, 2, "two bays stand");
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    assert!(
        plan::answer(&rules, &obs, &census, &budget, None).is_none_or(|chosen| !rules
            .build_refinery_types
            .iter()
            .any(|name| name == &chosen.ty.id)),
        "a third refinery is not what the base builds next"
    );
}

/// One war factory is the target; the second is a surplus decision. A base
/// that buys two lines before it has an army has bought throughput nothing
/// is spending.
#[test]
fn the_second_war_factory_waits_for_a_surplus() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    sim.spawn_object("GAPOWR", "Americans", 12, 16, 255, &rules)
        .expect("a power plant");
    sim.spawn_object("GAREFN", "Americans", 20, 20, 255, &rules)
        .expect("a refinery");
    sim.spawn_object("GAPILE", "Americans", 24, 24, 255, &rules)
        .expect("a barracks");
    sim.spawn_object("GAWEAP", "Americans", 28, 28, 255, &rules)
        .expect("a war factory");
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(2_000);

    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    assert!(
        plan::answer(&rules, &obs, &census, &budget, None).is_none_or(|chosen| !rules
            .build_weapons_types
            .iter()
            .any(|name| name == &chosen.ty.id)),
        "a poor house with one war factory does not start another"
    );
}

/// A plant that is still building supplies its `Power=` scaled by the
/// health it has built, so the balance reads a brownout for as long as the
/// plant is being built. The base used to answer that with a second plant:
/// the opening became two plants and one refinery, which is a base that
/// paid for power it did not need.
#[test]
fn a_plant_that_is_building_is_the_plant_the_base_was_short_of() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    sim.spawn_object("GAREFN", "Americans", 20, 20, 255, &rules)
        .expect("a refinery");

    let mut census = ledger(&rules, &sim, owner);
    let plant = sim.interner().get("GAPOWR").expect("the plant's id");
    census.lines[crate::sim::strategy::assist::census::LINE_BUILDING].product = Some(plant);
    let obs = Observation::new(&sim, owner);
    assert!(
        obs.power_balance() < 0,
        "the plant on the line supplies nothing yet: {}",
        obs.power_balance()
    );
    assert!(
        !plan::power_short(&rules, &obs, &census),
        "the plant it is building is the plant it was short of"
    );
}

/// A structure the enemy destroyed is a structure the base buys again: the
/// list counts what *stands*, so a nuclear missile that takes the plant
/// leaves a house that answers `Power` on the next frame. This is the
/// whole of "it does not rebuild after a strike" — no plan step is
/// remembered past the object's own life.
#[test]
fn a_plant_that_was_destroyed_is_the_plant_the_base_buys_again() {
    let Some((mut sim, rules)) = arena(0xB01) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    let chosen = next_building(&rules, &obs, &census, &budget, None)
        .expect("a base with no plant still has something to build");
    assert_eq!(
        chosen.item,
        plan::Item::Power,
        "the plant the base never had is the plant it buys"
    );

    // The same base with its plant standing: the step is answered.
    sim.spawn_object("GAPOWR", "Americans", 24, 20, 255, &rules)
        .expect("a plant");
    let census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = plan::budget(&rules, &obs, &census, None);
    let chosen = next_building(&rules, &obs, &census, &budget, None);
    assert!(
        chosen.is_none_or(|chosen| chosen.item != plan::Item::Power),
        "a plant that stands is not bought twice"
    );
}

/// The country gate is the rules': the GI's Owner list names the Allied
/// countries and the conscript's names the Soviet ones, so an American
/// house does not own a conscript and a Russian house does not own a GI.
#[test]
fn a_house_does_not_own_the_other_side_s_units() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let mut sim = crate::sim::world::Simulation::new();
    let american = sim.interner.intern("Americans");
    let russian = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            american,
            0,
            Some(american),
            true,
            0,
            10,
        ));
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            russian,
            0,
            Some(russian),
            false,
            0,
            10,
        ));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let gi = rules.object("E1").expect("the GI");
    let cona = rules.object("CONA").expect("the conscript");

    let obs = Observation::new(&sim, american);
    assert_eq!(
        obs.country().as_deref(),
        Some("Americans"),
        "the house has a country"
    );
    assert!(
        house_owns(&rules, &obs, gi),
        "the GI is the American house's own"
    );
    assert!(!house_owns(&rules, &obs, cona), "and the conscript is not");

    let obs = Observation::new(&sim, russian);
    assert!(
        house_owns(&rules, &obs, cona),
        "the conscript is the Russian house's own"
    );
    assert!(!house_owns(&rules, &obs, gi), "and the GI is not");
}
/// The building the plot step buys is the one the rules say grants a
/// strike, not a name list of ours: `[GAWEAT] SuperWeapon=
/// LightningStormSpecial` and `[NAMISL] SuperWeapon=NukeSpecial` are the
/// same answer through different keys, and a power plant grants nothing.
#[test]
fn a_superweapon_plot_grants_a_strike_and_a_power_plant_does_not() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let weather = rules.object("GAWEAT").expect("the allied plot");
    assert!(
        grants_a_strike(&rules, weather),
        "the weather controller is a strike"
    );
    let plant = rules.object("GAPOWR").expect("the plant");
    assert!(!grants_a_strike(&rules, plant), "a power plant is not");
    let lab = rules.object("GATECH").expect("the lab");
    assert!(!grants_a_strike(&rules, lab), "and neither is the lab");
}
