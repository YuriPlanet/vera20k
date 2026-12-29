//! Live spatial compute scheduling for native offline skirmish.
//!
//! This is a bridge toward federated ownership, NOT independent world state.
//! Native phase inputs are still immutable views of the coordinator world.
//! Workers compute real native decisions by spatial tile. The coordinator
//! repacks decisions into original candidate order, so native ordered cell
//! claims, synchronous receivers, RNG and global authority are unchanged.
//! No lookahead, guessed effects, or delayed cross-object writes.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use super::Simulation;
use crate::sim::entity_store::RegionalCohortSchedule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeMode {
    Ordinary,
    Serial,
    Parallel,
}

impl ComputeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::Serial => "serial",
            Self::Parallel => "parallel",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComputeConfig {
    pub mode: ComputeMode,
    pub tile_side: u16,
}

impl ComputeConfig {
    pub const ORDINARY: Self = Self { mode: ComputeMode::Ordinary, tile_side: 64 };

    pub fn region(self, x: u16, y: u16) -> (u16, u16) {
        debug_assert!(self.tile_side > 0);
        (x / self.tile_side, y / self.tile_side)
    }

    fn enabled(self) -> Option<Self> {
        (self.mode != ComputeMode::Ordinary && (8..=512).contains(&self.tile_side))
            .then_some(self)
    }
}

/// Per-phase actual work, never part of native gameplay or save/hash state.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlanReport {
    pub candidates: usize,
    pub regions: usize,
    pub unresolved: usize,
    pub jobs: usize,
    pub scheduled_groups: usize,
    pub coalesced_jobs: usize,
    pub threads: usize,
    /// Actual wall-clock overlap of jobs in different tiles on different
    /// OS threads. Not CPU time, a speedup claim, or state isolation proof.
    pub cross_region_overlap: bool,
    pub elapsed_us: u128,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ComputeEvidence {
    pub movement_phases: u64,
    pub combat_phases: u64,
    pub projectile_phases: u64,
    pub candidates: u64,
    pub multi_region_phases: u64,
    pub cross_region_overlap_phases: u64,
    pub unresolved: u64,
    pub max_regions: usize,
    pub max_threads: usize,
    pub grouped_phases: u64,
    pub coalesced_jobs: u64,
}

impl ComputeEvidence {
    pub fn add(&mut self, other: Self) {
        self.movement_phases += other.movement_phases;
        self.combat_phases += other.combat_phases;
        self.projectile_phases += other.projectile_phases;
        self.candidates += other.candidates;
        self.multi_region_phases += other.multi_region_phases;
        self.cross_region_overlap_phases += other.cross_region_overlap_phases;
        self.unresolved += other.unresolved;
        self.max_regions = self.max_regions.max(other.max_regions);
        self.max_threads = self.max_threads.max(other.max_threads);
        self.grouped_phases += other.grouped_phases;
        self.coalesced_jobs += other.coalesced_jobs;
    }

    fn record(&mut self, phase: Phase, report: PlanReport) {
        match phase {
            Phase::Movement => self.movement_phases += 1,
            Phase::Combat => self.combat_phases += 1,
            Phase::Projectile => self.projectile_phases += 1,
        }
        self.candidates += report.candidates as u64;
        self.multi_region_phases += (report.regions > 1) as u64;
        self.cross_region_overlap_phases += report.cross_region_overlap as u64;
        self.unresolved += report.unresolved as u64;
        self.max_regions = self.max_regions.max(report.regions);
        self.max_threads = self.max_threads.max(report.threads);
        self.grouped_phases += u64::from(report.coalesced_jobs > 0);
        self.coalesced_jobs += report.coalesced_jobs as u64;
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Phase { Movement, Combat, Projectile }

fn process_config() -> ComputeConfig {
    // Desktop and native headless only; the ordinary path is unchanged on wasm.
    if cfg!(target_arch = "wasm32") { return ComputeConfig::ORDINARY; }
    static CONFIG: std::sync::OnceLock<ComputeConfig> = std::sync::OnceLock::new();
    *CONFIG.get_or_init(|| {
        let raw = std::env::var("VERA20K_SPATIAL_COMPUTE").unwrap_or_default();
        let mode = match raw.as_str() {
            "" | "ordinary" => ComputeMode::Ordinary,
            "serial" => ComputeMode::Serial,
            "parallel" => ComputeMode::Parallel,
            _ => {
                log::error!("invalid VERA20K_SPATIAL_COMPUTE={raw:?}; spatial compute not enabled");
                return ComputeConfig::ORDINARY;
            }
        };
        if mode == ComputeMode::Ordinary { return ComputeConfig::ORDINARY; }
        let tile_side = match std::env::var("VERA20K_SPATIAL_TILE") {
            Ok(s) => match s.parse::<u16>() {
                Ok(side) if (8..=512).contains(&side) => side,
                _ => {
                    log::error!("invalid VERA20K_SPATIAL_TILE={s:?}; spatial compute not enabled");
                    return ComputeConfig::ORDINARY;
                }
            },
            Err(_) => 64,
        };
        log::info!("spatial_compute_configured mode={} tile={} authority=single_world",
            mode.label(), tile_side);
        ComputeConfig { mode, tile_side }
    })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_SCOPE: std::cell::RefCell<Option<(ComputeConfig, ComputeEvidence, bool, bool, bool)>> =
        const { std::cell::RefCell::new(None) };
}

/// Scoped overrides permit three actual native worlds to be compared in one
/// process without modifying the process environment or any gameplay state.
#[cfg(any(test, feature = "test-support"))]
pub fn with_config_for_test<T>(
    config: ComputeConfig, f: impl FnOnce() -> T,
) -> (T, ComputeEvidence) {
    with_storage_for_test(config,false,false,false,f)
}

#[cfg(any(test, feature = "test-support"))]
pub fn with_regional_config_for_test<T>(
    config: ComputeConfig, f: impl FnOnce() -> T,
) -> (T, ComputeEvidence) {
    with_storage_for_test(config,true,false,false,f)
}

#[cfg(any(test, feature = "test-support"))]
pub fn with_migrating_config_for_test<T>(
    config:ComputeConfig,f:impl FnOnce()->T,
)->(T,ComputeEvidence) {
    with_storage_for_test(config,true,true,false,f)
}

#[cfg(any(test,feature="test-support"))]
pub fn with_regional_world_config_for_test<T>(config:ComputeConfig,f:impl FnOnce()->T)->(T,ComputeEvidence) {
    with_storage_for_test(config,true,true,true,f)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static COHORT_TEST_SCOPE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Real regional-world mode with the optional observed-cohort assignment.
#[cfg(any(test, feature = "test-support"))]
pub fn with_regional_cohort_config_for_test<T>(config: ComputeConfig, f: impl FnOnce() -> T)
    -> (T, ComputeEvidence)
{
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) { COHORT_TEST_SCOPE.with(|scope| scope.set(false)); }
    }
    COHORT_TEST_SCOPE.with(|scope| {
        assert!(!scope.replace(true), "nested cohort test scope");
    });
    let _reset = Reset;
    with_regional_world_config_for_test(config, f)
}

#[cfg(all(test,tests_sim_world_p_s))]
thread_local! {
    static NATIVE_FLIGHT_TRACE:std::cell::Cell<Option<ComputeMode>>=const {std::cell::Cell::new(None)};
}

#[cfg(all(test,tests_sim_world_p_s))]
pub(crate) fn native_flight_trace_mode_for_test()->Option<ComputeMode> {
    NATIVE_FLIGHT_TRACE.with(|scope|scope.get())
}

#[cfg(all(test,tests_sim_world_p_s))]
pub(crate) fn with_native_flight_trace_for_test<T>(mode:ComputeMode,f:impl FnOnce()->T)->T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {NATIVE_FLIGHT_TRACE.with(|scope|scope.set(None));}
    }
    NATIVE_FLIGHT_TRACE.with(|scope| {
        assert!(scope.get().is_none(),"nested native flight trace");
        scope.set(Some(mode));
    });
    let _reset=Reset;
    f()
}

#[cfg(any(test, feature = "test-support"))]
fn with_storage_for_test<T>(
    config: ComputeConfig, regional:bool, migrate:bool, world:bool, f: impl FnOnce() -> T,
) -> (T, ComputeEvidence) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) { TEST_SCOPE.with(|s| { s.borrow_mut().take(); }); }
    }
    TEST_SCOPE.with(|s| {
        assert!(s.borrow().is_none(), "nested spatial compute test scope");
        *s.borrow_mut() = Some((config, ComputeEvidence::default(),regional,migrate,world));
    });
    let _reset = Reset;
    let value = f();
    let (_, evidence, _, _, _) = TEST_SCOPE.with(|s| s.borrow_mut().take().unwrap());
    (value, evidence)
}

/// Observed synchronous dependencies in the actual current native state.
/// Incomplete by design: absence of an edge NEVER authorizes execution.
/// Path reservations, future movement, recursive receivers, managers,
/// cargo, terrain/bridge changes, RNG and House dependencies are not closed.
#[derive(Debug,Clone,Default,PartialEq,Eq)]
pub struct RegionalDependencySnapshot {
    pub edges:std::collections::BTreeSet<((i32,i32),(i32,i32))>,
    /// Known participating physical chunks, including isolated actors.
    pub observed_regions: std::collections::BTreeSet<(i32, i32)>,
    pub retained_expiry_links: u64,
    pub shared_anim_holder_links: u64,
    pub bridge_active_records: u64,
    pub bridge_inactive_records: u64,
    pub bridge_endpoint_links: u64,
    pub zone_bridge_endpoint_links: u64,
    /// Retained nonzero Foot history probes, not reconstructed byte contributions.
    pub neighbor_receiver_links: u64,
    pub neighbor_dummy_probes: u64,
    pub cell_links:u64,
    pub air_slot_links:u64,
    pub air_cache_links:u64,
    /// A mismatched cached cell is not necessarily a corrupt state: native
    /// same-owner claims can clear the actual slot and retain the cache.
    pub air_cache_mismatches:u64,
    pub air_tracker_links:u64,
    pub air_tracker_shared_buckets:u64,
    pub air_tracker_bucket_owner_links:u64,
    pub radio_links:u64,
    pub parasite_links:u64,
    pub temporal_links:u64,
    pub mind_control_links:u64,
    pub target_links:u64,
    pub projectile_links:u64,
    pub unresolved:u64,
    pub navigation_links:u64,
    pub path_claims:u64,
    pub cargo_links:u64,
    pub manager_links:u64,
    pub reservation_cells:u64,
    pub radar_dirty_cells:u64,
    pub path_conflicts:u64,
}
/// Full-frame admission is intentionally fail-closed. Known references
/// are not a complete forecast of synchronous effects and future claims.
/// This report cannot be used as a worker capability.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct RegionalFrameEligibility {
    pub independent_frame_eligible:bool,
    pub unresolved_links:u64,
    pub observed_cross_owner_edges:usize,
    pub ordered_reasons:&'static [&'static str],
}
impl RegionalDependencySnapshot {
    pub fn full_frame_eligibility(&self)->RegionalFrameEligibility {
        RegionalFrameEligibility{
            independent_frame_eligible:false,
            unresolved_links:self.unresolved,
            observed_cross_owner_edges:self.edges.len(),
            ordered_reasons:&["recursive_receivers","future_native_path_admission",
                "terrain_zone_publication","air_slot_and_tracker_notifications","house_economy_diplomacy","global_rng_and_logic",
                "unclosed_manager_and_extension_callbacks"],
        }
    }
    fn link(&mut self,a:(i32,i32),b:Option<(i32,i32)>) {
        self.observed_regions.insert(a);
        if let Some(b)=b {
            self.observed_regions.insert(b);
            if a!=b {self.edges.insert(if a<b {(a,b)} else {(b,a)});}
        } else {self.unresolved+=1;}
    }

    /// Deterministic connected components of OBSERVED references at this
    /// completed-frame boundary. Recomputed from scratch so removed links
    /// cease to connect components; this is neither a merge/split decision
    /// nor a permission to advance a region. Unknown receivers, future
    /// mutations and global dependencies still forbid independent frames.
    pub fn observed_cohorts(&self) -> Vec<Vec<(i32, i32)>> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut neighbours = BTreeMap::<_, Vec<_>>::new();
        for &(a, b) in &self.edges {
            neighbours.entry(a).or_default().push(b);
            neighbours.entry(b).or_default().push(a);
        }
        let mut remaining: BTreeSet<_> = self.observed_regions.iter().copied()
            .chain(neighbours.keys().copied()).collect();
        let mut cohorts = Vec::new();
        while let Some(first) = remaining.pop_first() {
            let mut pending = vec![first];
            let mut cohort = Vec::new();
            while let Some(region) = pending.pop() {
                cohort.push(region);
                if let Some(other) = neighbours.get(&region) {
                    for &next in other {
                        if remaining.remove(&next) { pending.push(next); }
                    }
                }
            }
            cohort.sort_unstable();
            cohorts.push(cohort);
        }
        cohorts
    }

}

impl Simulation {
    /// Install an explicit per-session spatial mode before tick zero. This
    /// is the product opt-in used by native clients and the dedicated
    /// server; `Ordinary`/classic leaves every legacy behavior untouched.
    pub fn set_spatial_compute_mode(&mut self, mode: ComputeMode, tile_side: u16) -> Result<(), String> {
        if mode == ComputeMode::Ordinary {
            // Classic can only be selected before the native clock or regional
            // storage exists. Returning early after tick zero/storage would
            // leave regional columns installed while reporting Ordinary.
            if self.session.tick() != 0 || self.session.binary_frame() != 0
                || self.substrate.entities.regional_storage_enabled()
            {
                return Err("classic spatial mode must be selected before the first tick and before regional storage".into());
            }
            self.session_spatial = None;
            return Ok(());
        }
        if !(8..=512).contains(&tile_side) {
            return Err("spatial tile side must be between 8 and 512".into());
        }
        if self.session.tick() != 0 || self.session.binary_frame() != 0 {
            return Err("spatial mode must be configured before the first tick".into());
        }
        if self.substrate.entities.regional_storage_enabled() {
            return Err("spatial storage already installed".into());
        }
        self.session_spatial = Some(ComputeConfig { mode, tile_side });
        Ok(())
    }

    pub fn spatial_compute_mode(&self) -> ComputeMode {
        self.spatial_compute_config().map_or(ComputeMode::Ordinary, |config| config.mode)
    }

    /// Cumulative real native movement/combat planning evidence for this
    /// session. Never saved, hashed, or used for gameplay admission.
    pub fn spatial_compute_evidence(&self) -> ComputeEvidence {
        self.spatial_compute_evidence
    }

    pub(crate) fn record_spatial_plan(
        &mut self, config: ComputeConfig, frame: u32, phase: Phase, report: PlanReport,
    ) {
        record(config, frame, phase, report);
        self.spatial_compute_evidence.record(phase, report);
    }

    pub fn regional_world_columns_summary(&self)->[Option<(usize,usize)>;4] {
        [self.substrate.occupancy.regional_summary(),
         self.substrate.raw_cell_occupation.regional_summary(),
         self.substrate.hidden_occupation.regional_summary(),
         self.substrate.air_slots.regional_summary()]
    }

    pub fn regional_dependency_snapshot(&self,tile:u16)->RegionalDependencySnapshot {
        assert!((8..=512).contains(&tile));
        let mut snapshot=RegionalDependencySnapshot::default();
        let entities=&self.substrate.entities;
        let mut path_claimants=std::collections::BTreeMap::<(u16,u16),(i32,i32)>::new();
        let mut anim_holder_roots=BTreeMap::<u64,(i32,i32)>::new();
        let owner=|id|entities.regional_owner(id).map(|(x,y)|(i32::from(x),i32::from(y)));
        self.substrate.occupancy.visit_memberships(|(x,y),id|{
            snapshot.cell_links+=1;
            snapshot.link((i32::from(x/tile),i32::from(y/tile)),owner(id));
        });
        // The actual AirSlot row and the Foot's cached Cell are independent
        // links. Do not infer/cache-update one from the other's coordinates.
        let air_owner=|cell:(i16,i16)|self.substrate.air_slots.regional_cell_owner(cell)
            .map(|(x,y)|(i32::from(x),i32::from(y)));
        for (x,y,id) in self.substrate.air_slots.entries() {
            snapshot.air_slot_links+=1;
            if let Some(cell_region)=air_owner((x as i16,y as i16)) {
                snapshot.link(cell_region,owner(id));
            }else{snapshot.unresolved+=1;}
        }
        use vera20k_sim_world::sim::game_entity::foot_air_state::NATIVE_NULL_CELL;
        // Observe the real retained query bucket rather than deriving it
        // from current position. Connect all participating physical owners
        // in a star (linear, not an all-pairs edge explosion). This is a
        // shared ordering dependency, not an execution grant.
        let mut tracker_owners = std::collections::BTreeMap::<u16,
            std::collections::BTreeSet<(i32, i32)>>::new();
        for id in entities.airborne_ids() {
            if let Some(region) = owner(id)
                && let Some(bucket) = entities.get(id).and_then(|a| a.air_spatial_bucket())
            {
                tracker_owners.entry(bucket).or_default().insert(region);
            } else { snapshot.unresolved += 1; }
        }
        for owners in tracker_owners.values() {
            if owners.len() > 1 {
                snapshot.air_tracker_shared_buckets += 1;
                let mut owners = owners.iter().copied();
                let first = owners.next().expect("shared tracker bucket");
                for other in owners {
                    snapshot.air_tracker_bucket_owner_links += 1;
                    snapshot.link(first, Some(other));
                }
            }
        }
        for (id,actor,_) in entities.iter_with_hot() {
            let Some(region)=owner(id) else {snapshot.unresolved+=1;continue;};
            snapshot.observed_regions.insert(region);
            // Foot+55C is historical, not necessarily the current position.
            // Resolve only the observed nonzero history's possible real
            // receivers without stamping Dummy or reconstructing counts.
            let source = actor.navigation.neighbor_state().cell();
            if source != (0, 0) && !entities.in_limbo(id)
                && actor.category() != crate::map::entities::EntityCategory::Structure
                && let Some(terrain) = self.map.resolved_terrain.as_ref()
                && self.map.overlay_grid.is_some()
            {
                for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
                    let remote = terrain.native_fixed_cell_index(
                        source.0.wrapping_add(dx as i16), source.1.wrapping_add(dy as i16))
                        .map(|index| terrain.draw_cell_at(index))
                        .filter(|cell| cell.rx < terrain.width() && cell.ry < terrain.height())
                        .map(|cell| (i32::from(cell.rx / tile), i32::from(cell.ry / tile)));
                    if remote.is_some() { snapshot.neighbor_receiver_links += 1; }
                    else { snapshot.neighbor_dummy_probes += 1; }
                    snapshot.link(region, remote);
                }
            }
            // Shared live Anim identities link holder chunks, without
            // assigning a physical owner to the coordinator's Anim store.
            for anim in actor.held_anims().collect::<std::collections::BTreeSet<_>>() {
                if self.substrate.anims.contains_key(anim) {
                    let first=*anim_holder_roots.entry(anim).or_insert(region);
                    if first!=region {
                        snapshot.shared_anim_holder_links+=1;
                        snapshot.link(first,Some(region));
                    }
                } else {
                    snapshot.unresolved+=1;
                }
            }
            let cached=actor.air_slot_cell();
            if cached!=NATIVE_NULL_CELL {
                snapshot.air_cache_links+=1;
                snapshot.link(region,air_owner(cached));
                let holder=self.substrate.air_slots.holder(cached.0 as u16,cached.1 as u16);
                if holder!=Some(id) {
                    snapshot.air_cache_mismatches+=1;
                    if let Some(holder)=holder {snapshot.link(region,owner(holder));}
                }
            }
            // The tracker remains globally ordered. The observed link is
            // geographic, not a grant to mutate the tracker or a future slot.
            let tracked=actor.air_tracker_cell();
            if tracked!=NATIVE_NULL_CELL {
                snapshot.air_tracker_links+=1;
                let remote=self.map.resolved_terrain.as_ref().and_then(|terrain|{
                    let x=u16::try_from(tracked.0).ok()?;
                    let y=u16::try_from(tracked.1).ok()?;
                    terrain.cell(x,y)?;
                    Some((i32::from(x/tile),i32::from(y/tile)))
                });
                snapshot.link(region,remote);
            }
            if let Some(target)=entities.attack_target_of(id) {
                snapshot.target_links+=1;
                let remote=match target {
                    crate::sim::combat::TargetKind::Entity(target)=>owner(target),
                    crate::sim::combat::TargetKind::Cell(x,y)=>Some((i32::from(x/tile),i32::from(y/tile))),
                };
                snapshot.link(region,remote);
            }
            let nav=&actor.navigation;
            for target in [nav.nav_com(),nav.nav_com_aux(),nav.suspended_nav_com()].into_iter().flatten()
                .chain(nav.nav_queue().iter().copied()).chain(nav.nav_list().iter().copied()) {
                snapshot.navigation_links+=1;
                let remote=match target {
                    crate::sim::components::NavTargetRef::Object{id}=>owner(id),
                    crate::sim::components::NavTargetRef::Cell{rx,ry}=>Some((i32::from(rx/tile),i32::from(ry/tile))),
                };
                snapshot.link(region,remote);
            }
            // Replay the retained native path window, not a guessed
            // straight line. These are potential path claims, not
            // admission tokens or proof that a future route is fixed.
            let path=nav.path_replay();
            let remaining=path.remaining_directions();
            if !remaining.is_empty() {
                if let Some((x,y))=path.reference_cell() {
                    let (mut x,mut y)=(i32::from(x),i32::from(y));
                    for &dir in remaining {
                        let Some(&(dx,dy))=crate::util::direction::DIRECTION_DELTAS.get(usize::from(dir)) else {
                            snapshot.unresolved+=1;break;
                        };
                        x+=i32::from(dx);y+=i32::from(dy);
                        snapshot.path_claims+=1;
                        let remote=self.map.resolved_terrain.as_ref().and_then(|terrain|{
                            let (rx,ry)=(u16::try_from(x).ok()?,u16::try_from(y).ok()?);
                            terrain.cell(rx,ry)?;
                            if let Some(previous)=path_claimants.insert((rx,ry),region) {
                                if previous!=region {
                                    snapshot.path_conflicts+=1;
                                    snapshot.link(region,Some(previous));
                                }
                            }
                            Some((i32::from(rx/tile),i32::from(ry/tile)))
                        });
                        snapshot.link(region,remote);
                    }
                } else {snapshot.unresolved+=1;}
            }
            let role=actor.passenger_role();
            for target in [role.inside_transport_id(),role.transporter(),actor.pending_entry(),actor.bunker.occupant(),actor.bunker.link().installed_in()]
                .into_iter().flatten()
                .chain(role.cargo().into_iter().flat_map(|c|c.passengers().iter().copied()))
                .chain(role.occupants().ids().iter().copied()) {
                snapshot.cargo_links+=1;
                snapshot.link(region,owner(target));
            }
            // Observe the actual recursive receiver references even if
            // the cold actor has no current attack or navigation target.
            for other in actor.seldom.radio_contacts.iter_live() {
                snapshot.radio_links += 1;
                snapshot.link(region, owner(other));
            }
            for other in [actor.parasite().eater(),
                actor.parasite().class().and_then(|class| class.victim())].into_iter().flatten() {
                snapshot.parasite_links += 1;
                snapshot.link(region, owner(other));
            }
            let temporal = actor.temporal();
            for other in temporal.chain_head().into_iter().chain(temporal.link().into_iter()
                .flat_map(|link| [link.target(), link.prev(), link.next()].into_iter().flatten())) {
                snapshot.temporal_links += 1;
                snapshot.link(region, owner(other));
            }
            if let Some(controller) = actor.seldom.mind_control.controller() {
                snapshot.mind_control_links += 1;
                snapshot.link(region, owner(controller));
            }
            // The native PointerExpired receiver reads these retained
            // references even when the active attack/NavCom has changed.
            for target in [actor.archive_target(), actor.seldom.suspended_attack_target.target()]
                .into_iter().flatten()
            {
                snapshot.retained_expiry_links += 1;
                let remote = match target {
                    crate::sim::combat::TargetKind::Entity(other) => owner(other),
                    crate::sim::combat::TargetKind::Cell(x, y) => Some((i32::from(x / tile), i32::from(y / tile))),
                };
                snapshot.link(region, remote);
            }
            for other in [actor.seldom.spawn_owner_id.owner(), actor.ammo().and_then(|ammo| ammo.dock())]
                .into_iter().flatten()
            {
                snapshot.retained_expiry_links += 1;
                snapshot.link(region, owner(other));
            }
            if let Some(manager)=actor.capture_manager() {
                for victim in manager.victims() {
                    snapshot.manager_links+=1;snapshot.link(region,owner(victim));
                }
            }
        }
        for (id,manager) in self.substrate.spawn_managers.records() {
            for child in manager.expiry_names() {
                snapshot.manager_links+=1;
                if let Some(region)=owner(id) {snapshot.link(region,owner(child));}
                else {snapshot.unresolved+=1;}
            }
        }
        for (id,manager) in self.substrate.slave_managers.records() {
            for slave in manager.slaves() {
                snapshot.manager_links+=1;
                if let Some(region)=owner(id) {snapshot.link(region,owner(slave));}
                else {snapshot.unresolved+=1;}
            }
        }
        for (id,miner) in self.substrate.miners.records() {
            if let Some(refinery)=miner.reserved_refinery() {
                snapshot.manager_links+=1;
                if let Some(region)=owner(id) {snapshot.link(region,owner(refinery));}
                else {snapshot.unresolved+=1;}
            }
        }
        // Actual retained bridge endpoint records, including inactive
        // spans that repair may re-activate. No guessed flood footprint:
        // the native zone graph and strip callbacks are still global.
        if let Some(bridges) = self.map.bridge_state.as_ref() {
            let endpoint_owner = |coord| self.map.resolved_terrain.as_ref()
                .and_then(|terrain| terrain.allocated_cell_coord(coord))
                .map(|(x, y)| (i32::from(x / tile), i32::from(y / tile)));
            for record in bridges.endpoint_records() {
                if record.active { snapshot.bridge_active_records += 1; }
                else { snapshot.bridge_inactive_records += 1; }
                let a = endpoint_owner(record.endpoint_a);
                let b = endpoint_owner(record.endpoint_b);
                if let (Some(a), Some(b)) = (a, b) {
                    snapshot.bridge_endpoint_links += 1;
                    snapshot.link(a, Some(b));
                } else {
                    snapshot.observed_regions.extend(a.into_iter().chain(b));
                    snapshot.unresolved += 1;
                }
            }
        }
        // Zone retains its own bridge publication history. Observe that
        // surface as well as BridgeRuntimeState, even during a pending repair.
        if let Some(zones) = self.map.zone_grid.as_ref() {
            let endpoint_owner = |coord| self.map.resolved_terrain.as_ref()
                .and_then(|terrain| terrain.allocated_cell_coord(coord))
                .map(|(x,y)| (i32::from(x / tile), i32::from(y / tile)));
            for record in zones.bridge_records() {
                let (a,b) = (endpoint_owner(record.endpoint_a), endpoint_owner(record.endpoint_b));
                if let (Some(a),Some(b)) = (a,b) {
                    snapshot.zone_bridge_endpoint_links += 1;
                    snapshot.link(a,Some(b));
                } else {
                    snapshot.observed_regions.extend(a.into_iter().chain(b));
                    snapshot.unresolved += 1;
                }
            }
        }
        snapshot.reservation_cells=self.substrate.base_reservations.entries().len() as u64;
        snapshot.radar_dirty_cells=self.radar_terrain_dirty_cells().len() as u64;
        for (&id,bullet) in self.projectiles.iter() {
            let Some(region)=self.projectiles.regional_owner(id) else {snapshot.unresolved+=1;continue;};
            snapshot.projectile_links+=1;
            snapshot.link(region,owner(bullet.source_id()));
            if let Some(target)=bullet.target().object_id() {
                snapshot.projectile_links+=1;
                snapshot.link(region,owner(target));
            }
        }
        snapshot
    }

    /// Opt-in is intentionally excluded from network and campaign execution.
    /// This is a scheduling mode, not a new saved rule or gameplay topology.
    pub(crate) fn spatial_compute_config(&self) -> Option<ComputeConfig> {
        if cfg!(target_arch = "wasm32")
            || self.session.execution_topology().is_lockstep()
            || self.session.replay_observer()
            || self.replaying_recorded_commands
        { return None; }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(config) = TEST_SCOPE.with(|s| s.borrow().as_ref().map(|(c,_,_,_,_)| *c)) {
            return config.enabled();
        }
        if let Some(config) = self.session_spatial {
            return config.enabled();
        }
        if self.session.game_mode() != crate::sim::scenario_session::ScenarioGameMode::Skirmish {
            return None;
        }
        process_config().enabled()
    }

    /// Called before the actual master Logic frame, never inside a live
    /// actor pass. Keep the original global slot ABI and native registries.
    /// Only the actor and hot-row columns are physically partitioned.
    pub(super) fn prepare_regional_storage(&mut self) {
        let Some(config)=self.spatial_compute_config() else {return;};
        #[cfg(any(test,feature="test-support"))]
        let scoped=TEST_SCOPE.with(|s|s.borrow().as_ref().map(|(_,_,regional,_,_)|*regional));
        #[cfg(not(any(test,feature="test-support")))]
        let scoped:Option<bool>=None;
        static REGIONAL:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        let enabled = if self.session_spatial.is_some() {
            true
        } else {
            scoped.unwrap_or_else(||*REGIONAL.get_or_init(||
                match std::env::var("VERA20K_SPATIAL_STORAGE").as_deref() {
                    Ok("regional"|"migrating"|"regional-world")=>true,
                    Ok("dense"|"")|Err(_)=>false,
                    Ok(other)=>{
                        log::error!("invalid VERA20K_SPATIAL_STORAGE={other:?}; regional storage not enabled");
                        false
                    }
                }))
        };
        if !enabled {return;}
        if self.substrate.entities.enable_regional_storage(
            config.tile_side,config.mode==ComputeMode::Parallel)
        {
            let (regions,actors)=self.substrate.entities.regional_storage_summary().unwrap();
            log::info!("spatial_storage_installed mode={} tile={} regions={} actors={} authoritative_cold_and_hot=true global_slot_abi=true",
                config.mode.label(),config.tile_side,regions,actors);
        }
    }
    fn regional_world_requested(&self)->bool {
        if self.session_spatial.is_some() { return true; }
        #[cfg(any(test,feature="test-support"))]
        if let Some(world)=TEST_SCOPE.with(|s|s.borrow().as_ref().map(|(_,_,_,_,world)|*world)) {
            return world;
        }
        static WORLD:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        *WORLD.get_or_init(||std::env::var("VERA20K_SPATIAL_STORAGE").is_ok_and(|v|v=="regional-world"))
    }

    /// Keep fixed-chunk and observed-cohort runs comparable. The optional
    /// policy groups only work whose own publication grant is already
    /// closed; an incomplete observation never opens a full-frame lane.
    fn regional_cohorts_requested(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if TEST_SCOPE.with(|s| s.borrow().is_some()) {
            return COHORT_TEST_SCOPE.with(|s| s.get());
        }
        static COHORTS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *COHORTS.get_or_init(|| std::env::var("VERA20K_SPATIAL_COHORTS").is_ok_and(|v| v == "observed"))
    }

    fn prepare_regional_cohorts(&mut self, tile: u16) {
        if !self.regional_cohorts_requested() {
            if self.substrate.entities.regional_cohort_schedule().evidence().samples != 0 {
                self.substrate.entities.clear_regional_cohort_schedule();
            }
            return;
        }
        let tick = self.session.tick();
        if !self.substrate.entities.regional_cohort_schedule().sample_due(tick) {
            return;
        }
        let snapshot = self.regional_dependency_snapshot(tile);
        // The entity rows use u16 physical chunk coordinates. A projectile
        // outside this address domain remains an ungrouped scratch job.
        let key = |(x, y): (i32, i32)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?));
        let edges = snapshot.edges.iter().filter_map(|&(a, b)| Some((key(a)?, key(b)?)));
        let old = self.substrate.entities.regional_cohort_schedule().evidence();
        self.substrate.entities.observe_regional_cohorts(tick, edges);
        let now = self.substrate.entities.regional_cohort_schedule().evidence();
        if old.topology_publications != now.topology_publications || now.samples == 1 || tick % 120 == 0 {
            log::info!("spatial_observed_cohort_assignment tick={} samples={} topology_publications={} expired_edges={} held_edges={} linked_chunks={} linked_cohorts={} unresolved={} phase_jobs_only=true independent_frame_eligible=false",
                tick,now.samples,now.topology_publications,now.expired_edges,now.held_edges,now.linked_chunks,now.linked_cohorts,snapshot.unresolved);
        }
    }

    /// The three native side tables follow the authoritative actor owner.
    /// A missing actor is never assigned an invented physical tile.
    fn reconcile_regional_managers(&mut self) {
        let entities=&self.substrate.entities;
        let moved=[
            self.substrate.miners.reconcile_regions(entities),
            self.substrate.spawn_managers.reconcile_regions(entities),
            self.substrate.slave_managers.reconcile_regions(entities),
        ];
        if moved.into_iter().any(|n|n!=0) {
            log::info!("spatial_native_manager_transfer moved={moved:?} actual_rows=true frame_boundary=true");
        }
    }

    pub fn regional_manager_summary(&self)->[Option<(usize,usize,usize,u64)>;3] {
        [self.substrate.miners.regional_summary(),self.substrate.spawn_managers.regional_summary(),
         self.substrate.slave_managers.regional_summary()]
    }

    #[cfg(any(test,feature="test-support"))]
    pub fn native_side_records_bytes_for_test(&self)->Vec<u8> {
        let miners:Vec<_>=self.substrate.miners.records().collect();
        let spawns:Vec<_>=self.substrate.spawn_managers.records().collect();
        let slaves:Vec<_>=self.substrate.slave_managers.records().collect();
        crate::util::save_codec::serialize(&(miners,spawns,slaves,
            &self.substrate.base_reservations,self.substrate.base_reservations.dummy_mask())).unwrap()
    }

    pub fn regional_manager_owners_current(&self)->bool {
        let entities=&self.substrate.entities;
        let miners=&self.substrate.miners;
        let spawns=&self.substrate.spawn_managers;
        let slaves=&self.substrate.slave_managers;
        miners.records().all(|(id,_)|miners.physical_owner(id)==Some(entities.regional_owner(id)))
            && spawns.records().all(|(id,_)|spawns.physical_owner(id)==Some(entities.regional_owner(id)))
            && slaves.records().all(|(id,_)|slaves.physical_owner(id)==Some(entities.regional_owner(id)))
    }

    pub fn regional_reservation_summary(&self)->Option<(usize,usize)> {
        self.substrate.base_reservations.regional_summary()
    }

    pub fn regional_navigation_summary(&self)->[Option<(usize,usize)>;2]{
        [self.map.path_grid.as_ref().and_then(|p|p.regional_storage_summary()),
         self.map.zone_grid.as_ref().and_then(|z|z.regional_storage_summary())]
    }

    pub(super) fn prepare_regional_world(&mut self) {
        let config = self.spatial_compute_config().filter(|_| self.regional_world_requested());
        let Some(config) = config else {
            if self.substrate.entities.regional_cohort_schedule().evidence().samples != 0 {
                self.substrate.entities.clear_regional_cohort_schedule();
            }
            return;
        };
        assert!(self.substrate.entities.regional_storage_enabled());
        let tile=config.tile_side;
        let first_managers=self.substrate.miners.regional_summary().is_none()
            || self.substrate.spawn_managers.regional_summary().is_none()
            || self.substrate.slave_managers.regional_summary().is_none();
        self.reconcile_regional_managers();
        let reservations=self.substrate.base_reservations.enable_regional_storage(tile);
        if first_managers || reservations {
            log::info!("spatial_native_side_columns_installed managers={:?} reservations={:?} actual_rows=true authority=ordered_coordinator",
                self.regional_manager_summary(),self.regional_reservation_summary());
        }
        let installed=[
            self.substrate.occupancy.enable_regional_storage(tile),
            self.substrate.raw_cell_occupation.enable_regional_storage(tile),
            self.substrate.hidden_occupation.enable_regional_storage(tile),
            self.substrate.air_slots.enable_regional_storage(tile),
            self.projectiles.enable_regional_storage(tile,config.mode==ComputeMode::Parallel),
        ];
        if installed.into_iter().any(|v|v) {
            log::info!("spatial_world_columns_installed tile={} mode={} cells={:?} raw={:?} hidden={:?} air={:?} bullets=true actual_rows=true",
                tile,config.mode.label(),self.substrate.occupancy.regional_summary(),
                self.substrate.raw_cell_occupation.regional_summary(),
                self.substrate.hidden_occupation.regional_summary(),self.substrate.air_slots.regional_summary());
        }
        // Real rectangular path and retained zone rows, not a diagnostic
        // copy. Do not clone an already-regional shared PathGrid Arc.
        let mut navigation_installed=false;
        if let Some(path)=self.map.path_grid.as_mut()&&path.regional_storage_tile()!=Some(tile){
            navigation_installed|=std::sync::Arc::make_mut(path).enable_regional_storage(tile);
        }
        if let Some(zones)=self.map.zone_grid.as_mut() && (zones.regional_storage_tile()!=Some(tile)
            || zones.saved_hierarchy().iter().any(|g|g.regional_zone_rows().is_none())) {
            navigation_installed|=zones.enable_regional_storage(tile);
        }
        if navigation_installed{
            log::info!("spatial_regional_navigation_installed path={:?} retained_zone={:?} actual_rows=true global_zone_graph_ordered=true",
                self.regional_navigation_summary()[0],self.regional_navigation_summary()[1]);
        }
        // Terrain and Overlay stay in their original world; their authoritative
        // cold rows now use the same rectangular owners as navigation and CellMap.
        let terrain_installed = self.map.resolved_terrain.as_mut()
            .is_some_and(|terrain| terrain.enable_regional_storage(tile));
        let overlay_installed = self.map.overlay_grid.as_mut()
            .is_some_and(|overlay| overlay.enable_regional_storage(tile));
        let bridge_flags_installed = self.map.real_cell_bridge_flags_0x1180.enable_regional_storage(tile);
        if terrain_installed || overlay_installed || bridge_flags_installed {
            log::info!("spatial_regional_terrain_installed terrain={:?} overlay={:?} bridge_flags={:?} actual_rows=true global_bridge_ordered=true",
                self.map.resolved_terrain.as_ref().and_then(|t|t.regional_storage_summary()),
                self.map.overlay_grid.as_ref().and_then(|o|o.regional_storage_summary()),
                self.map.real_cell_bridge_flags_0x1180.regional_storage_summary());
        }
        if overlay_installed || navigation_installed {
            let neighbor = self.map.overlay_grid.as_ref().and_then(|grid|grid.neighbor_storage_summary());
            let hierarchy_levels = self.map.zone_grid.as_ref().map_or(0, |zones|
                zones.saved_hierarchy().iter().filter(|g|g.regional_zone_rows().is_some()).count());
            log::info!("spatial_regional_neighbor_topology_installed neighbor_tiles={} hierarchy_levels={} actual_rows=true topology_coordinator=true independent_frame_eligible=false",
                neighbor.map_or(0, |(_,tiles,_)|tiles),hierarchy_levels);
        }
        self.prepare_regional_cohorts(tile);
    }

    /// Only a completed native frame can publish new physical owners.
    /// All work in that frame used the previous ownership epoch.
    pub(super) fn finish_regional_transfer(&mut self) {
        if !self.substrate.entities.regional_storage_enabled() || self.spatial_compute_config().is_none() {return;}
        #[cfg(any(test,feature="test-support"))]
        let scoped=TEST_SCOPE.with(|s|s.borrow().as_ref().map(|(_,_,_,migrate,_)|*migrate));
        #[cfg(not(any(test,feature="test-support")))]
        let scoped:Option<bool>=None;
        static MIGRATING:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        let migrating = if self.session_spatial.is_some() {
            true
        } else {
            scoped.unwrap_or_else(||*MIGRATING.get_or_init(||
                std::env::var("VERA20K_SPATIAL_STORAGE").is_ok_and(|v|v=="migrating" || v=="regional-world")))
        };
        if !migrating {return;}
        let Some(terrain)=self.map.resolved_terrain.as_ref() else {return;};
        let (width,height)=(terrain.width(),terrain.height());
        self.substrate.entities.relocate_completed_frame(width,height);
        if self.regional_world_requested() {
            self.projectiles.relocate_completed_frame();
            self.reconcile_regional_managers();
            if self.session.tick()%120==0 {
                let config=self.spatial_compute_config().expect("regional world configured");
                let deps=self.regional_dependency_snapshot(config.tile_side);
                let cohorts = deps.observed_cohorts();
                log::info!("spatial_native_dependency_observation tick={} edges={} observed_cohorts={} largest_observed_cohort={} retained_expiry_links={} shared_anim_holder_links={} bridge_active_records={} bridge_inactive_records={} bridge_endpoint_links={} zone_bridge_endpoint_links={} neighbor_receiver_links={} neighbor_dummy_probes={} cell_links={} air_slot_links={} air_cache_links={} air_cache_mismatches={} air_tracker_links={} target_links={} projectile_links={} navigation_links={} path_claims={} cargo_links={} manager_links={} reservation_cells={} radar_dirty_cells={} unresolved={} closure_complete=false independent_frame_eligible=false authority=ordered_coordinator",
                    self.session.tick(),deps.edges.len(),cohorts.len(),cohorts.iter().map(Vec::len).max().unwrap_or(0),
                    deps.retained_expiry_links,deps.shared_anim_holder_links,deps.bridge_active_records,deps.bridge_inactive_records,deps.bridge_endpoint_links,deps.zone_bridge_endpoint_links,deps.neighbor_receiver_links,deps.neighbor_dummy_probes,deps.cell_links,
                    deps.air_slot_links,deps.air_cache_links,deps.air_cache_mismatches,deps.air_tracker_links,
                    deps.target_links,deps.projectile_links,deps.navigation_links,deps.path_claims,deps.cargo_links,deps.manager_links,deps.reservation_cells,deps.radar_dirty_cells,deps.unresolved);
            }
        }
    }
}

thread_local! {
    static FIRST_LOG: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
}

pub(crate) fn record(config: ComputeConfig, frame: u32, phase: Phase, report: PlanReport) {
    #[cfg(any(test, feature = "test-support"))]
    if TEST_SCOPE.with(|s| {
        let mut scope = s.borrow_mut();
        if let Some((_, evidence,_,_,_)) = scope.as_mut() {
            evidence.record(phase, report);
            true
        } else { false }
    }) { return; }
    // Log first actual use and first observed multi-region overlap in each
    // phase, then periodically. Never claim overlap simply from a pool size.
    let shift = match phase { Phase::Movement => 0, Phase::Combat => 3, Phase::Projectile => 6 };
    let first = FIRST_LOG.with(|seen| {
        let mask = (1u16 << shift)
            | (if report.cross_region_overlap { 2u16 << shift } else { 0 })
            | (if report.coalesced_jobs > 0 { 4u16 << shift } else { 0 });
        let old = seen.get();
        seen.set(old | mask);
        old & mask != mask
    });
    if first || frame % 120 == 0 {
        log::info!("spatial_compute phase={phase:?} frame={frame} mode={} tile={} candidates={} regions={} unresolved={} jobs={} scheduled_groups={} coalesced_jobs={} threads={} cross_region_overlap={} elapsed_us={} authority=single_world",
            config.mode.label(), config.tile_side, report.candidates, report.regions,
            report.unresolved, report.jobs, report.scheduled_groups, report.coalesced_jobs, report.threads, report.cross_region_overlap,
            report.elapsed_us);
    }
}

type Tile = Option<(u16, u16)>;
const JOB_LIMIT: usize = 128;

struct Job {
    tile: Tile,
    indices: Vec<usize>,
}

struct Done<R> {
    tile: Tile,
    thread: std::thread::ThreadId,
    started: Instant,
    ended: Instant,
    values: Vec<(usize, R)>,
}

/// Regional work is indexed by the original native candidate identity. A
/// missing/dead row is placed in an explicit unresolved bucket; the actual
/// native planner still decides admission, rather than dropping it here.
///
/// `init` is per job, local to the executing thread (e.g. a !Send Dummy
/// detach guard). Each native decision is calculated exactly once. Workers
/// own only scratch results and share a frozen native read view. The
/// coordinator alone restores canonical order before any native commit.
#[cfg(any(test,feature="test-support"))]
pub(crate) fn plan<R: Send, S>(
    config: ComputeConfig,
    count: usize,
    tile_of: impl Fn(usize) -> Tile,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> (Vec<R>, PlanReport) {
    plan_with_cohorts(config, &RegionalCohortSchedule::default(), count, tile_of, init, work)
}

/// Same planner and per-job scratch protocol, but linked chunk jobs run
/// sequentially on one cohort worker. No additional frame or write grant.
pub(crate) fn plan_with_cohorts<R: Send, S>(
    config: ComputeConfig,
    schedule: &RegionalCohortSchedule,
    count: usize,
    tile_of: impl Fn(usize) -> Tile,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> (Vec<R>, PlanReport) {
    assert!(config.enabled().is_some());
    let clock = Instant::now();
    let mut groups = BTreeMap::<Tile, Vec<usize>>::new();
    for i in 0..count {
        groups.entry(tile_of(i)).or_default().push(i);
    }
    let regions = groups.keys().filter(|tile| tile.is_some()).count();
    let unresolved = groups.get(&None).map_or(0, Vec::len);
    let jobs: Vec<_> = groups.into_iter().flat_map(|(tile, indices)| {
        indices.chunks(JOB_LIMIT).map(|part| Job { tile, indices: part.to_vec() })
            .collect::<Vec<_>>()
    }).collect();
    let run = |job: &Job| {
        let started = Instant::now();
        let thread = std::thread::current().id();
        let mut local = init();
        let values = job.indices.iter().map(|&i| (i, work(&mut local, i))).collect();
        drop(local);
        Done { tile: job.tile, thread, started, ended: Instant::now(), values }
    };
    let job_count = jobs.len();
    let (mut done, scheduled_groups, coalesced_jobs) = if schedule.evidence().linked_chunks != 0 {
        let (done, report) = schedule.dispatch(
            jobs, config.mode == ComputeMode::Parallel, |job| job.tile, |job| run(job),
        );
        (done, report.scheduled_groups, report.coalesced_jobs)
    } else {
        let done: Vec<_> = match config.mode {
            ComputeMode::Serial => jobs.iter().map(run).collect(),
            ComputeMode::Parallel => crate::sim::parallel::map(&jobs, run),
            ComputeMode::Ordinary => unreachable!("ordinary planning has its original path"),
        };
        (done, job_count, 0)
    };
    let threads = done.iter().map(|d| d.thread).collect::<HashSet<_>>().len();

    // Sort only diagnostic intervals; candidate order is restored separately.
    // Stop at the first actual cross-tile overlap, without injecting delays.
    done.sort_by_key(|d| d.started);
    let mut cross_region_overlap = false;
    'overlap: for (i, a) in done.iter().enumerate() {
        if a.tile.is_none() { continue; }
        for b in &done[i + 1..] {
            if b.started >= a.ended { break; }
            if b.tile.is_some() && b.tile != a.tile && b.thread != a.thread {
                cross_region_overlap = true;
                break 'overlap;
            }
        }
    }
    let mut indexed: Vec<Option<R>> = (0..count).map(|_| None).collect();
    for result in done {
        for (i, value) in result.values {
            assert!(indexed[i].replace(value).is_none(), "duplicate native candidate result");
        }
    }
    let values = indexed.into_iter().map(|v| v.expect("missing native candidate result")).collect();
    (values, PlanReport {
        candidates: count, regions, unresolved, jobs: job_count, scheduled_groups, coalesced_jobs, threads,
        cross_region_overlap, elapsed_us: clock.elapsed().as_micros(),
    })
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;

    #[test]
    fn spatial_observed_cohorts_are_transitive_and_release_removed_edges() {
        let a = (0, 0);
        let b = (1, 0);
        let c = (2, 0);
        let d = (5, 0);
        let mut merged = RegionalDependencySnapshot::default();
        merged.observed_regions.insert(d);
        merged.link(c, Some(b));
        merged.link(a, Some(b));
        merged.link(c, None);
        assert_eq!(merged.observed_cohorts(), vec![vec![a, b, c], vec![d]]);
        assert_eq!(merged.unresolved, 1);
        let mut split = RegionalDependencySnapshot::default();
        split.observed_regions.extend([a, b, c, d]);
        split.link(b, Some(a));
        assert_eq!(split.observed_cohorts(), vec![vec![a, b], vec![c], vec![d]]);
        assert!(!merged.full_frame_eligibility().independent_frame_eligible);
        assert!(!split.full_frame_eligibility().independent_frame_eligible);
    }

    #[test]
    fn spatial_compute_reorders_real_work_only_at_the_barrier() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for mode in [ComputeMode::Serial, ComputeMode::Parallel] {
            let config = ComputeConfig { mode, tile_side: 16 };
            let calls: Vec<_> = (0..515).map(|_| AtomicUsize::new(0)).collect();
            let (values, report) = plan(config, calls.len(),
                |i| (i != 514).then_some(((i % 4) as u16, 0)),
                || 0usize, |local, i| {
                    *local += 1;
                    calls[i].fetch_add(1, Ordering::Relaxed);
                    i * 3
                });
            assert_eq!(values, (0..515).map(|i| i * 3).collect::<Vec<_>>());
            assert!(calls.iter().all(|c| c.load(Ordering::Relaxed) == 1));
            assert_eq!((report.candidates, report.regions, report.unresolved), (515, 4, 1));
            assert!(report.jobs > report.regions);
            if mode == ComputeMode::Serial {
                assert_eq!(report.threads, 1);
                assert!(!report.cross_region_overlap);
            }
        }
    }
}
