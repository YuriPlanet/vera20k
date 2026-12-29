//! The client's owner of the simulation (docs/en/sim-thread.md, phase 1).
//!
//! The host lives as long as the process, like the simulation thread it is
//! meant to become. It holds the installed scenario's [`SimRuntime`], if
//! any, and the process-lifetime state a tick reaches outside the world.
//!
//! Phase 3 lends the runtime to the simulation thread for one job
//! ([`SimHost::lend`]), publishing a presentation frame as it goes: a copy
//! of the world as the job found it. While the runtime is away, reads see
//! that frame, and any write first takes the runtime back, waiting for the
//! job to end; the job's result then waits in the host for
//! [`SimHost::take_job_result`]. Back home, the frame is dropped and reads
//! see the live world again. Drawing reads object records either way, captured
//! from a home world on the first read after a write; release builds copy
//! the world beside them only for a lent tick.
//!
//! A frame-loop pass never waits for a lent job: the host collects it only
//! once it has ended ([`SimHost::pass_may_run`]), and the simulation thread
//! wakes the event loop when it ends ([`SimHost::set_wake`]). The browser's
//! main thread may never wait at all, and its simulation thread is a Web
//! Worker (`web::sim_worker`).
//!
//! Reads take [`SimHost::runtime`]. A write names its route with
//! [`SimWrite`], so every place that changes the simulation outside
//! presentation is explicit and found by one search. The later phases turn
//! each route into its own operation: commands become submissions, the tick
//! moves to the simulation thread, and the few routes that must stay
//! synchronous are the ones still named here.

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[path = "spatial_trace.rs"]
mod spatial_trace;

use std::any::Any;
use std::sync::{Arc, Condvar, PoisonError};

use crate::sim::command_queue::{FrameChecksumState, MultiplayerChecksumHistory};
use crate::sim::drivers::SimDrivers;
use crate::sim::runtime::SimRuntime;
use crate::util::sync::Mutex;
use crate::util::time::{Duration, Instant};

/// What a lent job returns, for its owner to downcast.
pub type SimJobResult = Box<dyn Any + Send>;
/// Work the simulation thread runs on the lent runtime.
pub type SimJob = Box<dyn FnOnce(&mut SimRuntime) -> SimJobResult + Send>;
/// What the simulation thread sends back after a job: the runtime, the job's
/// result, and the thread's CPU time at the job's end where the system
/// reports it (`thread_load::calling_thread_cpu`).
type Returned = (
    SimRuntime,
    std::thread::Result<SimJobResult>,
    Option<Duration>,
);
/// Wakes the frame loop once a lent job has ended.
pub type SimWake = Arc<dyn Fn() + Send + Sync>;

/// Why a caller writes the simulation. Each route is a family of writes that
/// a later phase handles the same way when the simulation runs elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimWrite {
    /// Local player input: commands, planning nodes, options requests, and
    /// the voice and flash effects an order or selection has at input time.
    Command,
    /// Debug tools, cheats and the trainer.
    Debug,
    /// Installing, replacing, restoring and retiring the scenario.
    Lifecycle,
    /// The frame loop's tick, its waits and scenario pause service.
    Tick,
    /// Network session bookkeeping: departures and the EventClass queues.
    Network,
    /// Presentation handoff state that is neither saved nor hashed.
    Presentation,
    /// The runtime's bound rules, not the world.
    Rules,
}

/// Process-local controller injected by the top-level app, just like the
/// simulation's other runtime drivers. No Wasm dependency in app-match.
#[derive(Clone,Debug)]
pub enum CopilotEdit {
    SetCell(u16,u16), CyclePriority, Clear, Pause, All, Only(std::collections::BTreeSet<u64>),
}
pub trait CopilotDriver: Send {
    fn edit_intent(&mut self,_sim:&crate::sim::world::Simulation,
        _edit:CopilotEdit)->Result<String,String> {Err("Copilot intent editing unavailable".into())}
    fn active(&self) -> bool;
    fn start(&mut self, sim: &crate::sim::world::Simulation) -> Result<String, String>;
    fn stop(&mut self);
    /// Why it stopped by itself, once.
    fn take_fault(&mut self) -> Option<String> { None }
    fn start_network(&mut self, _sim:&crate::sim::world::Simulation,
        _live:&mut crate::net::live_commands::LiveCommandSession)->Result<String,String> {
        Err("Network Copilot unavailable".into())
    }
    fn before_frame(&mut self, sim: &mut crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet, selected: std::collections::BTreeSet<u64>, manual_busy: bool);
    fn observe_native(&mut self, sim: &crate::sim::world::Simulation,
        record: &crate::sim::command::CommandRecord, applied: bool);
    fn finish_frame(&mut self, committed: bool);
}

#[derive(Default)]
pub struct LocalCopilot {
    driver: Option<Box<dyn CopilotDriver>>,
    manual_pending: bool,
}
impl LocalCopilot {
    pub fn active(&self) -> bool { self.driver.as_ref().is_some_and(|d| d.active()) }
    pub fn stop(&mut self) {
        if let Some(driver) = self.driver.as_mut() { driver.stop(); }
        self.manual_pending = false;
    }
    fn mark_manual(&mut self) { if self.active() { self.manual_pending = true; } }
    pub fn before_frame(&mut self, sim: &mut crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet, selected: std::collections::BTreeSet<u64>, manual_busy: bool) {
        let manual_busy = manual_busy || std::mem::take(&mut self.manual_pending);
        // `||` can short circuit; do not carry a consumed barrier to the next frame.
        self.manual_pending = false;
        if let Some(driver) = self.driver.as_mut() { driver.before_frame(sim, rules, selected, manual_busy); }
    }
    pub fn observe_native(&mut self, sim: &crate::sim::world::Simulation, record: &crate::sim::command::CommandRecord, applied: bool) {
        if let Some(driver) = self.driver.as_mut() { driver.observe_native(sim, record, applied); }
    }
    pub fn finish_frame(&mut self, committed: bool) {
        if let Some(driver) = self.driver.as_mut() { driver.finish_frame(committed); }
    }
}

/// The installed simulation, if any, and the state a tick needs beyond it.
pub struct SimHost {
    /// `None` while uninstalled or lent.
    runtime: Option<SimRuntime>,
    // Explicit spatial preview. Local gameplay writes remain blocked; only a
    // translated gameplay order may go to the server through its bounded
    // transport. A failed attachment stays frozen until scenario removal; never
    // fall back to a local ticking game.
    spatial_preview: bool,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    spatial_view: Option<SpatialPreview>,
    /// A one-shot picture can retire the live world after capturing its
    /// frame. Only shared reads can reach the remaining scene.
    picture: Option<Box<SimRuntime>>,
    /// Plain IonBlast records from the last world while no world is installed.
    dominator_ripples: crate::sim::world::RetainedDominatorRipples,
    /// Whether the runtime is on the simulation thread.
    lent: bool,
    /// The last job's result, once the runtime is back.
    job_result: Option<SimJobResult>,
    /// Jobs lent, and those a write took back before
    /// [`Self::take_job_result`] asked for them, since the last report.
    lent_jobs: u32,
    early_returns: u32,
    /// The simulation thread, started by the first [`Self::lend`] (in the
    /// browser, by the first pass of a scenario: [`Self::pass_may_run`]).
    worker: Option<SimWorker>,
    /// A lent job's return, once [`Self::pass_may_run`] found it ended.
    ended: Option<Returned>,
    /// The simulation thread's CPU time at the end of the last job whose
    /// return the host collected, for the performance panel's Threads row
    /// (`thread_load`); zero before the first.
    simulation_thread_cpu: Duration,
    /// The world without its objects as the frame found it
    /// ([`SimRuntime::presentation_copy`]), which drawing reads beside the
    /// frame's records while the live world ticks elsewhere. It shares only
    /// the read-only `SimResources` with the live world; its terrain, grids
    /// and interner are synced from it. Release builds keep it only while the
    /// runtime is lent; debug builds take one with every frame, so every
    /// draw reads the frame as a lent tick's draw does.
    presentation: Option<Box<SimRuntime>>,
    /// The last world copy's world, which the next copy brings up to date
    /// instead of copying the world whole.
    spare: Option<crate::sim::world::Simulation>,
    /// Time spent capturing frames and bringing the world copy up to date,
    /// and how many of each, since the last report. A frame's capture is
    /// counted when the frame is dropped or the costs are reported
    /// ([`CapturedFrame::capture`]).
    snapshot_costs: SnapshotCosts,
    /// What the last lent job cost this thread: copying the frame when the
    /// job left ([`Self::lend`]), kept in `copy_cost` meanwhile, then the
    /// wait for the job and the frame's drop when it came back. `None`
    /// until one has come back in this scenario.
    lend_cost: Option<Duration>,
    copy_cost: Duration,
    /// Called by the simulation thread when a job ends, so the frame loop
    /// finishes it without waiting for its next redraw.
    wake: Option<SimWake>,
    /// Monotonic counter bumped on every write, reclaim, install, and removal
    /// so presentation caches detect changes without sharing state with this
    /// owner.
    world_generation: u64,
    /// Monotonic counter bumped when a scenario is installed or removed.
    scenario_generation: u64,
    /// Snapshot of local factory slots captured during lend preparation when
    /// `PerFactoryQueues=yes`, reusing the sidebar projection's already-derived
    /// slots without re-scanning entities on the main thread.
    lent_factory_slots: Option<Vec<crate::sim::production::PlayerFactorySlotView>>,
    /// Global B04474 and its comparison timer (`FrameChecksumState`):
    /// process state that launch and load retain, written and compared only
    /// inside a multiplayer tick.
    frame_checksums: FrameChecksumState,
    copilot: LocalCopilot,
    /// The drivers [`Self::install`] plugs into every world it installs:
    /// VERA AI, the simulation modules and the team scripts, from the crates
    /// above the client's layers (the client passes
    /// `vera20k_core::sim_drivers()`).
    drivers: SimDrivers,
}

/// Plain hand-off measurements and cached local factory slots supplied by
/// presentation-layer lend preparation (`PresentationFrameCache::prepare_lend`)
/// so [`SimHost::lend_prepared`] accounts for full main-thread lend cost and
/// avoids redundant per-factory work.
#[derive(Default)]
pub struct LendPreparation {
    /// Wall time spent capturing the frame, building display members, and
    /// updating the world copy before hand-off.
    pub prepare_cost: Duration,
    /// Frame-capture time accumulated since the last hand-off.
    pub frame_capture_time: Duration,
    /// Number of frame captures accumulated since the last hand-off.
    pub frame_captures: u32,
    /// Local factory slots already derived for the sidebar when
    /// `PerFactoryQueues=yes`.
    pub factory_slots: Option<Vec<crate::sim::production::PlayerFactorySlotView>>,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
struct SpatialPreview {
    io: super::spatial_io::SpatialIo,
    last: Option<Arc<super::spatial_replica::Replica>>,
    fog: Vec<(u16, u16, bool)>,
    next_poll: Instant,
    hover: std::sync::Mutex<super::spatial_replica::HoverState>,
    next_order_id: u64,
    last_order: Option<SpatialOrderRecord>,
    /// The latest presentation-local selection, reapplied after a new verified
    /// view rebuilds draw-only actors. These IDs are never sent as a command.
    selection: Vec<u64>,
    trace: spatial_trace::TraceState,
    last_trace: Option<spatial_trace::TraceContext>,
    // At most one supplementary observation per submitted command.
    trace_view_observed: bool,
    trace_render: Option<spatial_trace::RenderCandidate>,
    trace_render_done: bool,
}

/// Receipt for one native order accepted into the spatial transport. This is
/// only the client's submission ticket: the server's admission receipt and
/// a later verified view still have to establish execution.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpatialOrderTicket {
    pub client_order_id: u64,
    pub observed_tick: u64,
}

/// The visible state of the most recently submitted spatial order.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpatialOrderState {
    Submitted,
    /// Gateway/native admission receipt. Not execution: only the next
    /// verified view can show an enacted result.
    Queued { tick: u64, sequence: u64 },
    Refused { message: String },
}

/// A bounded client-side trace of the latest spatial command. Client IDs are
/// local to this attachment; they are not authority and never a server key.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpatialOrderRecord {
    pub client_order_id: u64,
    pub observed_tick: u64,
    pub state: SpatialOrderState,
}

impl SimHost {
    /// The process's host, with nothing installed, plugging `drivers` into
    /// every world it installs.
    pub fn new(drivers: SimDrivers) -> Self {
        Self {
            runtime: None,
            spatial_preview: false,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            spatial_view: None,
            picture: None,
            dominator_ripples: Default::default(),
            lent: false,
            job_result: None,
            lent_jobs: 0,
            early_returns: 0,
            worker: None,
            ended: None,
            simulation_thread_cpu: Duration::default(),
            presentation: None,
            spare: None,
            snapshot_costs: Default::default(),
            lend_cost: None,
            copy_cost: Duration::default(),
            wake: None,
            world_generation: 1,
            scenario_generation: 1,
            lent_factory_slots: None,
            frame_checksums: FrameChecksumState::default(),
            copilot: Default::default(),
            drivers,
        }
    }

    pub fn spatial_preview_active(&self) -> bool { self.spatial_preview }

    /// Scope provenance to actual desktop window-event dispatch, not the
    /// shared replay/input-driver entry points. No gameplay state changes.
    pub fn begin_spatial_native_input(&mut self, d_key: bool) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if let Some(view) = self.spatial_view.as_mut() {
            view.trace.begin(if d_key { spatial_trace::InputKind::DKey }
                else { spatial_trace::InputKind::Left });
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let _ = d_key;
    }

    pub fn end_spatial_native_input(&mut self) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if let Some(view) = self.spatial_view.as_mut() { view.trace.end(); }
    }

    /// Start a native-art spatial preview. Local gameplay writes are never
    /// admitted; a translated gameplay command may go only to server admission
    /// through the bounded spatial transport. A failed attachment remains frozen.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn begin_spatial_preview(
        &mut self,
        connection: Result<super::spatial_connection::Connection, String>,
    ) -> Result<(), String> {
        self.begin_spatial_preview_state()?;
        let io = super::spatial_io::SpatialIo::start(connection?, self.wake.clone().unwrap_or_else(|| Arc::new(|| {})))
            .map_err(|e| e.to_string())?;
        self.install_spatial_preview(io);
        Ok(())
    }

    /// Submit one translated gameplay command to the current verified view.
    /// The native server, not this client, admits it. A successful return is
    /// only a local ticket: it never writes the installed simulation, starts
    /// a local tick, or proves that the order executed. One order and one view
    /// may be outstanding, and a new verified view is required after both.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn submit_spatial_order(
        &mut self,
        command: &crate::sim::command::Command,
    ) -> Result<SpatialOrderTicket, String> {
        let order = {
            let runtime = self.runtime.as_ref().ok_or("missing spatial preview runtime")?;
            // D-key and other native ingress can encode a semantic command
            // into its synchronized record before CommandBus.schedule sees it.
            // Decode that typed view back for the wire order; only the remote
            // admission is submitted (never the local record queue).
            let decoded = match command {
                crate::sim::command::Command::SynchronizedRecord { record } =>
                    runtime.simulation.decode_native_command_record(record, 0).map(|envelope| envelope.payload),
                _ => None,
            };
            let command = decoded.as_ref().unwrap_or(command);
            super::spatial_replica::order_from_command(command, |id| {
                runtime.simulation.interner().try_resolve(id).map(str::to_owned)
            }).map_err(|why| format!("spatial order not supported: {why}"))?
        };
        if matches!(&order, super::spatial_replica::Order::Place { .. }) {
            return Err("spatial building placement requires an exact held product".into());
        }
        self.submit_spatial_wire_order(order)
    }

    /// Web builds have no native spatial transport; keep the same public
    /// interface so unconditional input-layer callers still compile.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub fn submit_spatial_order(
        &mut self,
        command: &crate::sim::command::Command,
    ) -> Result<(), String> {
        let _ = command;
        Err("spatial attachment not supported".into())
    }

    /// Submit only the actual remote held product, at an origin resolved
    /// from the fresh click. No local Factory or local placement authority.
    pub fn submit_spatial_held_place(
        &mut self, name: &str, product: u64, origin: (u16, u16),
    ) -> Result<(), String> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let runtime = self.runtime.as_ref().ok_or("missing spatial runtime")?;
            let object = runtime.resources.rules.object(name).ok_or("unknown building type")?;
            if runtime.resources.rules.general.per_factory_queues
                || object.category != crate::rules::object_type::ObjectCategory::Building
                || object.wall || object.building_upgrade().host().is_some()
                || matches!(origin, (0, 0) | (u16::MAX, u16::MAX))
            { return Err("unsupported spatial placement".into()); }
            let category = crate::sim::production::category_for_object(object);
            let expected = super::spatial_replica::ActorId(product);
            if self.spatial_sidebar_header().and_then(|h| h.ready_building_product(name, category))
                != Some(expected)
            { return Err("remote held product changed".into()); }
            self.submit_spatial_wire_order(super::spatial_replica::Order::PlaceHeld {
                type_name: name.to_owned(), product: expected, x: origin.0, y: origin.1,
            }).map(|_| ())
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        { let _ = (name, product, origin); Err("spatial attachment not supported".into()) }
    }

    /// Published remote economy/production facts; no local house or Factory
    /// mutation. None also covers a failed attachment and its first view.
    pub fn spatial_sidebar_header(&self) -> Option<&super::spatial_replica::Header> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        { self.spatial_view.as_ref()?.last.as_ref()?.header() }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        { None }
    }

    /// Record only the latest cursor target and return its matching verified
    /// remote preview. The camera holds an immutable host borrow; this small
    /// presentation mailbox is independent of SimWrite and native state.
    pub fn spatial_hover_preview(
        &self, target: Option<(&str, u64, (u16,u16))>,
    ) -> Option<crate::sim::production::BuildingPlacementPreview> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            use super::spatial_replica::{ActorId, HoverKey};
            let view = self.spatial_view.as_ref()?;
            let key = target.and_then(|(name, product, origin)| {
                let header = view.last.as_ref()?.header()?;
                let rt = self.runtime.as_ref()?;
                let rules = &rt.resources.rules;
                let object = rules.object(name)?;
                if rules.general.per_factory_queues || object.wall
                    || object.building_upgrade().host().is_some()
                    || object.category != crate::rules::object_type::ObjectCategory::Building
                    || matches!(origin, (0,0) | (u16::MAX,u16::MAX))
                { return None; }
                let category = crate::sim::production::category_for_object(object);
                if header.ready_building_product(name, category) != Some(ActorId(product)) {
                    return None;
                }
                let name = header.factories.iter().find(|f| f.category == category
                    && f.ready_product_id == Some(ActorId(product)))?.type_name.clone();
                let dims = object.foundation.dimensions();
                let terrain = rt.simulation.resolved_terrain()?;
                if dims.0 == 0 || dims.1 == 0 || usize::from(dims.0) * usize::from(dims.1) > 256
                    || origin.0.checked_add(dims.0).is_none_or(|x| x > terrain.width())
                    || origin.1.checked_add(dims.1).is_none_or(|y| y > terrain.height())
                { return None; }
                let mut cells = Vec::new();
                for (dx,dy) in object.foundation.cell_offsets() {
                    let x = origin.0.checked_add_signed(dx)?;
                    let y = origin.1.checked_add_signed(dy)?;
                    if x >= terrain.width() || y >= terrain.height() { return None; }
                    cells.push((x,y));
                }
                cells.sort_unstable();
                if cells.is_empty() || cells.len() > 256
                    || cells.windows(2).any(|pair| pair[0] == pair[1])
                { return None; }
                Some(HoverKey { type_name: name, product: ActorId(product), origin,
                    dimensions: dims, cells, revision: header.revision, tick: header.tick })
            });
            let mut hover = view.hover.lock().expect("spatial hover mailbox");
            hover.desire(key);
            hover.preview()
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        { let _ = target; None }
    }

    /// The first sidebar slice submits a named idle-slot build through the
    /// same bounded worker as Deploy. No local QueueProduction prediction.
    pub fn submit_spatial_build(
        &mut self, name: &str, category: crate::sim::production::ProductionCategory,
    ) -> Result<(), String> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let runtime = self.runtime.as_ref().ok_or("missing spatial runtime")?;
            if runtime.resources.rules.general.per_factory_queues {
                return Err("spatial per-factory production not supported yet".into());
            }
            let order = self.spatial_sidebar_header().ok_or("no verified production view")?
                .build_order(name, category).map_err(str::to_owned)?;
            self.submit_spatial_wire_order(order).map(|_| ())
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        { let _ = (name, category); Err("spatial attachment not supported".into()) }
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn submit_spatial_wire_order(
        &mut self, order: super::spatial_replica::Order,
    ) -> Result<SpatialOrderTicket, String> {
        let view = self.spatial_view.as_mut().ok_or("spatial preview is not attached")?;
        let observed_tick = view.last.as_ref().and_then(|picture| picture.header())
            .map(|header| header.tick).ok_or("spatial order requires a verified view")?;
        if view.io.is_busy() {
            return Err("spatial input busy; wait for the outstanding order receipt and next verified view".into());
        }
        let client_order_id = view.next_order_id;
        let order_json = serde_json::to_string(&order)
            .map_err(|_| "spatial order could not be serialized for its ticket".to_owned())?;
        let trace = match &order {
            super::spatial_replica::Order::Deploy { unit } =>
                view.trace.deploy(unit.0, &view.selection, client_order_id),
            _ => None,
        };
        if let Some(trace) = &trace { trace.generated(); }
        let submitted = view.io.submit_admitted_order(
            order,
            trace.as_ref().map(|trace| trace.wire()),
            super::spatial_replica::OrderAdmission { client_order_id, observed_tick },
        ).map_err(|error| match error {
            super::spatial_io::SubmitError::Busy =>
                "spatial input busy; wait for the outstanding operation receipt".to_owned(),
            super::spatial_io::SubmitError::NoCurrentView =>
                "spatial order requires a new verified view".to_owned(),
            super::spatial_io::SubmitError::Closed => "spatial attachment is closed".to_owned(),
        });
        if let Err(error) = submitted {
            if let Some(trace) = &trace { trace.abort(); }
            return Err(error);
        }
        if let Some(trace) = &trace { trace.submitted(observed_tick); }
        view.hover.get_mut().expect("spatial hover mailbox").invalidate();
        view.last_trace = trace;
        view.trace_view_observed = false;
        view.trace_render = None;
        view.trace_render_done = false;
        view.next_order_id = view.next_order_id.wrapping_add(1);
        view.last_order = Some(SpatialOrderRecord {
            client_order_id, observed_tick, state: SpatialOrderState::Submitted,
        });
        log::info!("spatial order submitted: client_order_id {client_order_id}, observed tick {observed_tick}, order {order_json}");
        Ok(SpatialOrderTicket { client_order_id, observed_tick })
    }

    /// Optional exact building result for this render, never an authority input.
    pub fn spatial_trace_render_target(&self) -> Option<u64> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        { self.spatial_view.as_ref()?.trace_render.as_ref().map(|candidate| candidate.actor) }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        { None }
    }

    /// Called only after the actual draw observer and successful hand-off.
    pub fn finish_spatial_trace_present(&mut self, actor: u64) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if let Some(view) = self.spatial_view.as_mut()
            && !view.trace_render_done
            && let Some(candidate) = view.trace_render.clone()
            && candidate.actor == actor
            && let Some(trace) = &view.last_trace
            && view.last.as_ref().and_then(|picture| picture.header())
                .is_some_and(|h| h.revision == candidate.revision && h.tick == candidate.tick)
            && self.runtime.as_ref().is_some_and(|r| r.simulation.session().tick() == 0)
        {
            trace.presented(candidate);
            view.trace_render_done = true;
            view.trace_render = None;
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let _ = actor;
    }

    /// The latest client-side ticket and admission state for UI/diagnostics.
    /// An execution tick or resulting object identity is deliberately absent:
    /// only a subsequent verified view can supply that evidence.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn last_spatial_order(&self) -> Option<&SpatialOrderRecord> {
        self.spatial_view.as_ref().and_then(|view| view.last_order.as_ref())
    }

    /// Replace the client-side presentation selection only. It changes the
    /// draw actors' selected bits so native selection and order-eligibility
    /// queries see the clicked group, but it never writes gameplay state,
    /// queues a command, or issues a Select order to the server.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn set_spatial_selection(&mut self, ids: &[u64]) -> bool {
        let applied = {
            let Some(runtime) = self.runtime.as_mut() else { return false; };
            runtime.simulation.select_spatial_draw_actors(ids)
        };
        if !applied { return false; }
        let Some(view) = self.spatial_view.as_mut() else { return false; };
        view.selection.clear();
        view.selection.extend_from_slice(ids);
        view.trace.selected(ids);
        self.forget_frame();
        true
    }

    /// Web builds have no spatial draw-actor attachment; match native API.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub fn set_spatial_selection(&mut self, ids: &[u64]) -> bool {
        let _ = ids;
        false
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn begin_spatial_preview_state(&mut self) -> Result<(), String> {
        if self.spatial_preview { return Err("spatial preview already started".into()); }
        self.copilot.stop();
        self.reclaim(true);
        self.spatial_preview = true;
        self.forget_frame();
        self.spare = None;
        let runtime = self.runtime.as_mut().ok_or("missing preview runtime")?;
        let bootstrap_tick = runtime.simulation.session().tick();
        runtime.simulation.replace_spatial_draw_actors(&[], &runtime.resources.rules)?;
        runtime.simulation.reset_spatial_draw_fog();
        if bootstrap_tick != 0 { return Err("spatial preview requires a fresh tick-zero skirmish".into()); }
        Ok(())
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn install_spatial_preview(&mut self, io: super::spatial_io::SpatialIo) {
        self.spatial_view = Some(SpatialPreview {
            io, last: None, fog: Vec::new(), next_poll: Instant::now(),
            hover: std::sync::Mutex::new(Default::default()),
            next_order_id: 1, last_order: None, selection: Vec::new(),
            trace: spatial_trace::TraceState::from_env(self.scenario_generation),
            last_trace: None, trace_view_observed: false,
            trace_render: None, trace_render_done: false,
        });
    }

    /// Tests need a stable one-view window between view and order probes.
    #[cfg(any(test, feature = "test-support"))]
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn pause_spatial_preview_polling_for_test(&mut self) {
        if let Some(view) = self.spatial_view.as_mut() {
            view.next_poll = Instant::now() + Duration::from_secs(3600);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn begin_spatial_preview_for_test(
        &mut self,
        io: Result<super::spatial_io::SpatialIo, String>,
    ) -> Result<(), String> {
        self.begin_spatial_preview_state()?;
        self.install_spatial_preview(io?);
        Ok(())
    }

    /// Called on the app thread. Publish into the ordinary native frame
    /// capture path, without a SimWrite or a local Logic pass. Poll failures
    /// retain the last picture and stop the attachment until teardown.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn service_spatial_preview(&mut self, rect: super::spatial_replica::Rect) -> Result<bool, String> {
        use super::spatial_io::{Completion, Operation};
        let Some(mut view) = self.spatial_view.take() else { return Ok(false); };
        // Always restore the taken view state, including every early error
        // return: a failed completion must retain the last verified picture
        // (read-only) while the closed transport stops new polls/orders.
        let result = (|| -> Result<bool, String> {
        let mut changed = false;
        if let Some(completion) = view.io.take_completion() {
            match completion {
                Completion::View(picture) => {
                    changed |= view.hover.get_mut().expect("spatial hover mailbox").invalidate();
                    // Even a slow poll must leave a short service window
                    // for hover and explicit input before its next poll.
                    view.next_poll = view.next_poll.max(Instant::now() + Duration::from_millis(40));
                    let actors_changed = view.last.as_ref().is_none_or(|old| old.actors() != picture.actors());
                    let production_changed = picture.header().is_some_and(|new|
                        view.last.as_ref().and_then(|old| old.header())
                            .is_none_or(|old| !old.same_production(new)));
                    // Economy-only updates must wake the GUI even if actors
                    // and fog are unchanged. Do not modify the local world.
                    changed |= production_changed;
                    let fog: Vec<_> = picture.cells().values().filter(|cell| cell.revealed)
                        .map(|cell| (cell.x, cell.y, cell.visible)).collect();
                    if actors_changed || fog != view.fog {
                        self.forget_frame();
                        let runtime = self.runtime.as_mut().ok_or("preview runtime removed")?;
                        if actors_changed {
                            let rows: Vec<_> = picture.actors().values().map(|a| crate::sim::world::SpatialDrawActor {
                                id: a.id.0, owner_key: &a.owner_key, owned: a.owned,
                                type_name: &a.type_name, category: a.category, cell: (a.x, a.y),
                                world: a.world, level: a.level, facing: a.facing, health: a.health,
                            }).collect();
                            runtime.simulation.replace_spatial_draw_actors(&rows, &runtime.resources.rules)?;
                            if !runtime.simulation.select_spatial_draw_actors(&view.selection) {
                                view.selection.clear();
                                view.trace.selected(&[]);
                            }
                        }
                        runtime.simulation.update_spatial_draw_fog(&view.fog, &fog);
                        view.fog = fog;
                        changed = true;
                    }
                    if view.last.is_none() && let Some(header) = picture.header() {
                        log::info!("spatial native preview received first verified view: server tick {}, actors {}, local tick remains 0", header.tick, picture.actors().len());
                    }
                    if !view.trace_view_observed
                        && let Some(trace) = &view.last_trace
                        && let Some(record) = &view.last_order
                        && let SpatialOrderState::Queued { tick, .. } = &record.state
                        && record.client_order_id == trace.client_order_id
                        && let Some(header) = picture.header()
                        && header.tick >= *tick
                        && let Some(runtime) = self.runtime.as_ref()
                    {
                        trace.view_observed(header.revision, header.tick,
                            picture.actors().contains_key(&super::spatial_replica::ActorId(trace.actor())),
                            runtime.simulation.session().tick());
                        view.trace_view_observed = true;
                    }
                    view.trace_render = None;
                    if !view.trace_render_done
                        && let Some(trace) = &view.last_trace
                        && let Some(record) = &view.last_order
                        && let SpatialOrderState::Queued { tick, sequence } = &record.state
                        && record.client_order_id == trace.client_order_id
                        && let Some(runtime) = self.runtime.as_ref()
                    {
                        view.trace_render = trace.candidate(&picture, *tick, *sequence,
                            runtime.simulation.session().tick());
                    }
                    if view.trace_render.is_some() && !changed {
                        self.forget_frame();
                        changed = true;
                    }
                    view.last = Some(picture);
                }
                Completion::Placement { request, preview } => {
                    changed |= view.hover.get_mut().expect("spatial hover mailbox").complete(request, preview);
                }
                Completion::Failed { message, .. } => {
                    if let Some(trace) = &view.last_trace { trace.abort(); }
                    return Err(message);
                }
                Completion::Order(reply) => {
                    let Some(record) = view.last_order.as_mut() else {
                        return Err("spatial order receipt without a submitted order".into());
                    };
                    match reply {
                        super::spatial_replica::OrderReply::Queued { tick, sequence } => {
                            let client_order_id = record.client_order_id;
                            let observed_tick = record.observed_tick;
                            record.state = SpatialOrderState::Queued { tick, sequence };
                            log::info!(
                                "spatial order admitted: client_order_id {client_order_id}, observed tick {observed_tick}, admission tick {tick}, sequence {sequence}; execution awaits a verified view"
                            );
                        }
                        super::spatial_replica::OrderReply::Error { message, fatal } => {
                            let client_order_id = record.client_order_id;
                            log::warn!(
                                "spatial order refused: client_order_id {client_order_id}, fatal {fatal}: {message}"
                            );
                            if let Some(trace) = &view.last_trace { trace.abort(); }
                            record.state = SpatialOrderState::Refused { message };
                        }
                    }
                    changed = true;
                }
            }
        }
        if !view.io.is_busy() && Instant::now() >= view.next_poll {
            view.io.submit(Operation::View(rect)).map_err(|e| format!("spatial preview poll: {e:?}"))?;
            view.next_poll = Instant::now() + Duration::from_millis(100);
        } else if !view.io.is_busy() && view.io.has_current_view() {
            if let Some(request) = view.hover.get_mut().expect("spatial hover mailbox").next() {
                view.io.submit(Operation::Placement(request))
                    .map_err(|e| format!("spatial held preview submit: {e:?}"))?;
            }
        }
        Ok(changed)
        })();
        self.spatial_view = Some(view);
        result
    }

    /// A test-only host without VERA AI, simulation module or team script
    /// drivers, for client-layer unit tests that never step those systems.
    /// Debug/test builds stop loudly if any team or VERA AI commander runs
    /// on a world installed here.
    #[cfg(any(test, feature = "test-support"))]
    pub fn without_drivers_for_test() -> Self {
        Self::new(SimDrivers::NONE)
    }

    /// Monotonic generation bumped on every mutation or replacement of the
    /// installed world.
    pub fn world_generation(&self) -> u64 {
        self.world_generation
    }

    /// Monotonic generation bumped whenever a scenario is installed or taken.
    pub fn scenario_generation(&self) -> u64 {
        self.scenario_generation
    }

    /// Cached local factory slots for a lent tick when `PerFactoryQueues=yes`.
    pub fn lent_factory_slots(
        &self,
    ) -> Option<&[crate::sim::production::PlayerFactorySlotView]> {
        self.lent_factory_slots.as_deref()
    }

    /// Whether a completed lent job still has an unconsumed result waiting to
    /// be recorded by the tick driver.
    pub fn has_pending_job_result(&self) -> bool {
        self.job_result.is_some()
    }

    /// The installed scenario's runtime, for reading: the published frame
    /// while the runtime is lent.
    pub fn runtime(&self) -> Option<&SimRuntime> {
        if self.lent {
            return self.presentation.as_deref();
        }
        self.picture.as_deref().or(self.runtime.as_ref())
    }

    /// Called after the presentation frame and its display membership have
    /// been captured. Scripted layouts keep their live object callbacks.
    pub fn freeze_map_picture(&mut self, world_only: bool) {
        self.copilot.stop();
        if let Some(runtime) = self.runtime.as_mut() {
            self.presentation = None;
            self.spare = None;
            if world_only {
                runtime.simulation.discard_picture_gameplay();
                self.picture = self.runtime.take().map(Box::new);
            }
        }
    }

    pub fn has_picture_scene(&self) -> bool {
        self.picture.is_some()
    }

    /// The installed world's rules, if any.
    pub fn rules(&self) -> Option<&crate::rules::ruleset::RuleSet> {
        self.runtime().map(|rt| &rt.resources.rules)
    }

    /// Use the installed Country's effective Side, never its house color.
    pub fn campaign_text_color(&self, enabled: bool) -> Option<[f32; 3]> {
        if !enabled {
            return None;
        }
        let rt = self.runtime()?;
        let sim = &rt.simulation;
        let house = sim.houses().get(&sim.session().current_house()?)?;
        crate::render::campaign_ui::Theme::battlefield(
            sim.session().game_mode(),
            &rt.resources.rules,
            sim.interner().resolve(house.house_type_id()),
        )
    }

    /// The live scenario's pinned player, including a successfully restored save.
    pub fn local_player_owner(&self) -> Option<&str> {
        let sim = &self.runtime()?.simulation;
        sim.session()
            .current_house()
            .map(|owner| sim.interner().resolve(owner))
    }

    /// HouseClass 4F860B/4F8732 services audio/network inside Main_Tick.
    /// The retained frame owns this hold; ordinary modal/input dispatch waits.
    pub fn house_outcome_wait_pending(&self) -> bool {
        self.runtime()
            .is_some_and(|rt| rt.simulation.pending_outcome_wait().is_some())
    }

    /// Native mirror A8ED9C is copied from Scenario+35A2. App consumers read
    /// the session owner directly, including before its presentation effect
    /// drains.
    pub fn campaign_input_locked(
        &self,
        mode: crate::app::match_runtime::session::SessionMode,
    ) -> bool {
        self.runtime().is_some_and(|runtime| {
            runtime.simulation.session().input_locked()
                || (runtime.simulation.session().scenario_paused()
                    && matches!(
                        mode,
                        crate::app::match_runtime::session::SessionMode::Campaign
                            | crate::app::match_runtime::session::SessionMode::Skirmish
                    ))
        })
    }

    /// The installed world's committed simulation tick, or 0 without a world.
    pub fn committed_tick(&self) -> u64 {
        self.runtime()
            .map_or(0, |runtime| runtime.simulation.session().tick())
    }

    /// The live runtime while it is home; `None` while a tick has it. For
    /// diagnostics that read what drawing may not (objects' paths, the path
    /// grid): they show nothing beside a lent tick.
    pub fn home_runtime(&self) -> Option<&SimRuntime> {
        self.runtime.as_ref()
    }

    pub fn is_installed(&self) -> bool {
        self.lent || self.runtime.is_some() || self.has_picture_scene()
    }

    /// Whether a job holds the runtime on the simulation thread.
    pub fn is_lent(&self) -> bool {
        self.lent
    }

    /// Whether ordinary frames may tick on the simulation thread
    /// ([`sim_thread_available`]). The threaded browser build lends nothing
    /// until its worker runs; the other browser builds have none.
    pub fn thread_enabled(&self) -> bool {
        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        return sim_thread_available()
            && self.worker.as_ref().is_some_and(|worker| worker.running)
            // The browser's decoder is also a JavaScript instance owned by this thread.
            && !crate::util::content_crypt::installed()
            && !self.has_ext_modules();
        #[cfg(not(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        )))]
        sim_thread_available()
    }

    /// Whether the match runs Wasm extension modules. In the browser each
    /// one is a JavaScript instance of the main thread (wasm-ext
    /// `browser.rs`), so such a match never lends a tick to the worker. A
    /// lent runtime has none: it was lent because it had none.
    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    fn has_ext_modules(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|runtime| !runtime.simulation.ext_modules().is_empty())
    }

    /// The start of a frame-loop pass: whether it may go on. A pass goes on
    /// only once a lent tick has ended; until then it draws the frame
    /// published for the tick, and the pass the tick's end wakes
    /// ([`Self::set_wake`]) finishes it. With `wait`, a desktop pass goes on
    /// anyway and waits for the tick (`sim_tick::finish_threaded_frame`), for
    /// runs whose pictures must each follow a finished tick. The browser's
    /// main thread traps if it waits on another thread, so there `wait`
    /// changes nothing; there this also starts the simulation worker for the
    /// first scenario that can use it.
    pub fn pass_may_run(&mut self, wait: bool) -> bool {
        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        if let Some(worker) = &mut self.worker {
            worker.running |= worker.ready.load(std::sync::atomic::Ordering::Acquire);
        } else if self.is_installed()
            && sim_thread_available()
            && crate::web::sim_worker::available()
        {
            self.worker = Some(SimWorker::spawn());
        }
        self.job_ended() || (wait && !BROWSER_THREADS)
    }

    /// Have the simulation thread call `wake` whenever a lent job ends.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_wake(&mut self, wake: SimWake) {
        self.wake = Some(wake);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn has_wake(&self) -> bool {
        self.wake.is_some()
    }

    /// Whether no lent job is still running, without waiting for one. An
    /// ended job's runtime waits in the host, still lent: reads keep seeing
    /// the job's frame until a write or [`Self::take_job_result`] takes it
    /// back, which then need not wait.
    fn job_ended(&mut self) -> bool {
        if !self.lent || self.ended.is_some() {
            return true;
        }
        let worker = self.worker.as_ref().expect("a lent runtime has a worker");
        self.ended = worker.returned.take();
        if let Some((_, _, Some(cpu))) = self.ended {
            self.simulation_thread_cpu = cpu;
        }
        // A worker's panic aborts it, so its tick never comes back.
        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        if self.ended.is_none() {
            crate::web::sim_worker::raise_worker_panic();
        }
        self.ended.is_some()
    }

    /// Reclaim any prior lent job so a caller can capture the home world's
    /// presentation frame before [`Self::lend`].
    pub fn reclaim_for_lend(&mut self) {
        self.reclaim(true);
    }

    /// Run `job` on the simulation thread with the runtime, publishing the
    /// world as it is now. Reads serve that frame until a write takes the
    /// runtime back. Returns false, running nothing, when no runtime is
    /// installed.
    /// Hand the installed runtime to the simulation thread to run `job`.
    pub fn lend(&mut self, job: SimJob) -> bool {
        self.lend_prepared(job, LendPreparation::default())
    }

    /// Hand the installed runtime to the simulation thread to run `job`,
    /// carrying the presentation preparation cost, frame-capture counters, and
    /// cached per-factory slots measured before hand-off.
    pub fn lend_prepared(&mut self, job: SimJob, prep: LendPreparation) -> bool {
        self.reclaim(true);
        if self.spatial_preview || self.runtime.is_none() {
            return false;
        }
        self.snapshot_costs.frame += prep.frame_capture_time;
        self.snapshot_costs.frames += prep.frame_captures;
        self.lent_jobs += 1;
        if self.lent_jobs == EARLY_RETURN_REPORT_JOBS {
            self.report_early_returns();
        }
        // The frame drawn while the tick runs is the world as it finds it.
        let copy_started = Instant::now();
        self.ensure_presentation_copy();
        self.copy_cost = prep.prepare_cost + copy_started.elapsed();
        let runtime = self.runtime.take().expect("installed runtime");
        self.lent_factory_slots = prep.factory_slots.or_else(|| {
            let rules = &runtime.resources.rules;
            if !rules.general.per_factory_queues {
                return None;
            }
            let world = &runtime.simulation;
            Some(
                world
                    .session()
                    .current_house()
                    .map(|owner| world.interner().resolve(owner))
                    .map_or_else(Vec::new, |owner| {
                        crate::sim::production::player_factory_slots_for_owner(world, rules, owner)
                    }),
            )
        });
        self.worker
            .get_or_insert_with(SimWorker::spawn)
            .jobs
            .put(Some((runtime, job, self.wake.clone())));
        self.lent = true;
        true
    }

    /// Log how many lent jobs a write took back early, then start counting
    /// again. Such a job ran while the main thread waited for it, so the two
    /// did not overlap; common ones are worth finding.
    fn report_early_returns(&mut self) {
        if self.lent_jobs > 0 {
            let costs = std::mem::take(&mut self.snapshot_costs);
            log::info!(
                "Simulation thread: {} of the last {} ticks were taken back early; \
                 frame {:.3} ms mean over {}, world copy {:.3} ms mean over {}",
                self.early_returns,
                self.lent_jobs,
                costs.frame_ms(),
                costs.frames,
                costs.copy_ms(),
                costs.copies,
            );
        }
        self.lent_jobs = 0;
        self.early_returns = 0;
    }

    /// Wait for a lent runtime to come back. A panic in the job resumes here.
    /// `early` when the caller is not the one collecting the job's result.
    fn reclaim(&mut self, early: bool) {
        if !self.lent {
            return;
        }
        self.lent = false;
        self.lent_factory_slots = None;
        self.early_returns += u32::from(early);
        let wait_started = Instant::now();
        let (runtime, result, cpu) = match self.ended.take() {
            Some(returned) => returned,
            None => self
                .worker
                .as_ref()
                .expect("a lent runtime has a worker")
                .wait(),
        };
        let waited = wait_started.elapsed();
        if let Some(cpu) = cpu {
            self.simulation_thread_cpu = cpu;
        }
        self.runtime = Some(runtime);
        // The tick moved the world past the frame it found, which has done
        // its work: reads see the live world again.
        let drop_started = Instant::now();
        self.forget_frame();
        self.lend_cost = Some(self.copy_cost + waited + drop_started.elapsed());
        match result {
            Ok(result) => self.job_result = Some(result),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    /// The simulation thread's CPU time at the end of the last job the host
    /// collected; zero before the first.
    pub fn simulation_thread_cpu(&self) -> Duration {
        self.simulation_thread_cpu
    }

    /// The last lent job's result, waiting for the job if it still runs.
    pub fn take_job_result(&mut self) -> Option<SimJobResult> {
        self.reclaim(false);
        self.job_result.take()
    }

    /// The senders whose departures the frames left
    /// (`Simulation::take_departed_senders`). Asked read-only first: most
    /// passes have none, and a write drops the presentation frame, which the
    /// next read captures again. While a job runs, `runtime()` is its frame,
    /// so the world comes back and is asked.
    pub fn take_departed_senders(&mut self) -> Vec<i8> {
        if !self.lent
            && !self
                .runtime()
                .is_some_and(|runtime| runtime.simulation.has_departed_senders())
        {
            return Vec::new();
        }
        self.write_sim(SimWrite::Network)
            .map(|runtime| runtime.simulation.take_departed_senders())
            .unwrap_or_default()
    }

    /// The simulation's pending radar terrain and visibility marks, or
    /// `None` with none to take or no world. Check read-only first, as
    /// [`Self::take_departed_senders`] does.
    /// The marks are hand-off state for the minimap that no frame records, so
    /// taking them keeps the frame: a lent tick comes back first, as for any
    /// write, but a frame captured since stands.
    pub fn take_radar_marks(
        &mut self,
    ) -> Option<(
        Vec<(u16, u16)>,
        crate::sim::dirty_cells::RadarVisibilityMarks,
    )> {
        if !self.lent
            && !self
                .runtime()
                .is_some_and(|rt| rt.has_radar_terrain_dirty() || rt.has_radar_visibility_marks())
        {
            return None;
        }
        self.reclaim(true);
        self.runtime.as_mut().map(|rt| {
            (
                rt.take_radar_terrain_dirty(),
                rt.take_radar_visibility_marks(),
            )
        })
    }

    /// The simulation's client outbox (`Simulation::take_client_outbox`):
    /// the `Notify`s and `SimEvent`s its frames since the last take left
    /// for client modules (RFC 0001 section 10). A [`SimWrite::Presentation`]
    /// write: hand-off state that is neither saved nor hashed. `None`
    /// without a world. Taken at a frame's tail, while the runtime is home.
    pub fn take_client_outbox(&mut self) -> Option<crate::sim::ext_state::ClientOutbox> {
        self.write_sim(SimWrite::Presentation)
            .map(|runtime| runtime.simulation.take_client_outbox())
    }

    /// Mutable access to the installed runtime for one write route; a lent
    /// runtime comes back first.
    pub fn write_sim(&mut self, route: SimWrite) -> Option<&mut SimRuntime> {
        if self.spatial_preview { return None; }
        if route == SimWrite::Command { self.copilot.mark_manual(); }
        self.reclaim(true);
        self.forget_frame();
        self.runtime.as_mut()
    }

    /// Drop the world copy and advance `world_generation`: the world may
    /// change. The copy's world is kept for the next copy to bring up to date
    /// (`Simulation::presentation_copy`).
    fn forget_frame(&mut self) {
        self.world_generation = self.world_generation.wrapping_add(1);
        if let Some(copy) = self.presentation.take() {
            self.spare = Some(copy.simulation);
        }
    }

    /// Ensure the presentation copy of the home world exists, reusing the
    /// spare allocation when available.
    pub fn ensure_presentation_copy(&mut self) {
        if self.presentation.is_none()
            && let Some(runtime) = self.runtime.as_mut()
        {
            let viewer = runtime.simulation.session().current_house();
            let reuse = self.spare.take();
            let started = Instant::now();
            self.presentation = Some(Box::new(runtime.presentation_copy(viewer, reuse)));
            self.snapshot_costs.copy += started.elapsed();
            self.snapshot_costs.copies += 1;
        }
    }

    /// What the last lent job cost this thread, to weigh against the tick
    /// it freed this thread from: the frame's copy and drop, and any wait
    /// for a job that was not back when this thread needed the world. A
    /// simulation thread that runs slower than this one, on a busy machine
    /// or a slower core, shows up in that wait. `None` before the first job
    /// of a scenario is back.
    pub fn lend_cost(&self) -> Option<Duration> {
        self.lend_cost
    }

    /// The world drawing reads beside [`Self::frame`]: its copy without the
    /// objects while one stands for the current world, else the live world.
    /// The objects are the frame's.
    pub fn presentation(&self) -> Option<&SimRuntime> {
        self.presentation.as_deref().or_else(|| self.runtime())
    }

    /// The [`SimWrite::Tick`] route: the installed runtime and the checksum
    /// owner its tick borrows at the native queue boundary, together.
    pub fn tick_parts(&mut self) -> Option<(&mut SimRuntime, &mut FrameChecksumState)> {
        if self.spatial_preview { return None; }
        self.reclaim(true);
        self.forget_frame();
        let runtime = self.runtime.as_mut()?;
        Some((runtime, &mut self.frame_checksums))
    }

    pub fn copilot_active(&self) -> bool { !self.spatial_preview && self.copilot.active() }
    pub fn edit_copilot(&mut self,edit:CopilotEdit)->Result<String,String> {
        if self.spatial_preview { return Err("Spatial attachment is active; local Copilot is unavailable".into()); }
        if !self.copilot.active() {return Err("Enable Copilot first".into());}
        self.reclaim(true);
        let rt=self.runtime.as_ref().ok_or("No live match")?;
        self.copilot.driver.as_mut().ok_or("No Copilot driver")?
            .edit_intent(&rt.simulation,edit)
    }

    pub fn stop_copilot(&mut self) { self.copilot.stop(); }

    /// Why the Copilot stopped by itself since the last call, for the player.
    pub fn take_copilot_fault(&mut self) -> Option<String> {
        if self.spatial_preview { return None; }
        self.copilot.driver.as_mut()?.take_fault()
    }

    /// The same home-world frame owner, additionally lending the local
    /// Copilot boundary. Active Copilot frames are never lent/deferred.
    pub fn frame_parts_with_copilot(&mut self, threaded: bool) -> Option<(&mut SimRuntime,
        &mut FrameChecksumState, &mut LocalCopilot)> {
        if self.spatial_preview { return None; }
        self.reclaim(true);
        if !threaded { self.forget_frame(); }
        let runtime = self.runtime.as_mut()?;
        Some((runtime, &mut self.frame_checksums, &mut self.copilot))
    }

    /// Only the higher app layer supplies the Wasm implementation. The
    /// match layer stays free of the extension runtime dependency.
    /// In a network match `live` is its session: only a room whose players all
    /// accepted the module can start one.
    pub fn toggle_copilot(&mut self, live: Option<&mut crate::net::live_commands::LiveCommandSession>,
        make: impl FnOnce() -> Box<dyn CopilotDriver>) -> Result<String, String> {
        if self.spatial_preview { return Err("Spatial attachment is active; local Copilot is unavailable".into()); }
        if self.copilot.active() {
            self.copilot.stop();
            // A room's agreement starts one Copilot per match.
            return Ok(if live.is_some() { "Copilot OFF for the rest of this match" }
                else { "Copilot OFF — manual control" }.into());
        }
        if live.as_ref().is_some_and(|live| live.automation_policy().is_none()
            || live.startup_pending() || live.restoring_match()) {
            return Err("No released LAN automation agreement".into());
        }
        self.reclaim(true);
        let runtime = self.runtime.as_ref().ok_or("No live match")?;
        let driver = self.copilot.driver.get_or_insert_with(make);
        match live {
            Some(live) => driver.start_network(&runtime.simulation, live),
            None => driver.start(&runtime.simulation),
        }
    }

    /// [`Self::tick_parts`] for a tick about to be lent ([`Self::lend`]):
    /// the frame stands, so the tick publishes the frame the last read
    /// captured instead of capturing the world again. Before it leaves, the
    /// caller writes only what no frame records: the unit voice visit
    /// interest, the hash interval and the profiling switch
    /// (`sim_tick`'s threaded dispatch).
    pub fn lend_parts(&mut self) -> Option<(&mut SimRuntime, &mut FrameChecksumState)> {
        if self.spatial_preview { return None; }
        self.reclaim(true);
        let runtime = self.runtime.as_mut()?;
        Some((runtime, &mut self.frame_checksums))
    }

    /// The multiplayer checksum ring the tick records and compares.
    pub fn checksum_history(&self) -> &MultiplayerChecksumHistory {
        self.frame_checksums.checksum_history()
    }

    /// Install `runtime` in place of any current one, with the host's
    /// drivers ([`Self::new`]) plugged in: every match the client starts or
    /// loads passes here. A loaded save has them already:
    /// `StagedPlayerSave::load` takes them for its restore.
    pub fn install(&mut self, runtime: Option<SimRuntime>) {
        self.install_for(runtime, crate::sim::runtime::ScenarioPurpose::Play);
    }

    /// A frozen scene is always drawn from the home world. It cannot
    /// lend a tick, so it needs no spare copy of the world.
    pub fn install_for(
        &mut self,
        mut runtime: Option<SimRuntime>,
        purpose: crate::sim::runtime::ScenarioPurpose,
    ) {
        drop(self.take_runtime());
        if let Some(incoming) = &mut runtime {
            incoming.simulation.attach_drivers(self.drivers);
            self.dominator_ripples.resume_in(&mut incoming.simulation);
        }
        self.runtime = runtime;
        self.world_generation = self.world_generation.wrapping_add(1);
        self.scenario_generation = self.scenario_generation.wrapping_add(1);
        // The first copy of the world is a whole one, tens of milliseconds
        // at 20,000 objects. Taken while the scenario loads, the first lent
        // tick only brings it up to date.
        if purpose == crate::sim::runtime::ScenarioPurpose::Play
            && self.thread_enabled()
            && let Some(runtime) = self.runtime.as_mut()
        {
            let viewer = runtime.simulation.session().current_house();
            self.spare = Some(runtime.presentation_copy(viewer, None).simulation);
        }
    }

    /// A seek replaces time inside a single read-only match. Ripples from
    /// the departing frame must never leak into a restored earlier frame.
    pub fn install_viewer_frame(&mut self, runtime: SimRuntime) {
        drop(self.take_runtime());
        self.dominator_ripples = Default::default();
        self.install(Some(runtime));
    }

    /// Remove the installed runtime, retaining the process's Dominator ripples.
    pub fn take_runtime(&mut self) -> Option<SimRuntime> {
        self.copilot.stop();
        self.reclaim(true);
        self.report_early_returns();
        self.job_result = None;
        self.lend_cost = None;
        self.forget_frame();
        self.scenario_generation = self.scenario_generation.wrapping_add(1);
        self.lent_factory_slots = None;
        self.spare = None;
        self.picture = None;
        let preview = std::mem::take(&mut self.spatial_preview);
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        { self.spatial_view = None; }
        let mut runtime = self.runtime.take()?;
        if preview { return Some(runtime); }
        self.dominator_ripples.take_from(&mut runtime.simulation);
        Some(runtime)
    }
}

/// A question about the live world a draw asks every frame (a cursor's
/// preview, a hover): answered while the world is home and the answer kept
/// in `kept`, which the draws beside a lent tick read (docs/en/sim-thread.md).
/// Each one is also asked before a tick leaves
/// (`cursor::answer_kept_questions`), so a kept answer is one tick old at
/// most even when every frame is lent. `kept` is a cell because the draws
/// that ask hold the app state through `&`.
pub fn home_answer<T: Clone>(
    host: &SimHost,
    kept: &std::cell::RefCell<T>,
    ask: impl FnOnce() -> T,
) -> T {
    if host.is_lent() {
        return kept.borrow().clone();
    }
    let answer = ask();
    *kept.borrow_mut() = answer.clone();
    answer
}

/// What frame captures and world presentation copies cost this thread since
/// the last report ([`SimHost::report_early_returns`]).
#[derive(Clone, Copy, Debug, Default)]
struct SnapshotCosts {
    frame: Duration,
    frames: u32,
    copy: Duration,
    copies: u32,
}

impl SnapshotCosts {
    fn frame_ms(self) -> f64 {
        self.frame.as_secs_f64() * 1000.0 / f64::from(self.frames.max(1))
    }

    fn copy_ms(self) -> f64 {
        self.copy.as_secs_f64() * 1000.0 / f64::from(self.copies.max(1))
    }
}

/// The threaded browser build, whose main thread may never wait for the
/// simulation thread (docs/en/sim-thread.md, "The browser").
const BROWSER_THREADS: bool = cfg!(all(
    feature = "wasm-threads",
    target_arch = "wasm32",
    target_os = "unknown"
));

/// How many lent jobs pass between two log lines on early returns.
const EARLY_RETURN_REPORT_JOBS: u32 = 1024;

/// The simulation thread: runs each lent job and sends the runtime back.
/// It ends when the host drops it.
struct SimWorker {
    /// The next job and who to wake when it ends; `None` ends the thread.
    jobs: Arc<Handoff<Option<LentJob>>>,
    returned: Arc<Handoff<Returned>>,
    /// Browser: set by the Web Worker once it runs, which can take a moment
    /// after [`Self::spawn`] or never happen.
    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    ready: Arc<std::sync::atomic::AtomicBool>,
    /// Browser: `ready` as the last pass found it, so one pass's frames
    /// agree on whether they can be lent.
    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    running: bool,
}

impl SimWorker {
    #[cfg(not(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    )))]
    fn spawn() -> Self {
        let (jobs, returned) = (Arc::new(Handoff::default()), Arc::new(Handoff::default()));
        let (job_queue, send_back) = (Arc::clone(&jobs), Arc::clone(&returned));
        std::thread::Builder::new()
            .name("simulation".into())
            // The main thread's size: a tick recurses as deep there.
            .stack_size(crate::util::GAME_STACK_BYTES)
            .spawn(move || run_jobs(&job_queue, &send_back))
            .expect("start the simulation thread");
        Self { jobs, returned }
    }

    /// The browser has no `std::thread`: the thread is a Web Worker sharing
    /// the engine's memory, with the main thread's stack size.
    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    fn spawn() -> Self {
        let (jobs, returned) = (Arc::new(Handoff::default()), Arc::new(Handoff::default()));
        let (job_queue, send_back) = (Arc::clone(&jobs), Arc::clone(&returned));
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let started = Arc::clone(&ready);
        crate::web::sim_worker::spawn(Box::new(move || {
            started.store(true, std::sync::atomic::Ordering::Release);
            run_jobs(&job_queue, &send_back);
        }));
        Self {
            jobs,
            returned,
            ready,
            running: false,
        }
    }

    /// Wait for the lent runtime to come back.
    fn wait(&self) -> Returned {
        // A wait on another thread traps on the browser's main thread, so
        // the rare write that takes a tick back there spins until it ends.
        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        loop {
            if let Some(returned) = self.returned.take() {
                return returned;
            }
            crate::web::sim_worker::raise_worker_panic();
            std::hint::spin_loop();
        }
        #[cfg(not(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        )))]
        self.returned.wait()
    }
}

impl Drop for SimWorker {
    fn drop(&mut self) {
        self.jobs.put(None);
    }
}

type LentJob = (SimRuntime, SimJob, Option<SimWake>);

/// The simulation thread's loop.
fn run_jobs(jobs: &Handoff<Option<LentJob>>, returned: &Handoff<Returned>) {
    while let Some((mut runtime, job, wake)) = jobs.wait() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut runtime)));
        // For the performance panel's Threads row: this thread's clock, read
        // here, goes back with the job.
        let cpu = crate::app::diagnostics::thread_load::calling_thread_cpu();
        returned.put((runtime, result, cpu));
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// One value at a time between the main thread and the simulation thread.
/// Its lock spins instead of waiting on the browser's main thread
/// (`util::sync`); a standard channel's sender may wait there on a lock of
/// its own. Only the simulation thread and desktop's main thread
/// [`Self::wait`].
struct Handoff<T> {
    value: Mutex<Option<T>>,
    filled: Condvar,
}

impl<T> Default for Handoff<T> {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            filled: Condvar::new(),
        }
    }
}

impl<T> Handoff<T> {
    fn put(&self, value: T) {
        *self.value.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
        self.filled.notify_one();
    }

    /// The value, if one was put since the last take.
    fn take(&self) -> Option<T> {
        self.value
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// The next value, waiting for it.
    fn wait(&self) -> T {
        let mut value = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(value) = value.take() {
                return value;
            }
            value = self
                .filled
                .wait(value)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Whether ordinary frames can tick on the simulation thread: in every
/// desktop build, and in the browser only in its threaded build, once the
/// worker runs ([`SimHost::thread_enabled`]) and when the page asks for it
/// ([`set_browser_sim_thread`]). Unit tests tick inline too: they read the
/// world straight after a frame, and the host's own tests cover lending.
fn sim_thread_available() -> bool {
    (!cfg!(all(feature = "wasm", target_arch = "wasm32")) || BROWSER_THREADS)
        && !cfg!(any(test, feature = "test-support"))
        && browser_sim_thread() != Some("0")
}

/// The page's setting for the browser's experimental simulation worker
/// (`web::set_simulation_thread`): `0`, the default, keeps it off; `1` lends
/// a frame when that saves the main thread time; `always` lends every frame
/// the worker can take. The first read fixes it. Desktop has no setting.
fn browser_sim_thread() -> Option<&'static str> {
    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    return Some(crate::web::sim_worker::browser_sim_thread());
    #[cfg(not(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    )))]
    None
}

/// Whether a frame the browser's worker can take goes to it whatever its
/// published frame costs the main thread: the page's `always`, for
/// exercising the worker. Otherwise a frame goes only when that saves the
/// main thread time (`sim_tick::advance_in_game_runtime_mode`).
pub fn sim_thread_always() -> bool {
    sim_thread_available() && browser_sim_thread() == Some("always")
}

// docs/en/sim-thread.md moves the host onto its own thread; it must stay Send.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<SimHost>();
};

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::sim::command_queue::{ChecksumMismatch, FrameInfo, FrameInfoCompareGate};
    use crate::sim::world::Simulation;

    #[test]
    fn copilot_host_needs_the_rooms_agreement_on_a_lan() {
        use crate::net::{live_commands::{StartupAgreement,LiveCommandSession,LiveCommandMode},
            reliable::{LanConnectionConfig,LanConnections,RetryTiming},udp::{LanUdpTransport,UdpBindConfig}};
        use std::{net::{Ipv4Addr,SocketAddr},num::NonZeroU32};
        let bind=SocketAddr::from((Ipv4Addr::LOCALHOST,0));
        let transport=LanUdpTransport::bind(UdpBindConfig {primary:bind,alternate:bind},
            LanConnections::new(LanConnectionConfig::default(),RetryTiming::LAN_GUEST_COMPLETED_GLOBAL)).unwrap();
        let rate=NonZeroU32::new(5).unwrap();
        let agreement=StartupAgreement::new([(0,0)],[0],77,10,30,rate,0,0,"","").unwrap();
        let mut live=LiveCommandSession::new(agreement,transport,0,77,rate,LiveCommandMode::Lan,None).unwrap();
        let mut host=SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.toggle_copilot(Some(&mut live),||panic!("unapproved room cannot construct Worker")).is_err());
        assert!(!host.copilot_active());
    }

    #[test]
    fn copilot_host_manual_route_and_match_retirement() {
        use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}};
        struct Probe { active: bool, fault: Option<String>, manual: Arc<AtomicBool>, stops: Arc<AtomicUsize> }
        impl CopilotDriver for Probe {
            fn active(&self) -> bool { self.active }
            fn edit_intent(&mut self,_:&Simulation,
                edit:CopilotEdit)->Result<String,String> {
                assert!(self.active);
                assert!(matches!(edit,CopilotEdit::SetCell(12,10)));
                Ok("beacon forwarded".into())
            }
            fn start(&mut self, _: &Simulation) -> Result<String, String> { self.active = true; Ok("on".into()) }
            fn take_fault(&mut self) -> Option<String> { self.fault.take() }
            fn stop(&mut self) { if self.active { self.stops.fetch_add(1, Ordering::SeqCst); } self.active = false; }
            fn before_frame(&mut self, _: &mut Simulation, _: &crate::rules::ruleset::RuleSet,
                _: std::collections::BTreeSet<u64>, manual: bool) { self.manual.store(manual, Ordering::SeqCst); }
            fn observe_native(&mut self, _: &Simulation, _: &crate::sim::command::CommandRecord, _: bool) {}
            fn finish_frame(&mut self, _: bool) {}
        }
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        let manual = Arc::new(AtomicBool::new(false));
        let stops = Arc::new(AtomicUsize::new(0));
        host.toggle_copilot(None, || Box::new(Probe { active: false, fault: Some("trap".into()), manual: Arc::clone(&manual), stops: Arc::clone(&stops) })).unwrap();
        assert!(host.copilot_active());
        assert_eq!(host.edit_copilot(CopilotEdit::SetCell(12,10)).unwrap(),"beacon forwarded");
        assert!(host.write_sim(SimWrite::Command).is_some());
        let (runtime, _, driver) = host.frame_parts_with_copilot(false).unwrap();
        driver.before_frame(&mut runtime.simulation, &runtime.resources.rules, Default::default(), false);
        assert!(manual.load(Ordering::SeqCst));
        driver.before_frame(&mut runtime.simulation, &runtime.resources.rules, Default::default(), false);
        assert!(!manual.load(Ordering::SeqCst));
        assert_eq!(host.take_copilot_fault().as_deref(), Some("trap"));
        assert_eq!(host.take_copilot_fault(), None, "told once");
        drop(host.take_runtime());
        assert!(!host.copilot_active());
        assert_eq!(stops.load(Ordering::SeqCst), 1);
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(!host.copilot_active(), "no automatic restart in a new match");
        assert!(host.edit_copilot(CopilotEdit::SetCell(12,10)).is_err());
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn failed_spatial_preview_blocks_all_local_gameplay_until_new_install() {
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.begin_spatial_preview(Err("fixture refused".into())).is_err());
        assert!(host.spatial_preview_active());
        assert_eq!(host.committed_tick(), 0);
        for route in [SimWrite::Command, SimWrite::Debug, SimWrite::Lifecycle,
            SimWrite::Tick, SimWrite::Network, SimWrite::Presentation, SimWrite::Rules] {
            assert!(host.write_sim(route).is_none());
        }
        assert!(host.tick_parts().is_none());
        assert!(host.lend_parts().is_none());
        assert!(!host.lend(Box::new(|_| panic!("preview must never run a simulation job"))));
        assert_eq!(host.committed_tick(), 0);
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(!host.spatial_preview_active());
        assert!(host.write_sim(SimWrite::Command).is_some());
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn spatial_test_host() -> (
        SimHost,
        std::sync::mpsc::Sender<super::super::spatial_io::Completion>,
        std::sync::mpsc::Receiver<super::super::spatial_io::Operation>,
    ) {
        use super::super::spatial_io::{Completion, Operation, SpatialIo};
        let (operation_sender, operation_receiver) = std::sync::mpsc::channel();
        let (completion_sender, completion_receiver) = std::sync::mpsc::channel();
        let io = SpatialIo::spawn(move |operation: Operation| {
            if operation_sender.send(operation).is_err() {
                return Completion::Failed { message: "test operation receiver gone".into(), uncertain_order: false };
            }
            completion_receiver.recv().unwrap_or(Completion::Failed {
                message: "test completion sender gone".into(), uncertain_order: false,
            })
        }, Arc::new(|| {})).unwrap();
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        host.begin_spatial_preview_for_test(Ok(io)).unwrap();
        (host, completion_sender, operation_receiver)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn spatial_test_picture(revision: u64) -> Arc<super::super::spatial_replica::Replica> {
        use super::super::spatial_replica::{ExpectedWorld, Replica, Rect};
        let expected = ExpectedWorld {
            map_source_sha256: "a".repeat(64), rules_hash: "b".repeat(16), width: 2, height: 2,
        };
        let rect = Rect { x: 0, y: 0, width: 2, height: 2 };
        let value = serde_json::json!({
            "schema": "vera20k.spatial.view.v1",
            "map_source_sha256": expected.map_source_sha256,
            "rules_hash": expected.rules_hash,
            "map_width": 2, "map_height": 2,
            "rect": rect,
            "revision": revision, "baseline": null,
            "tick": revision * 10, "binary_frame": revision * 10,
            "house": {"name": "Home", "credits": 10000, "spent_credits": 0,
                "power_output": 0, "power_drain": 0},
            "factories": [], "build_options": [],
            "actors": {"upsert": [], "remove": []},
            "cells": {"upsert": [], "remove": []}
        });
        let mut replica = Replica::default();
        replica.apply(&expected, rect, serde_json::from_value(value).unwrap()).unwrap();
        Arc::new(replica)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn spatial_actor_test_host() -> (
        SimHost,
        std::sync::mpsc::Sender<super::super::spatial_io::Completion>,
        std::sync::mpsc::Receiver<super::super::spatial_io::Operation>,
    ) {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use super::super::spatial_io::{Completion, Operation, SpatialIo};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=AMCV\n[BuildingTypes]\n0=GACNST\n\
             [AMCV]\nStrength=1000\nDeploysInto=GACNST\nSpeed=4\nSight=0\n\
             [GACNST]\nStrength=1000\nUndeploysInto=AMCV\nConstructionYard=yes\n"
        )).unwrap();
        let mut sim = Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.register_house(HouseState::new(owner, 0, None, true, 0, 10));
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules;

        let (operation_sender, operation_receiver) = std::sync::mpsc::channel();
        let (completion_sender, completion_receiver) = std::sync::mpsc::channel();
        let io = SpatialIo::spawn(move |operation: Operation| {
            if operation_sender.send(operation).is_err() {
                return Completion::Failed { message: "test operation receiver gone".into(), uncertain_order: false };
            }
            completion_receiver.recv().unwrap_or(Completion::Failed {
                message: "test completion sender gone".into(), uncertain_order: false,
            })
        }, Arc::new(|| {})).unwrap();
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(runtime));
        host.begin_spatial_preview_for_test(Ok(io)).unwrap();
        (host, completion_sender, operation_receiver)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn spatial_actor_picture(revision: u64) -> Arc<super::super::spatial_replica::Replica> {
        use super::super::spatial_replica::{ExpectedWorld, Rect, Replica};
        let expected = ExpectedWorld {
            map_source_sha256: "a".repeat(64), rules_hash: "b".repeat(16), width: 490, height: 490,
        };
        let rect = Rect { x: 265, y: 131, width: 64, height: 64 };
        let value = serde_json::json!({
            "schema": "vera20k.spatial.view.v1",
            "map_source_sha256": expected.map_source_sha256,
            "rules_hash": expected.rules_hash,
            "map_width": 490, "map_height": 490,
            "rect": rect,
            "revision": revision, "baseline": null,
            "tick": revision * 10, "binary_frame": revision * 10,
            "house": {"name": "Americans", "credits": 10000, "spent_credits": 0,
                "power_output": 0, "power_drain": 0},
            "factories": [], "build_options": [],
            "actors": {"upsert": [{
                "id": "42", "owner_key": "Americans", "owner": "Americans", "owned": true,
                "type_name": "AMCV", "category": "Unit", "x": 294, "y": 162,
                "world": [75392, 41600, 104], "level": 1, "facing": 0, "health": 1000
            }], "remove": []},
            "cells": {"upsert": [], "remove": []}
        });
        let mut replica = Replica::default();
        replica.apply(&expected, rect, serde_json::from_value(value).unwrap()).unwrap();
        Arc::new(replica)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn accept_spatial_view(
        host: &mut SimHost,
        completions: &std::sync::mpsc::Sender<super::super::spatial_io::Completion>,
        operations: &std::sync::mpsc::Receiver<super::super::spatial_io::Operation>,
        rect: super::super::spatial_replica::Rect,
        picture: Arc<super::super::spatial_replica::Replica>,
    ) {
        host.service_spatial_preview(rect).unwrap();
        let super::super::spatial_io::Operation::View(requested) =
            operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
                panic!("the next operation must be a view request");
            };
        assert_eq!(requested, rect);
        host.spatial_view.as_mut().unwrap().next_poll = Instant::now() + Duration::from_secs(3600);
        completions.send(super::super::spatial_io::Completion::View(picture)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if host.service_spatial_preview(rect).unwrap() { break; }
            assert!(Instant::now() < deadline, "verified view was not published");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_view_draw_actor_can_be_selected_without_a_local_command() {
        use super::super::spatial_io::Operation;
        use super::super::spatial_replica::Rect;
        let (mut host, completions, operations) = spatial_actor_test_host();
        let rect = Rect { x: 265, y: 131, width: 64, height: 64 };
        accept_spatial_view(&mut host, &completions, &operations, rect, spatial_actor_picture(1));
        assert!(host.runtime().unwrap().simulation.entities().get(42).is_some());
        assert_eq!(host.runtime().unwrap().simulation.session().tick(), 0);
        assert!(matches!(operations.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
        assert!(host.set_spatial_selection(&[42]));
        assert!(host.runtime().unwrap().simulation.entities().is_selected(42));
        assert_eq!(host.committed_tick(), 0);
        assert!(matches!(operations.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_d_key_deploy_record_decodes_to_the_wire_deploy_order() {
        use super::super::spatial_io::Operation;
        use super::super::spatial_replica::Rect;
        let (mut host, completions, operations) = spatial_actor_test_host();
        let rect = Rect { x: 265, y: 131, width: 64, height: 64 };
        accept_spatial_view(&mut host, &completions, &operations, rect, spatial_actor_picture(1));
        let record = {
            let runtime = host.runtime().unwrap();
            let owner = runtime.simulation.interner().get("Americans").unwrap();
            runtime.simulation.encode_deploy_record(owner, 42).unwrap()
        };
        host.submit_spatial_order(&crate::sim::command::Command::SynchronizedRecord { record }).unwrap();
        match operations.recv_timeout(Duration::from_secs(5)).unwrap() {
            Operation::Order(order) => assert_eq!(
                serde_json::to_value(order).unwrap(), serde_json::json!({"action": "deploy", "unit": "42"})),
            _ => panic!("a D-key Deploy record must still submit the wire Deploy order"),
        }
        assert_eq!(host.committed_tick(), 0);
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_deploy_routes_to_remote_admission_and_queued_receipt_is_not_execution() {
        use super::super::spatial_io::{Completion, Operation};
        use super::super::spatial_replica::{OrderReply, Rect};
        let (mut host, completions, operations) = spatial_test_host();
        let rect = Rect { x: 0, y: 0, width: 2, height: 2 };
        let deploy = || crate::sim::command::Command::DeployMcv { entity_id: 42 };
        assert_eq!(host.submit_spatial_order(&deploy()).unwrap_err(),
            "spatial order requires a verified view");
        assert_eq!(host.service_spatial_preview(rect), Ok(false));
        let Operation::View(requested) = operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("the first operation must be a view request");
        };
        assert_eq!(requested, rect);
        // Stop automatic follow-up polls so this test can inspect exactly one
        // view, one order, and its receipt without a timing window.
        host.spatial_view.as_mut().unwrap().next_poll = Instant::now() + Duration::from_secs(3600);
        completions.send(Completion::View(spatial_test_picture(1))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if host.service_spatial_preview(rect).unwrap() { break; }
            assert!(Instant::now() < deadline, "verified view was not published");
            std::thread::sleep(Duration::from_millis(1));
        }

        let ticket = host.submit_spatial_order(&deploy()).unwrap();
        assert_eq!(ticket, SpatialOrderTicket { client_order_id: 1, observed_tick: 10 });
        assert_eq!(host.last_spatial_order().unwrap().state, SpatialOrderState::Submitted);
        match operations.recv_timeout(Duration::from_secs(5)).unwrap() {
            Operation::Order(order) => assert_eq!(
                serde_json::to_value(order).unwrap(), serde_json::json!({"action": "deploy", "unit": "42"})),
            _ => panic!("the submitted order must be a native deploy operation"),
        }
        // A second click while the first order is outstanding is rejected with
        // an explicit busy reason, never silently accepted or dropped.
        assert!(host.submit_spatial_order(&deploy()).unwrap_err().contains("busy"));
        completions.send(Completion::Order(OrderReply::Queued { tick: 10, sequence: 1 })).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let _ = host.service_spatial_preview(rect);
            if host.last_spatial_order().is_some_and(|record| matches!(
                record.state, SpatialOrderState::Queued { tick: 10, sequence: 1 })) { break; }
            assert!(Instant::now() < deadline, "queued receipt was not observed");
            std::thread::sleep(Duration::from_millis(1));
        }
        // Queued is admission, not execution: no local tick ran and no local
        // draw actor was manufactured from the receipt.
        assert_eq!(host.committed_tick(), 0);
        assert_eq!(host.runtime().unwrap().simulation.session().tick(), 0);
        assert!(host.runtime().unwrap().simulation.entities().selected_ids().next().is_none());
        // The receipt used the last view; another order needs a new view.
        assert_eq!(host.submit_spatial_order(&deploy()).unwrap_err(),
            "spatial order requires a new verified view");
    }

    fn strike_dominator(runtime: &mut SimRuntime, cell: (i16, i16)) {
        *runtime.simulation.psychic_dominator_mut_for_test() =
            crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
                2, cell, None, None,
            );
        runtime.advance_frame_for_tooling(&[], 67).unwrap();
    }

    #[test]
    fn scenario_restart_keeps_dominator_ripples_through_an_empty_shell() {
        let mut outgoing = SimRuntime::from_simulation(Simulation::new());
        strike_dominator(&mut outgoing, (3, 4));
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(outgoing));
        drop(host.take_runtime());
        host.install(None);
        let mut incoming = SimRuntime::from_simulation(Simulation::new());
        strike_dominator(&mut incoming, (7, 8));
        host.install(Some(incoming));
        let live = host.write_sim(SimWrite::Tick).unwrap();
        live.advance_frame_for_tooling(&[], 67).unwrap();
        assert_eq!(
            live.simulation.ion_blasts().collect::<Vec<_>>(),
            [([896, 1152, 0], 2), ([1920, 2176, 0], 2)]
        );
    }

    /// The world copy clones the anims beside the rest of the world: the
    /// copy draws the live world's anims, and the live world keeps them.
    #[test]
    fn the_world_copy_holds_the_anims_the_live_world_keeps() {
        use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::{anim_class::AnimWorldCoord, components::AnimClassSpawnDescriptor};
        let rules_ini = IniFile::from_str("[Animations]\n0=FIRE\n");
        let art_ini = IniFile::from_str("[FIRE]\nEnd=20\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art_ini));
        rules.bind_anim_frame_count_for_test("FIRE", 20);
        let mut sim = Simulation::with_seed(31);
        let fire = sim.intern("FIRE");
        let coord = AnimWorldCoord {
            x: 16512,
            y: 16512,
            z: 0,
        };
        let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
        let anim = sim
            .spawn_anim_at_world(
                &rules,
                AnimClassSpawnDescriptor::new(fire, rx, ry, sub_x, sub_y, z),
                coord,
            )
            .unwrap();
        let mut runtime = SimRuntime::from_simulation(sim);
        let copy = runtime.presentation_copy(None, None);
        assert!(copy.simulation.anim(anim).is_some());
        assert!(runtime.simulation.anim(anim).is_some());
    }

    #[test]
    fn a_pass_goes_on_only_once_the_job_ended_and_its_end_wakes_the_loop() {
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        let woken = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counter = Arc::clone(&woken);
        host.set_wake(Arc::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let (go, wait) = std::sync::mpsc::channel::<()>();
        assert!(host.lend(Box::new(move |_| {
            wait.recv().unwrap();
            Box::new(())
        })));
        // Running: a pass passes beside it, unless it is told to wait.
        assert!(!host.pass_may_run(false));
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 0);
        go.send(()).unwrap();
        while woken.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        assert!(host.pass_may_run(false));
        assert!(host.take_job_result().is_some());
        assert_eq!((host.lent_jobs, host.early_returns), (1, 0));
    }

    #[test]
    fn frame_zero_resets_the_checksum_ring_and_installs_do_not() {
        let mut host = SimHost::without_drivers_for_test();
        assert_eq!(host.frame_checksums.compare_gate(), None);
        host.frame_checksums
            .record_frame_checksum(0x1_05, 0xdead_beef);
        assert_eq!(host.checksum_history().get(0x05), 0xdead_beef);
        assert_eq!(host.checksum_history().get(0x2_05), 0xdead_beef);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(0x1_05, 0))
        );
        // Installing a scenario retains the process ring, as a launch does.
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert_eq!(host.checksum_history().get(0x05), 0xdead_beef);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(0x1_05, 0))
        );

        host.frame_checksums.record_frame_checksum(0, 0x1234_5678);
        assert_eq!(host.checksum_history().get(0), 0);
        assert_eq!(host.checksum_history().get(0x05), 0);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(0, 256))
        );
        host.frame_checksums.record_frame_checksum(1, 0x1234_5678);
        assert_eq!(host.checksum_history().get(1), 0x1234_5678);
    }

    #[test]
    fn frame_info_comparison_starts_at_frame_256_and_reads_current_checksum() {
        let mut host = SimHost::without_drivers_for_test();
        host.frame_checksums.record_frame_checksum(0, 1);
        host.frame_checksums.record_frame_checksum(255, 0x1122_3344);
        let info = |frame, checksum| FrameInfo {
            house_id: 2,
            event_frame: frame,
            checksum,
            timing_word: 0,
            delay: 0,
        };
        assert_eq!(
            host.frame_checksums.compare_frame_info(info(255, 0), 255),
            Ok(false)
        );

        host.frame_checksums.record_frame_checksum(256, 0x5566_7788);
        assert_eq!(
            host.frame_checksums
                .compare_frame_info(info(256, 0x5566_7788), 256),
            Ok(true)
        );
        assert_eq!(
            host.frame_checksums
                .compare_frame_info(info(256, 0x99), 256),
            Err(ChecksumMismatch {
                house_id: 2,
                event_frame: 256,
                delay: 0,
                history_index: 0,
                local_checksum: 0x5566_7788,
                remote_checksum: 0x99,
            })
        );
    }

    #[test]
    fn first_nonzero_frame_opens_comparison_without_startup_grace() {
        let mut host = SimHost::without_drivers_for_test();
        host.frame_checksums.record_frame_checksum(73, 0x1234_5678);
        let info = FrameInfo {
            house_id: 1,
            event_frame: 73,
            checksum: 0x1234_5678,
            timing_word: 0,
            delay: 0,
        };
        assert_eq!(host.frame_checksums.compare_frame_info(info, 73), Ok(true));
    }

    #[test]
    fn nonzero_checksum_restart_uses_frame_plus_256_as_timer_period() {
        let mut host = SimHost::without_drivers_for_test();
        host.frame_checksums.record_frame_checksum(100, 0x1234_5678);
        host.frame_checksums.reset_frame_checksum_history(100);
        assert_eq!(host.checksum_history().get(100), 0);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(100, 356))
        );
        let info = |frame, checksum| FrameInfo {
            house_id: 1,
            event_frame: frame,
            checksum,
            timing_word: 0,
            delay: 0,
        };
        assert_eq!(
            host.frame_checksums.compare_frame_info(info(455, 1), 455),
            Ok(false)
        );
        host.frame_checksums.record_frame_checksum(456, 0x8765_4321);
        assert_eq!(
            host.frame_checksums
                .compare_frame_info(info(456, 0x8765_4321), 456),
            Ok(true)
        );
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_upgrade_preview_rejects_copilot_and_restores_classic_after_install() {
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.begin_spatial_preview(Err("fixture refused".into())).is_err());
        assert!(host.spatial_preview_active());
        assert!(!host.copilot_active());
        assert!(host.edit_copilot(CopilotEdit::SetCell(12, 10)).is_err());
        assert!(host.toggle_copilot(None, || panic!("preview must not construct a local Copilot"))
            .is_err());
        assert!(host.take_copilot_fault().is_none());
        assert!(host.frame_parts_with_copilot(false).is_none());
        assert!(host.frame_parts_with_copilot(true).is_none());
        assert_eq!(host.committed_tick(), 0);
        // Only an explicit new native install clears the attachment and restores Classic.
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(!host.spatial_preview_active());
        assert!(host.write_sim(SimWrite::Command).is_some());
        assert!(host.frame_parts_with_copilot(false).is_some());
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_upgrade_preview_failed_completion_keeps_attachment_frozen() {
        use super::super::spatial_io::{Completion, Operation};
        use super::super::spatial_replica::Rect;
        let (mut host, completions, operations) = spatial_test_host();
        let rect = Rect { x: 0, y: 0, width: 2, height: 2 };
        assert_eq!(host.service_spatial_preview(rect), Ok(false));
        let Operation::View(requested) = operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("the first operation must be a view request");
        };
        assert_eq!(requested, rect);
        completions.send(Completion::Failed {
            message: "connection lost".into(), uncertain_order: true,
        }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let failure = loop {
            match host.service_spatial_preview(rect) {
                Err(error) => break error,
                Ok(_) => {
                    assert!(Instant::now() < deadline, "failed completion was not delivered");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        };
        assert_eq!(failure, "connection lost");
        // A failed/uncertain transport keeps the preview authoritative-read-only:
        // local gameplay, ticks and Copilot remain blocked until an explicit install.
        assert!(host.spatial_preview_active());
        for route in [SimWrite::Command, SimWrite::Debug, SimWrite::Lifecycle,
            SimWrite::Tick, SimWrite::Network, SimWrite::Presentation, SimWrite::Rules] {
            assert!(host.write_sim(route).is_none());
        }
        assert!(host.tick_parts().is_none());
        assert!(host.lend_parts().is_none());
        assert!(!host.lend(Box::new(|_| panic!("failed preview must never run a simulation job"))));
        assert!(!host.copilot_active());
        assert!(host.toggle_copilot(None, || panic!("failed preview must not construct Copilot")).is_err());
        assert_eq!(host.committed_tick(), 0);
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(!host.spatial_preview_active());
        assert!(host.write_sim(SimWrite::Command).is_some());
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_preview_failed_handshake_freezes_host_without_local_fallback() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use super::super::spatial_connection::Connection;
        use super::super::spatial_io::SpatialIo;
        use super::super::spatial_replica::{ExpectedWorld, Rect};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut buffer = [0u8; 4096];
            let _ = socket.read(&mut buffer).unwrap();
            let body = br#"{"error":"attach world mismatch"}"#;
            write!(socket, "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            socket.write_all(body).unwrap();
        });
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        let connection = Connection::new(address, &"a".repeat(64), ExpectedWorld {
            map_source_sha256: "a".repeat(64), rules_hash: "b".repeat(16), width: 1, height: 1,
        }).unwrap();
        let io = SpatialIo::start(connection, Arc::new(|| {})).unwrap();
        host.begin_spatial_preview_for_test(Ok(io)).unwrap();
        let rect = Rect { x: 0, y: 0, width: 1, height: 1 };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut failure = None;
        while Instant::now() < deadline {
            if let Err(error) = host.service_spatial_preview(rect) {
                failure = Some(error);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let failure = failure.expect("handshake failure must reach the host");
        assert!(failure.contains("attach world mismatch"), "{failure}");
        worker.join().unwrap();
        assert!(host.spatial_preview_active());
        assert_eq!(host.committed_tick(), 0);
        for route in [SimWrite::Command, SimWrite::Debug, SimWrite::Lifecycle,
            SimWrite::Tick, SimWrite::Network, SimWrite::Presentation, SimWrite::Rules] {
            assert!(host.write_sim(route).is_none());
        }
        assert!(host.tick_parts().is_none());
        assert!(host.lend_parts().is_none());
        assert!(!host.lend(Box::new(|_| panic!("failed handshake must never run a local simulation job"))));
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn spatial_preview_failed_after_verified_view_retains_last_picture_and_stays_frozen() {
        use super::super::spatial_io::{Completion, Operation};
        use super::super::spatial_replica::Rect;
        let (mut host, completions, operations) = spatial_test_host();
        let rect = Rect { x: 0, y: 0, width: 2, height: 2 };
        assert_eq!(host.service_spatial_preview(rect), Ok(false));
        let Operation::View(_) = operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("the first operation must be a view request");
        };
        host.spatial_view.as_mut().unwrap().next_poll = Instant::now() + Duration::from_secs(3600);
        completions.send(Completion::View(spatial_test_picture(7))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if host.service_spatial_preview(rect).unwrap() { break; }
            assert!(Instant::now() < deadline, "verified view was not published");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(host.spatial_sidebar_header().map(|h| h.tick), Some(70));
        assert!(host.spatial_view.as_ref().unwrap().last.is_some());
        // Trigger one more poll, then complete it with a transport failure.
        host.spatial_view.as_mut().unwrap().next_poll = Instant::now();
        assert_eq!(host.service_spatial_preview(rect), Ok(false));
        let Operation::View(_) = operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("the follow-up operation must be a view request");
        };
        completions.send(Completion::Failed {
            message: "connection lost".into(), uncertain_order: false,
        }).unwrap();
        let failure_deadline = Instant::now() + Duration::from_secs(5);
        let failure = loop {
            match host.service_spatial_preview(rect) {
                Err(error) => break error,
                Ok(_) => {
                    assert!(Instant::now() < failure_deadline, "failure was not delivered");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        };
        assert_eq!(failure, "connection lost");
        // The last verified picture survives for read-only presentation and
        // diagnostics; the closed transport stops new polls/orders and local writes.
        assert!(host.spatial_preview_active());
        assert_eq!(host.spatial_sidebar_header().map(|h| h.tick), Some(70));
        assert_eq!(host.spatial_view.as_ref().unwrap().last.as_ref().unwrap().header().map(|h| h.tick), Some(70));
        assert!(host.spatial_view.as_ref().unwrap().io.is_closed());
        assert_eq!(host.service_spatial_preview(rect), Ok(false));
        assert!(matches!(operations.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
        assert_eq!(host.submit_spatial_order(&crate::sim::command::Command::DeployMcv { entity_id: 42 }).unwrap_err(),
            "spatial attachment is closed");
        for route in [SimWrite::Command, SimWrite::Debug, SimWrite::Lifecycle,
            SimWrite::Tick, SimWrite::Network, SimWrite::Presentation, SimWrite::Rules] {
            assert!(host.write_sim(route).is_none());
        }
        assert!(host.tick_parts().is_none());
        assert!(host.lend_parts().is_none());
        assert!(!host.lend(Box::new(|_| panic!("failed preview must never run a simulation job"))));
        assert_eq!(host.committed_tick(), 0);
    }
}
