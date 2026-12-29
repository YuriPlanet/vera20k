//! Own the CLI's match and adapt requests to the headless engine APIs.

use std::path::PathBuf;
use std::collections::{BTreeMap, VecDeque};

use crate::headless_scenario;
use crate::rules::object_type::ObjectCategory;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::intern::InternedId;
use crate::sim::production::{
    ProductionCategory, build_options_for_owner, placement_preview_for_owner_with_overlays,
    power_balance_for_owner,
};
use crate::sim::runtime::SimRuntime;
use crate::sim::world::{FrameEffects, NativeDeployTraceEvent, Simulation, TickLane};
pub use crate::sim::world::spatial_compute::ComputeMode;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
use crate::skirmish_launch::expanded_roster::CheckedExpandedRoster;
use crate::util::fixed_math::SIM_TICK_HZ;

use super::command::{Order, Request};
use super::observe::{
    BuildOption, Event, Factory, FinishReason, House, NativeDeployTraceResult, Object, Observation, SCHEMA,
};

const MAX_STEP: u32 = 4096;
/// Default tile side used when a serial/parallel spatial mode is selected
/// without an explicit --spatial-tile.
pub const DEFAULT_SPATIAL_TILE_SIDE: u16 = 64;

/// CLI spelling of the per-session spatial mode. Classic/ordinary is the
/// unchanged legacy path.
pub fn parse_spatial_mode(value: &str) -> Result<ComputeMode, String> {
    match value {
        "classic" | "ordinary" => Ok(ComputeMode::Ordinary),
        "serial" => Ok(ComputeMode::Serial),
        "parallel" => Ok(ComputeMode::Parallel),
        _ => Err("--spatial-mode must be classic, ordinary, serial or parallel".into()),
    }
}

/// CLI reader for --spatial-tile (8..=512).
pub fn parse_spatial_tile(value: &str) -> Result<u16, String> {
    value
        .parse::<u16>()
        .ok()
        .filter(|tile| (8..=512).contains(tile))
        .ok_or_else(|| "--spatial-tile must be between 8 and 512".into())
}

/// Combine --spatial-mode and an optional --spatial-tile into the session
/// opt-in, refusing a tile on the classic path instead of ignoring it.
pub fn resolve_spatial_options(
    mode: ComputeMode,
    tile: Option<u16>,
) -> Result<(ComputeMode, u16), String> {
    match (mode, tile) {
        (ComputeMode::Ordinary, Some(_)) => {
            Err("--spatial-tile requires --spatial-mode serial or parallel".into())
        }
        (mode, Some(tile)) if !(8..=512).contains(&tile) => {
            let _ = mode;
            Err("--spatial-tile must be between 8 and 512".into())
        }
        (mode, Some(tile)) => Ok((mode, tile)),
        (mode, None) => Ok((mode, DEFAULT_SPATIAL_TILE_SIDE)),
    }
}
const FACTORY_CATEGORIES: [ProductionCategory; 6] = [
    ProductionCategory::Building,
    ProductionCategory::Defense,
    ProductionCategory::Infantry,
    ProductionCategory::Vehicle,
    ProductionCategory::Aircraft,
    ProductionCategory::Ship,
];

#[derive(Debug)]
pub struct SessionOptions {
    pub retail_dir: PathBuf,
    pub map: String,
    pub seed: u32,
    pub opponents: Vec<(LaunchCountry, AiDifficulty)>,
    pub max_ticks: Option<u64>,
    /// The local player watches the computer houses play each other, as the
    /// Skirmish page's Observer does: it needs two opponents or more.
    pub spectate: bool,
    /// Bot seats (RFC 0001 6j): (opponent index in `opponents`, a bot file
    /// in the Bots folder, `bot_files::bots_dir`).
    pub bots: Vec<(usize, String)>,
    /// Opt-in checked expanded roster (1 human + 0..=119 native AI). When set,
    /// `opponents` must be empty and `spectate`/`bots` are refused; the legacy
    /// opponent path stays untouched when this is `None`.
    pub expanded_roster: Option<CheckedExpandedRoster>,
    /// Per-session spatial execution opt-in installed before tick zero.
    /// `ComputeMode::Ordinary` (default) keeps the classic path unchanged.
    pub spatial_mode: ComputeMode,
    /// Tile side for `Serial`/`Parallel` (8..=512); ignored for `Ordinary`.
    pub spatial_tile: u16,
}

pub struct Session {
    runtime: SimRuntime,
    house: InternedId,
    /// Set by any fatal native frame error. A poisoned session refuses all
    /// further input, advance and state/view reads; only Quit/Eof can finish
    /// it, so a partially written frame is never published as committed state.
    poisoned: bool,
    max_ticks: Option<u64>,
    spectate: bool,
    map_source_sha256: Option<String>,
    rules_hash: String,
    next_trace_ticket: u64,
    trace_pending: BTreeMap<u64, (u64, Option<u64>)>,
    trace_results: VecDeque<NativeDeployTraceResult>,
}

impl Session {
    pub fn start(options: SessionOptions) -> Result<(Self, Event), String> {
        let mut launch = match (&options.expanded_roster, options.opponents.is_empty()) {
            (Some(roster), true) => {
                if options.spectate {
                    return Err("expanded roster cannot be combined with --spectate".into());
                }
                if !options.bots.is_empty() {
                    return Err("expanded roster cannot be combined with --bot".into());
                }
                roster.to_launch_session(&options.map)?
            }
            (Some(_), false) => {
                return Err("expanded roster cannot be combined with --opponents".into());
            }
            (None, _) => {
                if options.opponents.len() > crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT {
                    return Err("more than 7 opponents requires an expanded roster file".into());
                }
                headless_scenario::battle_session(&options.map, &options.opponents)
            }
        };
        if options.spectate {
            if options.opponents.len() < 2 {
                return Err("--spectate needs two opponents or more".into());
            }
            let local = &mut launch.humans[0];
            local.set_observer(true);
            local.slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
        }
        let bots = options
            .bots
            .iter()
            .map(|(opponent, file)| {
                let seat = launch
                    .opponents
                    .get(*opponent)
                    .ok_or_else(|| format!("--bot {}: no such opponent", opponent + 1))?;
                Ok(crate::skirmish_launch::BotSeat {
                    raw_slot_index: seat.raw_slot_index,
                    file: file.clone(),
                    sha256: crate::bot_files::digest_of(file)?,
                    policy: Default::default(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        launch.set_bot_seats(bots)?;
        let loaded = headless_scenario::load_session(
            &options.retail_dir,
            &options.map,
            options.seed,
            launch,
        )?;
        let sim = loaded.sim();
        let house = sim
            .session()
            .current_house()
            .filter(|id| sim.houses().contains_key(id))
            .ok_or("skirmish did not load a local house")?;
        use crate::map::source::LoadedMapSource;
        let map_source_sha256 = match &loaded.source {
            LoadedMapSource::Loose { source_sha256, .. }
            | LoadedMapSource::Mix { source_sha256, .. }
            | LoadedMapSource::Bundled { source_sha256, .. } => Some(source_sha256.clone()),
            _ => None,
        };
        let mut session = Self::from_runtime(loaded.runtime, house, options.max_ticks);
        session.set_spatial_compute_mode(options.spatial_mode, options.spatial_tile)?;
        session.map_source_sha256 = map_source_sha256;
        session.spectate = options.spectate;
        let ready = Event::Ready {
            schema: SCHEMA,
            map: options.map,
            seed: options.seed,
            observation: session.observe(),
        };
        Ok((session, ready))
    }

    /// Install the per-session spatial execution mode before tick zero.
    /// `ComputeMode::Ordinary` restores the classic path. Fails if called
    /// after the first native tick or for a tile outside 8..=512.
    pub fn set_spatial_compute_mode(
        &mut self,
        mode: ComputeMode,
        tile_side: u16,
    ) -> Result<(), String> {
        self.runtime.simulation.set_spatial_compute_mode(mode, tile_side)
    }

    /// The installed per-session spatial mode (Ordinary when classic).
    pub fn spatial_compute_mode(&self) -> ComputeMode {
        self.runtime.simulation.spatial_compute_mode()
    }

    /// A session over a runtime the caller built, for a match loaded some
    /// other way and for tests that need no retail files.
    pub fn from_runtime(
        mut runtime: SimRuntime,
        house: InternedId,
        max_ticks: Option<u64>,
    ) -> Self {
        // Each observation hashes the state it reports (`observe`). The
        // periodic frame hashes feed replay logs and sync checks, which this
        // CLI does not produce, and a launch hashes every frame by default:
        // an interval no tick reaches skips them. A frame that ends the match
        // still hashes.
        runtime
            .simulation
            .hash_state_every(std::num::NonZeroU64::MAX);
        let rules_hash = format!("{:016x}", runtime.resources.rules.simulation_config_hash());
        Self {
            runtime,
            house,
            poisoned: false,
            max_ticks,
            spectate: false,
            map_source_sha256: None,
            rules_hash,
            next_trace_ticket: 1,
            trace_pending: BTreeMap::new(),
            trace_results: VecDeque::new(),
        }
    }

    pub(super) fn sim(&self) -> &Simulation {
        &self.runtime.simulation
    }

    #[cfg(test)]
    pub(super) fn player_house_for_preview_test(&self) -> crate::sim::intern::InternedId {
        self.house
    }

    #[cfg(test)]
    pub(super) fn sim_mut_for_test(&mut self) -> &mut Simulation {
        &mut self.runtime.simulation
    }

    #[cfg(test)]
    pub(super) fn poison_for_test(&mut self) {
        self.poisoned = true;
    }

    pub fn eof(&self) -> Event {
        self.finish(FinishReason::Eof)
    }

    pub fn handle(&mut self, request: Request) -> Event {
        if self.poisoned {
            if let Request::Quit = request {
                return self.finish(FinishReason::Quit);
            }
            return Event::Error {
                message: "session poisoned by an earlier fatal native frame; reopen a new session".into(),
                fatal: true,
            };
        }
        let result = match request {
            Request::State => {
                return Event::State {
                    observation: self.observe(),
                };
            }
            Request::BuildOptions => return self.build_options(),
            Request::Quit => return self.finish(FinishReason::Quit),
            Request::Tick { ticks } if (1..=MAX_STEP).contains(&ticks) => return self.step(ticks),
            Request::Tick { .. } => Err(format!("ticks must be in 1..={MAX_STEP}")),
            Request::Order { order } => self.queue(order),
            Request::TracedDeploy { unit } => self.queue_traced_deploy(unit),
            Request::Placement { type_name, x, y } => self.placement(&type_name, x, y),
            Request::PlacementHeld { type_name, product, x, y } =>
                self.placement_held(&type_name, product, x, y),
            Request::Cell { x, y } => self.cell(x, y),
            Request::View { rect } => self.frame_view(rect).map(|view| Event::View { view }),
        };
        result.unwrap_or_else(|message| Event::Error {
            message,
            fatal: false,
        })
    }

    fn queue_traced_deploy(&mut self, unit: u64) -> Result<Event, String> {
        let ticket = self.next_trace_ticket;
        // Reject before native admission; no wrap, truncation or reuse.
        if !crate::sim::mission::MissionCom::valid_deploy_trace_ticket(ticket) {
            return Err("native trace ticket exhausted".into());
        }
        let Event::Queued { tick } = self.queue_with_trace(Order::Deploy { unit }, ticket)? else {
            return Err("unexpected native deploy admission event".into());
        };
        self.next_trace_ticket += 1;
        // Diagnostic eviction never modifies gameplay or queued commands.
        if self.trace_pending.len() >= 32 { let _ = self.trace_pending.pop_first(); }
        self.trace_pending.insert(ticket, (unit, None));
        Ok(Event::TracedQueued { tick, native_ticket: format!("n{ticket}") })
    }

    fn queue(&mut self, order: Order) -> Result<Event, String> {
        self.queue_with_trace(order, 0)
    }

    fn queue_with_trace(&mut self, order: Order, ticket: u64) -> Result<Event, String> {
        let sim = self.sim();
        if sim.session().input_locked() {
            return Err("scenario input is locked".into());
        }
        if let Some(reason) = order.rejects() {
            return Err(reason.into());
        }
        for &id in order.actors() {
            if !sim.entities().get_with_hot(id).is_some_and(|(actor, hot)| {
                let status = hot.status();
                actor.owner() == self.house
                    && hot.is_alive()
                    && status.is_active()
                    && !status.in_limbo()
            }) {
                return Err(format!("object {id} is not an active local actor"));
            }
        }
        for &id in order.referenced() {
            if !sim
                .entities()
                .get_with_hot(id)
                .is_some_and(|(target, hot)| {
                    hot.is_alive()
                        && !hot.status().in_limbo()
                        && (target.owner() == self.house
                            || sim.fog().is_cell_visible(
                                self.house,
                                target.position.rx(),
                                target.position.ry(),
                            ))
                })
            {
                return Err(format!("object {id} is not a visible living object"));
            }
        }
        if let Some((x, y)) = order.cell() {
            self.terrain_cell(x, y)?;
        }
        let rules = &self.runtime.resources.rules;
        let guarded_product = order.guarded_product();
        let payload = order.into_command(|name, super_weapon| {
            let known = if super_weapon {
                rules.super_weapon(name).is_some()
            } else {
                rules.object(name).is_some()
            };
            known
                .then(|| sim.interner().get(name))
                .flatten()
                .ok_or_else(|| format!("unknown order type {name:?}"))
        })?;
        let tick = sim.session().tick();
        // The simulation's issue boundary owns control-grant admission
        // (`Simulation::can_issue_local_command`, as the app's sender uses
        // it). The receiver rechecks the subjects against the live state;
        // the checks above only explain a refusal to the driver.
        if !sim.can_issue_local_command(&payload, rules) {
            return Err("the simulation refuses this order".into());
        }
        if let Some(product) = guarded_product {
            let Command::PlaceReadyBuilding { type_id, rx, ry } = payload else {
                return Err("invalid guarded placement".into());
            };
            if !self.runtime.simulation.issue_spatial_guarded_place(
                self.house, type_id, product, (rx, ry), rules,
            ) {
                return Err("stale or unsupported ready product placement".into());
            }
            return Ok(Event::Queued { tick });
        }
        let envelope = match payload {
            Command::DeployMcv { entity_id } => {
                // D-key Event9 (0x00730AF0 → 0x004C76BC): the record is the
                // DEPLOY event itself. The receiver's weapons-factory cell
                // gate (0x004C778A..0x004C77DE) runs where native runs it.
                // The sender above checks the actor's ownership before
                // constructing the record.
                let record = sim
                    .encode_deploy_record(self.house, entity_id)
                    .ok_or("could not encode deploy event")?;
                CommandEnvelope::synchronized(record, tick)
            }
            payload => CommandEnvelope::new(self.house, tick, payload),
        };
        let admitted = if ticket == 0 {
            self.runtime.simulation.issue_local_command(envelope)
        } else {
            self.runtime.simulation.issue_traced_deploy_command(envelope, ticket)
        };
        if !admitted { return Err("local command queue refused the order".into()); }
        Ok(Event::Queued { tick })
    }

    /// Headless stock House Factory completion links. There is no desktop
    /// Sidebar in this session; explicitly lend the currently active mobile
    /// factory identities to the native completion publisher. That publisher
    /// alone emits the native PLACE record and owns completion accounting.
    /// One stock slot per category; not the GUI's retained cameo order.
    fn mobile_completion_visits(&self) -> Vec<crate::sim::production::ProductionFactoryVisit> {
        use crate::sim::production::ProductionFactoryVisit;
        if self.spectate || self.runtime.resources.rules.general.per_factory_queues {
            return Vec::new();
        }
        let registry = self.sim().production().factories();
        [ProductionCategory::Infantry, ProductionCategory::Vehicle,
         ProductionCategory::Aircraft, ProductionCategory::Ship]
            .into_iter().filter_map(|category| {
                let factory = registry.view(self.house, category)?;
                Some(ProductionFactoryVisit {
                    type_id: factory.object?.type_id,
                    category,
                    construction_order: factory.construction_order(),
                })
            }).collect()
    }

    fn step(&mut self, ticks: u32) -> Event {
        let tick = self.sim().session().tick();
        let remaining = self
            .max_ticks
            .map_or(u64::MAX, |limit| limit.saturating_sub(tick));
        for _ in 0..u64::from(ticks).min(remaining) {
            let visits = self.mobile_completion_visits();
            let mut trace_events = Vec::new();
            let mut overflow = false;
            let frame = match {
                let mut observe = |event| {
                    if trace_events.len() < 128 { trace_events.push(event); }
                    else { overflow = true; }
                };
                let effects = FrameEffects::default().with_production_strip(&visits);
                let mut effects = if self.trace_pending.is_empty() {
                    effects
                } else {
                    effects.with_native_deploy_trace(&mut observe)
                };
                self.runtime.advance_frame(&[], 1000 / SIM_TICK_HZ, TickLane::Ordinary, &mut effects)
            } {
                Ok(frame) => frame,
                Err(error) => {
                    self.poisoned = true;
                    return Event::Error {
                        message: error.to_string(),
                        fatal: true,
                    };
                }
            };
            if frame.network_waiting || frame.network_failure.is_some() || frame.outcome_waiting {
                self.poisoned = true;
                return Event::Error {
                    message: "headless skirmish suspended its frame".into(),
                    fatal: true,
                };
            }
            if frame.tick.frame_committed {
                if overflow { self.trace_pending.clear(); }
                else { self.commit_deploy_trace(trace_events); }
            }
            if !frame.tick.frame_committed {
                // A spectator's view holds the end of a match it took no
                // side in, not a defeat of its own.
                let outcome = (!self.spectate)
                    .then(|| self.sim().ready_outcome_for_owner(self.house))
                    .flatten();
                let reason = match outcome {
                    Some(outcome) => match outcome.kind {
                        HouseOutcomeKind::Victory => FinishReason::Victory,
                        HouseOutcomeKind::Defeat => FinishReason::Defeat,
                    },
                    None => FinishReason::MatchEnded,
                };
                return self.finish(reason);
            }
        }
        if self
            .max_ticks
            .is_some_and(|limit| self.sim().session().tick() >= limit)
        {
            return self.finish(FinishReason::TickLimit);
        }
        Event::State {
            observation: self.observe(),
        }
    }

    #[cfg(test)]
    pub(super) fn trace_pending_for_test(&self, ticket: u64) -> Option<(u64, Option<u64>)> {
        self.trace_pending.get(&ticket).copied()
    }

    fn commit_deploy_trace(&mut self, events: Vec<NativeDeployTraceEvent>) {
        let tick = self.sim().session().tick();
        #[cfg(test)]
        if !events.is_empty() {
            eprintln!("f1d_native_events tick={tick} events={events:?} pending_before={:?}",
                self.trace_pending);
        }
        for event in &events {
            if let NativeDeployTraceEvent::Receiver { ticket, actor, applied } = *event {
                if let Some((expected, receiver_tick)) = self.trace_pending.get_mut(&ticket) {
                    if *expected == actor && applied && receiver_tick.is_none() {
                        *receiver_tick = Some(tick);
                    } else {
                        let _ = self.trace_pending.remove(&ticket);
                    }
                }
            }
        }
        for event in events {
            let NativeDeployTraceEvent::Conversion { ticket, actor, result, .. } = event else { continue; };
            let Some((expected, Some(receiver_tick))) = self.trace_pending.remove(&ticket) else {
                #[cfg(test)]
                eprintln!("f1d_commit_rejected tick={tick} ticket={ticket} reason=no_applied_receiver");
                continue;
            };
            if expected != actor || actor == result || receiver_tick > tick {
                #[cfg(test)]
                eprintln!("f1d_commit_rejected tick={tick} ticket={ticket} reason=identity_or_tick expected={expected} actor={actor} result={result} receiver_tick={receiver_tick}");
                continue;
            }
            let sim = self.sim();
            let original_alive = sim.entities().get_with_hot(actor)
                .is_some_and(|(_, hot)| hot.is_alive() && !hot.status().in_limbo());
            let result_live = sim.entities().get_with_hot(result).is_some_and(|(entity, hot)| {
                entity.owner() == self.house && entity.category() == crate::map::entities::EntityCategory::Structure
                    && hot.is_alive() && !hot.status().in_limbo()
            });
            if original_alive || !result_live {
                #[cfg(test)]
                eprintln!("f1d_commit_rejected tick={tick} ticket={ticket} reason=lifecycle original_alive={original_alive} result_live={result_live} actor={actor} result={result}");
                continue;
            }
            if self.trace_results.len() >= 32 { let _ = self.trace_results.pop_front(); }
            self.trace_results.push_back(NativeDeployTraceResult {
                native_ticket: format!("n{ticket}"), actor_id: actor.to_string(),
                result_actor_id: result.to_string(), receiver_tick: receiver_tick.to_string(),
                commit_tick: tick.to_string(),
            });
        }
    }

    pub(super) fn trace_results(&self) -> Vec<NativeDeployTraceResult> {
        self.trace_results.iter().cloned().collect()
    }

    fn finish(&self, reason: FinishReason) -> Event {
        Event::Finished {
            reason,
            observation: self.observe(),
        }
    }

    fn build_options(&self) -> Event {
        Event::BuildOptions {
            options: self.observe_build_options(),
        }
    }

    pub(super) fn viewer_house(&self) -> InternedId {
        self.house
    }

    pub(super) fn map_source_sha256(&self) -> Option<&str> {
        self.map_source_sha256.as_deref()
    }

    pub(super) fn view_rules_hash(&self) -> String {
        self.rules_hash.clone()
    }

    pub(super) fn observe_build_options(&self) -> Vec<BuildOption> {
        let sim = self.sim();
        let names = sim.interner();
        build_options_for_owner(
            sim,
            &self.runtime.resources.rules,
            names.resolve(self.house),
        )
        .into_iter()
        .filter(|option| option.enabled)
        .map(|option| BuildOption {
            type_name: names.resolve(option.type_id).to_owned(),
            category: option.queue_category,
            cost: option.cost,
        })
        .collect()
    }

    fn placement(&self, name: &str, x: u16, y: u16) -> Result<Event, String> {
        self.terrain_cell(x, y)?;
        let rules = &self.runtime.resources.rules;
        if !rules
            .object(name)
            .is_some_and(|object| object.category == ObjectCategory::Building)
        {
            return Err(format!("unknown building type {name:?}"));
        }
        let sim = self.sim();
        let preview = placement_preview_for_owner_with_overlays(
            sim,
            rules,
            sim.interner().resolve(self.house),
            name,
            x,
            y,
            Some(rules.overlay_registry()),
        )
        .ok_or("placement preview unavailable")?;
        Ok(Event::Placement {
            valid: preview.valid,
            in_build_area: preview.in_build_area,
            foundation_visible: preview.foundation_visible,
            reason: preview.reason.map(|reason| reason.label()),
        })
    }

    /// Publish only actual native per-cell placement results. Never disclose
    /// hidden dynamic occupancy through an otherwise read-only cursor query.
    fn placement_held(&self, name: &str, product: u64, x: u16, y: u16) -> Result<Event, String> {
        use super::observe::{HeldPlacementCell, HeldPlacementPreview};
        self.terrain_cell(x, y)?;
        let sim = self.sim();
        let rules = &self.runtime.resources.rules;
        let type_id = sim.interner().get(name).ok_or("unknown held building type")?;
        if !sim.spatial_ready_product_matches(self.house, type_id, product, rules) {
            return Err("stale or unsupported ready product placement".into());
        }
        let canonical_name = sim.interner().resolve(type_id);
        if canonical_name != name { return Err("noncanonical held building type".into()); }
        let object = rules.object_in_category(ObjectCategory::Building, canonical_name)
            .ok_or("unknown held building type")?;
        let (width, height) = object.foundation.dimensions();
        // Bound the rectangle before native evaluation, including custom
        // foundations. Out-of-map origins must not expose Dummy-cell facts.
        if width == 0 || height == 0 || usize::from(width) * usize::from(height) > 256 {
            return Err("unsupported held foundation size".into());
        }
        let visible = |cx, cy| {
            self.terrain_cell(cx, cy).is_ok() && sim.fog().is_cell_visible(self.house, cx, cy)
        };
        let full_visible = (0..width).all(|dx| (0..height).all(|dy| {
            x.checked_add(dx).zip(y.checked_add(dy))
                .is_some_and(|(cx, cy)| visible(cx, cy))
        }));
        let preview = if full_visible {
            let native = placement_preview_for_owner_with_overlays(
                sim, rules, sim.interner().resolve(self.house), canonical_name, x, y,
                Some(rules.overlay_registry()),
            ).ok_or("placement preview unavailable")?;
            let mut unique = std::collections::BTreeSet::new();
            if native.foundation_visible && !native.cells.is_empty() && native.cells.len() <= 256
                && native.width == width && native.height == height
                && native.rx == x && native.ry == y
                && native.cells.iter().all(|cell| {
                    visible(cell.coord.0, cell.coord.1) && unique.insert(cell.coord)
                })
            {
                Some(HeldPlacementPreview {
                    width, height, valid: native.valid, in_build_area: native.in_build_area,
                    foundation_visible: native.foundation_visible,
                    reason: native.reason.map(|reason| reason.label()),
                    cells: native.cells.into_iter().map(|cell| HeldPlacementCell {
                        x: cell.coord.0, y: cell.coord.1, level: cell.level,
                        slope: cell.slope, valid: cell.valid,
                    }).collect(),
                })
            } else { None }
        } else { None };
        Ok(Event::PlacementHeld {
            tick: sim.session().tick(), product: product.to_string(),
            type_name: canonical_name.to_owned(), x, y, preview,
        })
    }

    fn terrain_cell(
        &self,
        x: u16,
        y: u16,
    ) -> Result<&crate::map::resolved_terrain::ResolvedTerrainCell, String> {
        self.sim()
            .resolved_terrain()
            .and_then(|terrain| terrain.cell(x, y))
            .ok_or_else(|| format!("cell ({x}, {y}) is outside the map"))
    }

    fn cell(&self, x: u16, y: u16) -> Result<Event, String> {
        let cell = self.terrain_cell(x, y)?;
        let fog = self.sim().fog();
        let visible = fog.is_cell_visible(self.house, x, y);
        let revealed = fog.is_cell_revealed(self.house, x, y);
        Ok(Event::Cell {
            x,
            y,
            revealed,
            visible,
            level: revealed.then_some(cell.level),
            land_type: revealed.then_some(cell.land_type),
        })
    }

    pub(super) fn observe_house(&self) -> House {
        let sim = self.sim();
        let names = sim.interner();
        let economy = sim.houses().get(&self.house).map(|house| house.economy());
        let (power_output, power_drain) = power_balance_for_owner(
            sim,
            &self.runtime.resources.rules,
            names.resolve(self.house),
        );
        House {
            name: sim.house_display_name(self.house).to_owned(),
            credits: economy.map_or(0, |economy| economy.credits()),
            spent_credits: economy.map_or(0, |economy| economy.spent_credits()),
            power_output,
            power_drain,
        }
    }

    fn observe(&self) -> Observation {
        let sim = self.sim();
        let names = sim.interner();
        let mut units = Vec::new();
        let mut contacts = Vec::new();
        for (id, entity, hot) in sim.entities().iter_with_hot() {
            if !hot.is_alive() || hot.status().in_limbo() {
                continue;
            }
            let (x, y) = (entity.position.rx(), entity.position.ry());
            let rows = if entity.owner() == self.house {
                &mut units
            } else if sim.fog().is_cell_visible(self.house, x, y) {
                &mut contacts
            } else {
                continue;
            };
            rows.push(Object {
                id,
                type_name: names.resolve(entity.type_ref()).to_owned(),
                owner: sim.house_display_name(entity.owner()).to_owned(),
                category: entity.category(),
                x,
                y,
                health: hot.health().current(),
            });
        }
        let (map_width, map_height) = sim
            .resolved_terrain()
            .map_or((0, 0), |terrain| (terrain.width(), terrain.height()));
        Observation {
            tick: sim.session().tick(),
            binary_frame: sim.session().binary_frame(),
            state_hash: format!("{:016x}", sim.state_hash()),
            map_width,
            map_height,
            house: self.observe_house(),
            units,
            contacts,
            factories: self.observe_factories(),
            trace_results: self.trace_results(),
        }
    }

    pub(super) fn observe_factories(&self) -> Vec<Factory> {
        let sim = self.sim();
        let names = sim.interner();
        let registry = sim.production().factories();
        FACTORY_CATEGORIES
            .into_iter()
            .filter_map(|category| {
                let view = registry.view(self.house, category)?;
                let object = view.object?;
                Some(Factory {
                    category,
                    type_name: names.resolve(object.type_id).to_owned(),
                    progress: view.progress,
                    state: view.cameo_state(),
                    ready_product_id: if !self.runtime.resources.rules.general.per_factory_queues
                        && matches!(category, ProductionCategory::Building | ProductionCategory::Defense)
                    {
                        view.complete_object().and_then(|product| product.entity_id)
                            .filter(|&id| id != 0 && sim.entities().get_with_hot(id)
                                .is_some_and(|(entity, hot)| entity.owner() == self.house
                                    && entity.type_ref() == object.type_id
                                    && entity.category() == crate::map::entities::EntityCategory::Structure
                                    && hot.is_alive() && hot.status().in_limbo()))
                            .map(|id| id.to_string())
                    } else { None },
                    queue: view
                        .queue
                        .iter()
                        .map(|entry| names.resolve(entry.type_id).to_owned())
                        .collect(),
                })
            })
            .collect()
    }
}

#[cfg(all(test, tests_play_cli))]
mod trace_ticket_budget_tests {
    use super::*;
    use crate::sim::mission::MissionCom;

    #[test]
    fn exhausted_trace_ticket_refuses_before_admission_without_reuse() {
        let mut sim = Simulation::new();
        let house = sim.interner_mut_for_test().intern("Player");
        let mut session = Session::from_runtime(SimRuntime::from_simulation(sim), house, None);
        let exhausted = MissionCom::MAX_DEPLOY_TRACE_TICKET + 1;
        session.next_trace_ticket = exhausted;
        let before = session.sim().state_hash();
        let pending = session.sim().pending_local_command_count();
        for _ in 0..2 {
            match session.handle(Request::TracedDeploy { unit: 1 }) {
                Event::Error { message, fatal: false } => {
                    assert_eq!(message, "native trace ticket exhausted");
                }
                other => panic!("exhausted ticket must refuse before admission: {other:?}"),
            }
            assert_eq!(session.next_trace_ticket, exhausted);
            assert!(session.trace_pending.is_empty());
            assert!(session.trace_results.is_empty());
            assert_eq!(session.sim().pending_local_command_count(), pending);
            assert_eq!(session.sim().state_hash(), before);
        }
        // Ordinary Deploy still uses the ordinary admission path, not the
        // trace counter; this empty fixture refuses only for its own reasons.
        match session.handle(Request::Order { order: Order::Deploy { unit: 1 } }) {
            Event::Error { message, fatal: false } => {
                assert_ne!(message, "native trace ticket exhausted");
            }
            other => panic!("absent actor must be refused: {other:?}"),
        }
    }
}
