//! Retained, app-owned projection for the in-game sidebar.
//!
//! Presentation consumers only read `current_view`. Membership, order and
//! layout change at the explicit simulation, input, resize, and
//! match-replacement transitions that rebuild the projection. Each object
//! cameo's drawn state comes from one write,
//! [`SidebarProjectionState::apply_cameo_draw_state`], on every rebuild and
//! every frame: original `StripClass::Draw` asks each entry's availability and
//! reads its Factory link while drawing, so that state follows the simulation
//! between rebuilds.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::production::{
    BuildOption, BuildTypeId, FactoryView, ProductionCategory, ProductionFactoryVisit,
    QueueItemView, ReadyBuildingView,
};
use crate::sim::superweapon::SuperWeaponView;
use crate::sim::world::{LifecycleOutput, Simulation};
use crate::ui::sidebar::cameo_order::{
    Cameo, CameoId, CameoKey, CameoRequestState, CameoStrips, pending_production_affordability,
    pending_production_prediction_rate, pending_production_smoothed_stage, strip_rejects_entry,
};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{ArmedSidebarEntry, SidebarChromeLayoutSpec, SidebarTab, SidebarView};

/// Visit retained identities in native strip order without constructing the
/// four owned vectors used by save serialization.
fn retained_cameo_ids(strips: &CameoStrips) -> impl Iterator<Item = CameoId> + '_ {
    SidebarTab::all()
        .into_iter()
        .flat_map(move |tab| strips.items(tab))
        .map(|entry| entry.id)
}

/// One changed `CreditsClass::AI` step: the `animating(+0xA)` latch plus the
/// `counting_up(+0x9)` direction that `CreditsClass::Draw @ 0x004A2370` reads
/// to pick `CreditTicks[0]` (up) or `[1]` (down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreditTick {
    pub(crate) counting_up: bool,
}

/// The sidebar's model: what the simulation reads of it and what a save
/// keeps (the strips' native order and requests, their Factory links, the
/// prediction gates, the ready buildings, the credits counter). It is kept
/// for the local player whether or not a sidebar is drawn: the view
/// ([`SidebarProjectionState`]) and its drawing only read it, so hiding,
/// replacing or failing to draw the sidebar never changes it. The production
/// queue's PLACE publication follows its strips
/// ([`SidebarModel::production_factory_visits`]).
#[derive(Debug, Default)]
pub struct SidebarModel {
    displayed_credits: HashMap<String, i32>,
    /// Retained native strip order, keyed to the local house. `None` is the
    /// scenario-init window (`[0xA8E7AC] != 0`), where insertions are silent.
    cameos: Option<(InternedId, CameoStrips)>,
    /// The layout's cameo columns, which every strip counts its rows in.
    cameo_columns: crate::ui::sidebar::cameo_order::StripColumns,
    /// `PerFactoryQueues=yes`: per queue category, the selected factories
    /// (sorted) whose products alone the cameos draw; a category without
    /// any draws every factory's (`set_factory_scope`).
    factory_scope: Vec<(ProductionCategory, Vec<u64>)>,
    /// A saved strip replacement must bind its buttons before its first
    /// refreshed view. Cleared by that reconciliation or a fresh seed/reset.
    pending_tab_initialization: bool,
    /// Pending local House4F92E2 handoff. Rendering refreshes comparison and
    /// drawing inputs every frame, but does not manufacture a House +1FC pass.
    pending_cameo_recheck: Option<InternedId>,
    /// Ordered AddCameo attempts captured by the House pass, rather than
    /// recomputed from later-frame readiness or retention. Cleared on the
    /// membership pass, seed/reset and save restoration.
    pending_cameo_additions: Vec<BuildTypeId>,
    /// Foreign Factory references belonging to retained strip entries. The
    /// simulation registry owns Factory lifetime/state; only original local
    /// Begin/House abandonment facts and validated save restoration write these
    /// foreign handles.
    factory_links: HashMap<BuildTypeId, CameoFactoryLink>,
    /// Emitted Factory links whose strip entry the House pass had not inserted
    /// yet, installed by [`SidebarModel::apply_pending_factory_links`].
    ///
    /// `FactoryClass::StartProduction` publishes
    /// [`LifecycleOutput::ProductionFactoryLinked`] in the frame its command
    /// executes, while the pass that inserts the cameo (`AddCameo`, from the
    /// same frame's House outputs) reaches the projection one pass later. A
    /// player's press can only land on a drawn button, so
    /// `SidebarClass::LinkFactory6A6140` always finds its entry; an agent's
    /// order is one pass early. The emitted association waits here — it is
    /// never a retry of a refused link and never inferred from a queue head.
    pending_factory_links: Vec<(BuildTypeId, CameoFactoryLink)>,
    /// House5005B0/500700/5007A0 gate repeated local prediction, independently
    /// of each entry's retained request. Begin clears this before FindFactory,
    /// including refusal. These are presentation gates, never Factory state.
    prediction_categories: HashSet<ProductionCategory>,
    /// Auto play's build options the House pass has not drawn yet.
    ///
    /// An agent answers a type, not a button: the pass that inserts the cameo
    /// (`AddCameo`) runs in the frame its order executes, one projection pass
    /// after the order. The option waits here until that pass has run, and is
    /// then answered through the press path, so an agent's build draws the
    /// same clock as a player's.
    auto_play_orders: Vec<(InternedId, BuildTypeId)>,
    /// Local734250/734270 history, read by7342A0/B0 for tab commands.
    /// These references are independent of Factory completion and the one
    /// current/saved placement transaction. They are not serialized.
    ready_buildings: [Option<u64>; 2],
    /// Phobos `ScenarioExt::SWSidebar_Enable` off: the superweapon column is
    /// collapsed (it starts expanded). Saved and restored with the strips,
    /// in the local presentation envelope rather than the simulation hash.
    sw_sidebar_collapsed: bool,
}

/// The sidebar's view, rebuilt from its [`SidebarModel`] and each frame's
/// inputs, and the model it is built from.
#[derive(Debug, Default)]
pub struct SidebarProjectionState {
    pub model: SidebarModel,
    current_view: Option<SidebarView>,
    /// Counts changes of `current_view`, so a standing picture can tell its
    /// sidebar is unchanged without keeping a copy (`redraw_gate`).
    view_revision: u64,
    /// Changes when a projected control moves, appears or changes which
    /// pointer events it accepts.
    placement_revision: u64,
    /// The minimap gets its aperture from the layout spec. The command bar
    /// gets its button sizes from the side's art.
    placement_surface: Option<(crate::ui::sidebar::Rect, crate::ui::sidebar::SidebarTheme)>,
    /// The cameo candidates of one frame's inputs, for the owner and the
    /// right strip's superweapons they were derived with.
    kept_cameos: Option<KeptCameos>,
    /// What `current_view` was built from, while it stands for those inputs.
    view_basis: Option<ViewBasis>,
}

/// What a refresh builds the view from besides the projection's own strips
/// and Factory links: the layout, the gadgets, the credits shown and the
/// [`SidebarSimInputs`] of one world revision. The cameo atlas is installed
/// with a new world and its rules (`loading::transitions`), so it never
/// changes under one [`SidebarSimInputs`].
#[derive(Debug)]
pub(crate) struct SidebarViewInputs {
    pub(crate) spec: SidebarChromeLayoutSpec,
    /// The frame the sidebar lays out on.
    pub(crate) frame: crate::ui::sidebar::SidebarFrame,
    pub(crate) tab: SidebarTab,
    pub(crate) credits: i32,
    /// Compared by identity: each frame (`presentation::frame`) derives its
    /// own.
    pub(crate) sim: Arc<SidebarSimInputs>,
    /// Tab, Repair, Sell, scroll down, scroll up and the two top buttons.
    pub(crate) button_sizes: [Option<[f32; 2]>; 7],
    pub(crate) armed: Option<ArmedSidebarEntry>,
    /// The right strip's superweapons.
    pub(crate) supers: Vec<SuperWeaponView>,
    pub(crate) gadgets: SidebarGadgetState,
    /// The grids of build pictures the side's layout adds, each with the
    /// row it is scrolled to.
    pub(crate) grids: Vec<crate::ui::sidebar::AddedGrid>,
    /// `PerFactoryQueues=yes`: the selected factories (sorted), whose
    /// products and waiting orders alone the cameos count; empty for all
    /// (`presentation::per_factory_bar::selected_factories`).
    pub(crate) factory_scope: Vec<u64>,
}

impl PartialEq for SidebarViewInputs {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sim, &other.sim)
            && self.spec == other.spec
            && self.frame == other.frame
            && self.tab == other.tab
            && self.credits == other.credits
            && self.button_sizes == other.button_sizes
            && self.armed == other.armed
            && self.supers == other.supers
            && self.gadgets == other.gadgets
            && self.grids == other.grids
            && self.factory_scope == other.factory_scope
    }
}

/// The inputs of a built view, with the strips and Factory links it was
/// built and drawn from.
#[derive(Debug)]
struct ViewBasis {
    inputs: SidebarViewInputs,
    cameos: Option<(InternedId, CameoStrips)>,
    factory_links: HashMap<BuildTypeId, CameoFactoryLink>,
}

/// What one projection refresh reads from the simulation for the local owner,
/// captured with each frame (`presentation::frame`), which a pass that only
/// republishes the view reuses. The build options are those of the object
/// types the sidebar asks ([`SidebarTypes`]), not of every rules type.
#[derive(Debug, PartialEq)]
pub(crate) struct SidebarSimInputs {
    pub(crate) build_options: Vec<BuildOption>,
    pub(crate) queue_items: Vec<QueueItemView>,
    pub(crate) ready_buildings: Vec<ReadyBuildingView>,
    pub(crate) credits: i32,
    pub(crate) power_produced: i32,
    pub(crate) power_drained: i32,
    pub(crate) sw_views: Vec<SuperWeaponView>,
    /// Independent per-building factory slots for `[General] PerFactoryQueues=yes`,
    /// captured from the live simulation before any background tick lends it so
    /// the bottom production bar and the sidebar's busy checks never read an entity-less
    /// presentation copy.
    pub(crate) factory_slots: Vec<crate::sim::production::PlayerFactorySlotView>,
    /// Sorted local factory building IDs currently able to take each sidebar
    /// or waiting-demand type under `[General] PerFactoryQueues=yes`, captured
    /// from the live world so the bottom bar's hover marker and `NEXT FREE`
    /// badge never touch detached entities or trigger state.
    pub(crate) factories_able_to_take: std::collections::HashMap<BuildTypeId, Vec<u64>>,
    /// The observer strip's Houses while the local player is an observer
    /// ([`crate::app::presentation::observer_strip::observer_houses`]).
    pub(crate) observers: Option<Vec<crate::app::presentation::observer_strip::ObserverHouse>>,
}

impl SidebarSimInputs {
    pub(crate) fn derive(
        sim: &Simulation,
        rules: &RuleSet,
        owner: &str,
        types: &SidebarTypes,
    ) -> Self {
        use crate::sim::production;
        let (power_produced, power_drained) =
            production::power_balance_for_owner(sim, rules, owner);
        let (factory_slots, factories_able_to_take) = if rules.general.per_factory_queues {
            let slots = production::player_factory_slots_for_owner(sim, rules, owner);
            let mut able = std::collections::HashMap::new();
            if !slots.is_empty() {
                let owner_id = sim.interner().get(owner);
                for type_id in types.iter().chain(
                    sim.production()
                        .demands()
                        .iter()
                        .filter(|demand| Some(demand.owner()) == owner_id)
                        .map(|demand| demand.category().build_type(demand.type_id())),
                ) {
                    able.entry(type_id).or_insert_with(|| {
                        production::factories_able_to_take(sim, rules, owner, type_id)
                    });
                }
                able.retain(|_, factories| !factories.is_empty());
            }
            (slots, able)
        } else {
            (Vec::new(), std::collections::HashMap::new())
        };
        Self {
            build_options: production::build_options_for_types(sim, rules, owner, types.iter()),
            queue_items: production::queue_view_for_owner(sim, rules, owner),
            ready_buildings: production::ready_buildings_for_owner(
                sim.interner(),
                sim.production(),
                rules,
                owner,
            ),
            credits: crate::app::presentation::sidebar_render::counter_credits(sim, owner),
            power_produced,
            power_drained,
            sw_views: crate::sim::superweapon::superweapon_views_for_owner(
                sim,
                rules,
                &sim.interner().get(owner).unwrap_or_default(),
            ),
            factory_slots,
            factories_able_to_take,
            observers: sim.interner().get(owner).and_then(|owner| {
                crate::app::presentation::observer_strip::observer_houses(sim, owner)
            }),
        }
    }
}

/// The object types whose build options and drawn states a frame captures
/// for the sidebar, sorted: the cameos the strips hold and those about to be
/// added ([`SidebarProjectionState::asked_types`]). The original asks no
/// other: `StripClass::Recalculate @ 0x006AA600` and `StripClass::Draw @
/// 0x006A9540` walk the strip's entries, and AddCameo asks its candidate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SidebarTypes(Arc<[BuildTypeId]>);

impl SidebarTypes {
    pub(crate) fn of(types: impl IntoIterator<Item = BuildTypeId>) -> Self {
        let mut types: Vec<_> = types.into_iter().collect();
        types.sort_unstable();
        types.dedup();
        Self(types.into())
    }

    /// Every type a rules list builds, for a test frame that has no sidebar
    /// to ask for its own.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn every_rules_type(sim: &Simulation, rules: &RuleSet) -> Self {
        use crate::rules::object_type::ObjectCategory::*;
        Self::of(
            [Building, Infantry, Vehicle, Aircraft]
                .into_iter()
                .flat_map(|category| {
                    rules
                        .type_array_ids(category)
                        .iter()
                        .filter_map(move |name| {
                            Some(BuildTypeId::new(sim.interner().get(name)?, category))
                        })
                }),
        )
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = BuildTypeId> + '_ {
        self.0.iter().copied()
    }

    /// Whether every type of `other` is one of these.
    pub(crate) fn covers(&self, other: &Self) -> bool {
        other.0.iter().all(|id| self.0.binary_search(id).is_ok())
    }

    /// These types and `other`'s.
    pub(crate) fn union(&self, other: &Self) -> Self {
        Self::of(self.iter().chain(other.iter()))
    }
}

/// [`SidebarProjectionState::cameo_candidates`] kept for the frame inputs,
/// owner and superweapons they were derived from. Holding the inputs keeps
/// their identity from passing to a later frame's.
#[derive(Debug)]
struct KeptCameos {
    inputs: Arc<SidebarSimInputs>,
    owner: InternedId,
    supers: Vec<SuperWeaponView>,
    cameos: Arc<Vec<Cameo>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CameoFactoryLink {
    owner: InternedId,
    category: ProductionCategory,
    construction_order: u64,
}

/// The sidebar owner prepares a complete replacement before the load
/// transaction commits. Keep its validated state opaque to persistence.
pub struct PreparedSidebarOrder {
    owner: InternedId,
    strips: CameoStrips,
    factory_links: HashMap<BuildTypeId, CameoFactoryLink>,
    prediction_categories: HashSet<ProductionCategory>,
    active_tab: SidebarTab,
    pub sw_sidebar_expanded: bool,
}

/// The tab a loaded game opens on: Mouse Load 5BDF70 restores the saved
/// ActiveTab (+0x539C), and Load_Game_From_File's Sidebar Init 6A5310 shows it
/// again through ToggleSidebar 6A7D70; nothing after the load resets it. A
/// save without strips opens Init_Clear 6A5030's first tab.
pub fn loaded_active_tab(order: Option<&PreparedSidebarOrder>) -> SidebarTab {
    order.map_or_else(SidebarTab::default_active_tab, |order| order.active_tab)
}

#[cfg(feature = "phobos")]
impl PreparedSidebarOrder {
    /// Phobos `ScenarioExt::SWSidebar_Enable` carried with the local envelope.
    pub(crate) fn sw_sidebar_expanded(&self) -> bool {
        self.sw_sidebar_expanded
    }
}

/// The cameo a command writes, if it writes one.
///
/// This is the whole presentation contract in one place: a command whose
/// visible half a player would see maps to the same click the player's hand
/// would have written. Every other command shows nothing, and that is a
/// decision rather than an oversight — a move order does not touch the strip.
/// Adding a command with a visible half and no case here is the bug this
/// function makes hard to write quietly: the list is short enough to read
/// against the command enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameoMirror {
    /// PRODUCE (event 14): the type starts, queues or resumes.
    Produce(InternedId),
}

/// The cameo a command writes, or `None` when it writes nothing.
pub(crate) fn cameo_mirror(command: &crate::sim::command::Command) -> Option<CameoMirror> {
    use crate::sim::command::Command;
    match command {
        Command::QueueProduction { type_id } => Some(CameoMirror::Produce(*type_id)),
        _ => None,
    }
}

impl SidebarProjectionState {
    /// [`cameo_candidates`] of `inputs` and the right strip's `supers`, kept
    /// while the frame `inputs` came from and the owner hold.
    pub(crate) fn cameo_candidates(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        csf: Option<&crate::assets::csf_file::CsfFile>,
        owner: InternedId,
        inputs: &Arc<SidebarSimInputs>,
        supers: &[SuperWeaponView],
        reuse: bool,
    ) -> Arc<Vec<Cameo>> {
        let derive = || cameo_candidates(sim, rules, csf, owner, &inputs.build_options, supers);
        if reuse
            && let Some(kept) = &self.kept_cameos
            && Arc::ptr_eq(&kept.inputs, inputs)
            && kept.owner == owner
            && kept.supers.as_slice() == supers
        {
            if crate::sim::live_read_check_enabled() {
                assert_eq!(
                    *kept.cameos,
                    derive(),
                    "sidebar cameos changed within world revision {}",
                    sim.revision()
                );
            }
            return Arc::clone(&kept.cameos);
        }
        let cameos = Arc::new(derive());
        self.kept_cameos = Some(KeptCameos {
            inputs: Arc::clone(inputs),
            owner,
            supers: supers.to_vec(),
            cameos: Arc::clone(&cameos),
        });
        cameos
    }

    /// Read the retained view without changing credit cadence, targeting, or
    /// scroll state.
    pub fn view(&self) -> Option<&SidebarView> {
        self.current_view.as_ref()
    }

    /// Changes whenever the retained view does.
    pub fn view_revision(&self) -> u64 {
        self.view_revision
    }

    pub(crate) fn placement_revision(&self) -> u64 {
        self.placement_revision
    }

    /// The retained view while it is still the one at `revision`, so a reader
    /// that noted the revision can find that view again without a copy.
    pub(crate) fn view_at(&self, revision: u64) -> Option<&SidebarView> {
        self.view().filter(|_| self.view_revision == revision)
    }

    /// Whether the retained view was built from `inputs` and the strips and
    /// Factory links as they stand now, so that building it again would give
    /// an equal view. The per-pass gadget refresh then keeps it.
    pub(crate) fn view_holds_for(&self, inputs: &SidebarViewInputs) -> bool {
        self.view_basis.as_ref().is_some_and(|basis| {
            basis.inputs == *inputs
                && basis.cameos == self.model.cameos
                && basis.factory_links == self.model.factory_links
        })
    }

    /// Retain a view just built from `inputs` and the current strips and
    /// Factory links.
    pub(crate) fn replace_built_view(&mut self, view: SidebarView, inputs: SidebarViewInputs) {
        let surface = (view.layout.minimap_rect(&inputs.spec), inputs.spec.theme);
        if self.placement_surface != Some(surface) {
            self.placement_surface = Some(surface);
            self.placement_revision = self.placement_revision.wrapping_add(1);
        }
        self.replace_view(Some(view));
        self.view_basis = Some(ViewBasis {
            inputs,
            cameos: self.model.cameos.clone(),
            factory_links: self.model.factory_links.clone(),
        });
    }

    /// Retain `view`, or none. The model stands as it is: a view never
    /// changes it.
    pub(crate) fn replace_view(&mut self, view: Option<SidebarView>) {
        self.view_basis = None;
        if self.current_view != view {
            self.view_revision = self.view_revision.wrapping_add(1);
            if self
                .current_view
                .as_ref()
                .zip(view.as_ref())
                .is_none_or(|(old, new)| !same_hit_regions(old, new))
            {
                self.placement_revision = self.placement_revision.wrapping_add(1);
            }
        }
        if view.is_none() {
            self.model.clear_ready_building(None);
            self.model.cameos = None;
            self.model.pending_tab_initialization = false;
            self.model.pending_cameo_recheck = None;
            self.model.pending_cameo_additions.clear();
            self.model.factory_links.clear();
            self.model.pending_factory_links.clear();
            self.model.prediction_categories.clear();
            self.model.auto_play_orders.clear();
        }
        self.current_view = view;
    }

    /// The per-frame write: [`Self::apply_cameo_draw_state`] on the retained
    /// view, without recomputing membership.
    pub(crate) fn refresh_cameo_draw_state(
        &mut self,
        sim: &crate::sim::world::Simulation,
        frame: &crate::app::presentation::frame::PresentationFrame,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        armed_building: Option<InternedId>,
    ) {
        let Some(mut view) = self.current_view.take() else {
            return;
        };
        self.view_basis = None;
        self.model
            .apply_cameo_draw_state(&mut view, sim, frame, rules, owner, armed_building);
        self.current_view = Some(view);
        // Committed frames only; the world revision moves with them anyway.
        self.view_revision = self.view_revision.wrapping_add(1);
    }

    /// No local player's sidebar at all (no owner, world or frame to show):
    /// no view, and the model starts over as at a scenario's first
    /// projection.
    pub(crate) fn clear(&mut self) {
        self.replace_view(None);
        self.model.reset_cameo_seed();
    }
}

/// The part of the sidebar view used by `app::input::chrome_input::places`.
/// A cameo keeps its hit region even when its drawn availability changes.
fn same_hit_regions(a: &SidebarView, b: &SidebarView) -> bool {
    let scroll = |button: &crate::ui::sidebar::SidebarScrollButton| (button.rect, button.disabled);
    let tab = |button: &crate::ui::sidebar::SidebarTabButton| (button.rect, button.disabled);
    let cameo = |item: &crate::ui::sidebar::SidebarItem| item.rect;
    a.repair_button.rect == b.repair_button.rect
        && a.sell_button.rect == b.sell_button.rect
        && scroll(&a.scroll_up_button) == scroll(&b.scroll_up_button)
        && scroll(&a.scroll_down_button) == scroll(&b.scroll_down_button)
        && a.top_buttons
            .iter()
            .map(scroll)
            .eq(b.top_buttons.iter().map(scroll))
        && a.tabs.iter().map(tab).eq(b.tabs.iter().map(tab))
        && a.items.iter().map(cameo).eq(b.items.iter().map(cameo))
}

impl SidebarModel {
    /// Forget the strip entry list: the next reconciliation is a scenario's
    /// first projection again (`[0xA8E7AC] != 0`, silent). Called wherever a
    /// new scenario is installed, so a
    /// different pre-placed base never reads as freshly inserted cameos.
    pub fn reset_cameo_seed(&mut self) {
        self.clear_ready_building(None);
        self.cameos = None;
        self.pending_tab_initialization = false;
        self.pending_cameo_recheck = None;
        self.pending_cameo_additions.clear();
        self.factory_links.clear();
        self.pending_factory_links.clear();
        self.prediction_categories.clear();
        self.auto_play_orders.clear();
    }

    /// AddCameo 6A6406 speaks NewConstructionOptions for an accepted
    /// non-Super insertion outside initialization. The retained strip itself
    /// owns membership; there is no second set diff beside it.
    ///
    /// The same pass owns the two native tab transitions (an entry arriving
    /// into an empty sidebar, and a strip that just emptied); the caller
    /// applies them, so the tab buttons and the active tab are never
    /// re-derived from the current strip contents. `ares`: whether Ares plays
    /// in the game (`RuleSet::ares`).
    pub fn reconcile_cameos(
        &mut self,
        owner: InternedId,
        current: &[Cameo],
        visible_rows: usize,
        seed_additions: &[BuildTypeId],
        ares: bool,
    ) -> crate::ui::sidebar::cameo_order::CameoReconcile {
        let initialized = self
            .cameos
            .as_ref()
            .is_some_and(|(previous, _)| *previous == owner);
        if !initialized {
            // A Factory event may arrive before the very first strip pass.
            // Keep only incoming-owner associations, never an old house's.
            self.pending_factory_links.retain(|(_, link)| link.owner == owner);
            self.auto_play_orders.retain(|(house, _)| *house == owner);
            self.clear_ready_building(None);
            if self.cameos.is_some() {
                self.factory_links.clear();
                self.prediction_categories.clear();
            }
            self.cameos = Some((owner, CameoStrips::default()));
        }
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_columns(self.cameo_columns);
        }
        let recalculate_builds = !initialized || self.pending_cameo_recheck == Some(owner);
        self.pending_cameo_recheck = None;
        let additions = if initialized {
            &self.pending_cameo_additions
        } else {
            seed_additions
        };
        let mut reconciled = self
            .cameos
            .as_mut()
            .expect("cameos initialized")
            .1
            .reconcile(current, visible_rows, recalculate_builds, additions, ares);
        self.pending_cameo_additions.clear();
        if !initialized || self.pending_tab_initialization {
            reconciled = reconciled.with_initialized_tabs(self.cameo_strips());
            self.pending_tab_initialization = false;
        }
        if initialized {
            reconciled
        } else {
            reconciled.without_build_insertion()
        }
    }

    pub fn needs_cameo_seed(&self, owner: InternedId) -> bool {
        !self
            .cameos
            .as_ref()
            .is_some_and(|(previous, _)| *previous == owner)
    }

    /// The object types the next membership pass and draw read
    /// ([`SidebarTypes`]): every object cameo the strips hold, the AddCameo
    /// attempts waiting for the pass, and a new scenario's `seed`.
    pub fn asked_types(&self, seed: &[BuildTypeId]) -> SidebarTypes {
        let held = self.cameos.iter().flat_map(|(_, strips)| {
            crate::ui::sidebar::SidebarTab::all()
                .into_iter()
                .flat_map(|tab| strips.items(tab))
                .filter_map(|entry| match entry.id {
                    CameoId::Object(type_id) => Some(type_id),
                    CameoId::SuperWeapon(_) => None,
                })
        });
        SidebarTypes::of(
            held.chain(self.pending_cameo_additions.iter().copied())
                .chain(seed.iter().copied()),
        )
    }

    /// The local House4F92E2 handoff is waiting for the projection's strip
    /// pass. Rendering consumes it in the frame that produced it, rather than
    /// leaving membership behind until an unrelated input rebuilds.
    pub fn cameo_recheck_pending(&self) -> bool {
        self.pending_cameo_recheck.is_some()
    }

    /// A deferred AutoPlay press needs one strip pass even without input.
    /// Factory links alone await the native membership recheck; they must not
    /// force a full strip scan on every idle frame for an unavailable cameo.
    pub fn auto_play_orders_pending(&self) -> bool {
        !self.auto_play_orders.is_empty()
    }

    /// Consume presentation writes in native strip order after retention.
    pub(crate) fn reconcile_frame_factory_requests(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
    ) {
        self.apply_pending_factory_links(sim, owner);
        self.reconcile_factory_links(sim, owner);
        self.apply_auto_play_orders(sim, rules, owner);
        self.advance_cameo_requests(sim, owner);
    }

    /// Mouse Save 5BE6D0 writes the display object, including each strip's
    /// identities and order. Sort keys remain derived from rules/House/CSF.
    pub fn saved_order(&self) -> Option<crate::sim::snapshot::SavedSidebarOrder> {
        self.cameos.as_ref().map(|(owner, strips)| {
            let identities = strips.saved_identities();
            let (deadlines, redraw_until) = strips.saved_flash();
            let mut prediction_categories: Vec<_> =
                self.prediction_categories.iter().copied().collect();
            prediction_categories.sort_unstable();
            let factory_links = std::array::from_fn(|index| {
                identities[index]
                    .iter()
                    .map(|id| match *id {
                        CameoId::Object(type_id) => {
                            self.factory_links
                                .get(&type_id)
                                .map(|link| ProductionFactoryVisit {
                                    type_id: type_id.id,
                                    category: link.category,
                                    construction_order: link.construction_order,
                                })
                        }
                        CameoId::SuperWeapon(_) => None,
                    })
                    .collect()
            });
            crate::sim::snapshot::SavedSidebarOrder::new(
                *owner,
                identities.map(|strip| strip.into_iter().map(Into::into).collect()),
            )
            .with_flash(deadlines, redraw_until)
            .with_requests(strips.saved_requests())
            .with_factory_links(factory_links)
            .with_prediction_categories(prediction_categories)
            .with_sw_sidebar_expanded(self.sw_sidebar_expanded())
        })
    }

    /// Whether Phobos' superweapon column is expanded
    /// (`ScenarioExt::SWSidebar_Enable`).
    pub(crate) fn sw_sidebar_expanded(&self) -> bool {
        !self.sw_sidebar_collapsed
    }

    /// `ToggleSWButtonClass::SwitchSidebar`: collapse or expand the column.
    pub(crate) fn toggle_sw_sidebar(&mut self) {
        self.sw_sidebar_collapsed = !self.sw_sidebar_collapsed;
    }

    /// A new scenario's column starts expanded.
    pub(crate) fn reset_sw_sidebar(&mut self) {
        self.sw_sidebar_collapsed = false;
    }

    pub fn restore_order(&mut self, saved: Option<PreparedSidebarOrder>) {
        // Post_Load_Game6851D9 clears both references. Saved Factory.changed
        // and links remain intact; only a new admitted publication re-arms.
        self.clear_ready_building(None);
        self.pending_tab_initialization = saved.is_some();
        match saved {
            Some(saved) => {
                self.cameos = Some((saved.owner, saved.strips));
                self.factory_links = saved.factory_links;
                self.prediction_categories = saved.prediction_categories;
                // `ScenarioExt::SWSidebar_Enable` survives the load like the
                // strips.
                self.sw_sidebar_collapsed = !saved.sw_sidebar_expanded;
            }
            None => {
                self.cameos = None;
                self.factory_links.clear();
                self.prediction_categories.clear();
            }
        }
        self.pending_cameo_recheck = None;
        self.pending_cameo_additions.clear();
        self.pending_factory_links.clear();
        self.auto_play_orders.clear();
    }

    /// House4F92E2 schedules the retained membership pass. Sidebar6A6140
    /// links the reached cameo; admitted HouseAbandon's
    /// Strip6ABBDF unlinks every entry to that Factory before successor Begin.
    /// Product expiry/rearm alone retain old associations. Both Select and
    /// Draw consume these same private handles in lifecycle emission order.
    /// Return the House building-cursor prefix once: before settlement when
    /// Strip has no matching link, or after linked product expiry/unlink.
    /// Source: tools/sidebar_oracle/cameo_order.md, executed abandon orders.
    /// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
    pub fn apply_lifecycle_output(
        &mut self,
        output: &LifecycleOutput,
        local_house: Option<InternedId>,
        ares: bool,
    ) -> Option<LifecycleOutput> {
        match *output {
            LifecycleOutput::ProductionBeginAttempted {
                owner,
                category,
                naval,
            } if local_house == Some(owner) => {
                self.set_prediction_category(category, naval, false, ares);
                None
            }
            LifecycleOutput::SidebarConstructionOption { owner, type_id }
                if local_house == Some(owner) =>
            {
                self.pending_cameo_additions.push(type_id);
                None
            }
            LifecycleOutput::SidebarRecalculated { owner } if local_house == Some(owner) => {
                self.pending_cameo_recheck = Some(owner);
                None
            }
            LifecycleOutput::ProductionFactoryLinked {
                owner,
                type_id,
                category,
                construction_order,
            } if local_house == Some(owner) => {
                let type_id = category.build_type(type_id);
                let link = CameoFactoryLink {
                    owner,
                    category,
                    construction_order,
                };
                // SidebarClass::LinkFactory6A6140 searches the retained entry
                // (6A61C7..6A61E4); an absent cameo returns false without a write.
                let tab = crate::ui::sidebar::SidebarTab::for_category(category);
                if !self.cameos.as_ref().is_some_and(|(house, strips)| {
                    *house == owner
                        && strips
                            .items(tab)
                            .iter()
                            .any(|entry| entry.id == CameoId::Object(type_id))
                }) {
                    // A press that reaches the Factory before the strip holds
                    // its button: hold the emitted association for the pass
                    // that inserts the entry instead of dropping it.
                    self.pending_factory_links
                        .retain(|(pending, _)| *pending != type_id);
                    self.pending_factory_links.push((type_id, link));
                    return None;
                }
                self.factory_links.insert(type_id, link);
                None
            }
            LifecycleOutput::ProductionBuildingReady {
                owner,
                category,
                stable_id,
            } if local_house == Some(owner) => {
                // StripAI6A8E48 ->734250 uses the actual Building's
                // BuildCat: Combat5 is Defense; all other Buildings use0.
                let slot = match category {
                    ProductionCategory::Building => 0,
                    ProductionCategory::Defense => 1,
                    _ => return None,
                };
                self.ready_buildings[slot] = Some(stable_id);
                None
            }
            LifecycleOutput::ProductionFactoryAbandoning {
                owner,
                category,
                construction_order,
                ..
            }
            | LifecycleOutput::ProductionFactoryUnlinked {
                owner,
                category,
                construction_order,
            } if local_house == Some(owner) => {
                if let LifecycleOutput::ProductionFactoryAbandoning {
                    held_building: Some(stable_id),
                    ..
                } = *output
                {
                    // StripAbandon6ABBB6 clears the actual held Building
                    // before settlement, independently of cursor clearing.
                    self.clear_ready_building(Some(stable_id));
                }
                let target = CameoFactoryLink {
                    owner,
                    category,
                    construction_order,
                };
                let linked = self.factory_links.values().any(|link| *link == target);
                let clear_current =
                    if matches!(output, LifecycleOutput::ProductionFactoryUnlinked { .. }) {
                        if let Some((_, strips)) = self.cameos.as_mut() {
                            for (type_id, link) in &self.factory_links {
                                if *link == target {
                                    strips.clear_request(CameoId::Object(*type_id));
                                }
                            }
                        }
                        self.factory_links.retain(|_, link| *link != target);
                        linked
                    } else {
                        !linked
                    };
                (clear_current
                    && matches!(
                        category,
                        ProductionCategory::Building | ProductionCategory::Defense
                    ))
                .then_some(LifecycleOutput::BuildingProductionAbandoned { owner })
            }
            _ => None,
        }
    }

    /// Write every retained object cameo's drawn state into `view`
    /// ([`crate::ui::sidebar::draw_object_cameo`]) from the live simulation:
    /// its Factory link, request word, strip lock, stage/Ready/Hold and armed
    /// placement. Native `StripClass::Draw @ 0x006A9540` re-asks
    /// `FindFactory(1, 1, 1)`, `CanBuild(type, 0, 0)` and `CheckBuildLimit` and
    /// re-reads each entry's linked Factory for every entry it draws, so a
    /// rebuilt view and every later frame both take these fields from here; a
    /// restriction that appears or clears between two House rechecks reaches
    /// the very next frame. The view builder lays entries out only.
    pub fn apply_cameo_draw_state(
        &self,
        view: &mut SidebarView,
        sim: &crate::sim::world::Simulation,
        frame: &crate::app::presentation::frame::PresentationFrame,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        armed_building: Option<InternedId>,
    ) {
        let linked: Vec<BuildTypeId> = self
            .factory_links
            .keys()
            .copied()
            .filter(|&type_id| self.cameo_factory(sim, owner, type_id).is_some())
            .collect();
        // The retained strip owns request words, including local clicks that
        // have not reached a Factory yet. Use that same owner as input/save.
        let pending: Vec<_> = self
            .cameos
            .as_ref()
            .filter(|(house, _)| *house == owner)
            .into_iter()
            .flat_map(|(_, strips)| strips.requested_ids())
            .filter_map(|id| match id {
                CameoId::Object(type_id) => {
                    self.cameo_request(type_id).map(|state| (type_id, state))
                }
                CameoId::SuperWeapon(_) => None,
            })
            .collect();
        let statuses = self.factory_statuses(sim, rules, owner);
        // StripDraw6A95C8..6A95E9 scans the whole retained strip, including
        // offscreen entries. Draw6A978C gates only BuildingType cameos; the
        // other strips permit queueing. Derive the dispatched request from
        // its live Factory product, so expiry/cancellation releases the strip
        // even while an old cameo retains its foreign Factory link.
        // Executed controls: tools/sidebar_oracle/draw_availability.json.
        let mut busy = [false; 4];
        if rules.general.per_factory_queues {
            // In PerFactoryQueues mode, only strip-block a structure tab when
            // every Construction Yard of `owner` is busy in that category.
            // Prefer the frame's captured `factory_slots` because `sim` may be
            // an entity-less presentation copy while the sim worker is ticking.
            let fallback_slots;
            let slots: &[crate::sim::production::PlayerFactorySlotView] = if let Some(sidebar) =
                frame.scene.ui.sidebar()
            {
                sidebar.factory_slots.as_slice()
            } else {
                let owner_name = sim.interner().resolve(owner);
                fallback_slots =
                    crate::sim::production::player_factory_slots_for_owner(sim, rules, owner_name);
                &fallback_slots
            };
            for (tab_idx, cat) in [
                (0usize, ProductionCategory::Building),
                (1usize, ProductionCategory::Defense),
            ] {
                let mut total = 0usize;
                let mut idle = 0usize;
                for slot in slots.iter().filter(|s| s.queue_category == cat) {
                    total += 1;
                    if slot.active_type_id.is_none() {
                        idle += 1;
                    }
                }
                busy[tab_idx] = !rules.general.building_production_queue && total > 0 && idle == 0;
            }
        } else if let Some((house, strips)) = &self.cameos
            && *house == owner
        {
            for (tab, entries) in strips.saved_identities().iter().enumerate() {
                busy[tab] = entries.iter().any(|id| match id {
                    CameoId::Object(type_id) => {
                        pending.iter().any(|(id, _)| id == type_id)
                            || self
                                .cameo_factory(sim, owner, *type_id)
                                .is_some_and(|factory| factory.object.is_some())
                    }
                    _ => false,
                });
            }
        }
        // StripDraw6A99AC asks the retained Super every draw, even when no
        // Ready event or House recheck rebuilt the view. Drain AI changes its
        // stage/status without an ordinary Ready announcement.
        let supers = view
            .items
            .iter()
            .any(|item| item.is_superweapon)
            .then(|| crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner));
        let per_factory_linked = |type_id: BuildTypeId| -> bool {
            rules.general.per_factory_queues
                && statuses.iter().any(|status| status.type_id == type_id)
        };
        for item in &mut view.items {
            if item.is_superweapon {
                if let Some(sw) = supers.as_ref().and_then(|views| {
                    views.iter().find(|sw| {
                        item.super_weapon_section.as_deref().is_some_and(|section| {
                            sim.interner()
                                .resolve(sw.type_id)
                                .eq_ignore_ascii_case(section)
                        })
                    })
                }) {
                    item.enabled = sw.sidebar_enabled();
                    item.progress = sw.progress;
                    item.is_ready = sw.is_ready;
                    item.is_on_hold = !sw.is_online;
                    item.is_building_this_type = !sw.is_ready && sw.is_online && sw.progress > 0.0;
                    item.super_weapon_display = Some(sw.display);
                }
                continue;
            }
            let (Some(type_id), Some(object)) = (
                sim.interner().get(&item.type_id),
                rules.object_in_category(item.queue_category.object_category(), &item.type_id),
            ) else {
                continue;
            };
            let type_id = item.queue_category.build_type(type_id);
            let tab = crate::ui::sidebar::SidebarTab::for_category(
                crate::sim::production::category_for_object(object),
            );
            crate::ui::sidebar::draw_object_cameo(
                item,
                &crate::ui::sidebar::ObjectCameoDrawInputs {
                    linked: linked.contains(&type_id) || per_factory_linked(type_id),
                    request: pending
                        .iter()
                        .find_map(|(id, state)| (*id == type_id).then_some(*state)),
                    // `production::cameo_draw_state`, captured with the frame.
                    draw: frame.scene.ui.cameo_draw_state(type_id),
                    strip_blocks: object.category
                        == crate::rules::object_type::ObjectCategory::Building
                        && busy[tab.strip_index()],
                    status: statuses
                        .iter()
                        .find(|status| status.type_id == type_id)
                        .copied(),
                    armed: type_id.category == crate::rules::object_type::ObjectCategory::Building
                        && armed_building == Some(type_id.id),
                    primary_holds_type: if rules.general.per_factory_queues {
                        statuses.iter().any(|status| status.type_id == type_id)
                    } else {
                        sim.production()
                            .factories()
                            .view(
                                owner,
                                crate::sim::production::primary_factory_category(object),
                            )
                            .and_then(|factory| factory.object)
                            .is_some_and(|held| held.type_id == type_id.id)
                    },
                },
            );
        }
    }

    /// Validate foreign handles against the one Factory registry and retained
    /// membership. Product expiry alone leaves a Factory reference intact.
    /// SidebarClass::LinkFactory6A6140 alone admits an ordinary link; rebuilding
    /// a projection does not retry a failed Begin link or infer one from a head.
    pub fn reconcile_factory_links(
        &mut self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
    ) {
        let strips = &self.cameos.as_ref().expect("reconcile cameos before building the view").1;
        self.factory_links.retain(|type_id, link| {
            link.owner == owner
                && retained_cameo_ids(strips).any(|id| id == CameoId::Object(*type_id))
                && sim
                    .production()
                    .factories()
                    .view(owner, link.category)
                    .is_some_and(|factory| factory.construction_order() == link.construction_order)
        });
    }

    /// Write the Factory links that were published before their strip entry
    /// stood (see `pending_factory_links`), in the projection pass that has now
    /// inserted the entry — the pass where a press could have landed. Called
    /// after [`Self::reconcile_cameos`], next to
    /// [`Self::reconcile_factory_links`].
    ///
    /// An association still names one Factory instance: one whose Factory has
    /// since been replaced is dropped rather than pointed at the successor,
    /// exactly like the validated handles the registry owns.
    pub(crate) fn apply_pending_factory_links(
        &mut self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
    ) {
        if self.pending_factory_links.is_empty() {
            return;
        }
        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return;
        };
        if *local_owner != owner {
            return;
        }
        let mut waiting = Vec::new();
        for (type_id, link) in std::mem::take(&mut self.pending_factory_links) {
            if link.owner != owner {
                continue;
            }
            if !sim
                .production()
                .factories()
                .view(owner, link.category)
                .is_some_and(|factory| factory.construction_order() == link.construction_order)
            {
                continue;
            }
            let tab = crate::ui::sidebar::SidebarTab::for_category(link.category);
            if strips
                .items(tab)
                .iter()
                .any(|entry| entry.id == CameoId::Object(type_id))
            {
                self.factory_links.insert(type_id, link);
            } else {
                waiting.push((type_id, link));
            }
        }
        self.pending_factory_links = waiting;
    }

    /// Sidebar Action6A7780 visits all four strips in order; StripAI6A8B30
    /// then follows each retained entry's Factory link before HasChanged4C9C60.
    /// Keep repeated and old-cameo associations: the first actual visit consumes
    /// the Factory's local change flag, regardless of its current product type.
    pub fn production_factory_visits(
        &self,
        sim: &crate::sim::world::Simulation,
    ) -> Vec<ProductionFactoryVisit> {
        let Some((owner, strips)) = self.cameos.as_ref() else {
            return Vec::new();
        };
        if sim.session().current_house() != Some(*owner) {
            return Vec::new();
        }
        crate::ui::sidebar::SidebarTab::all()
            .into_iter()
            .flat_map(|tab| strips.items(tab))
            .filter_map(|entry| {
                let CameoId::Object(type_id) = entry.id else {
                    return None;
                };
                self.cameo_factory(sim, *owner, type_id)?;
                let link = self.factory_links.get(&type_id)?;
                Some(ProductionFactoryVisit {
                    type_id: type_id.id,
                    category: link.category,
                    construction_order: link.construction_order,
                })
            })
            .collect()
    }

    /// StripAI6A8F42 clears the reached mobile cameo's request even when
    /// OutList admission failed. This is the same retained owner as input/save.
    pub fn clear_production_request(&mut self, type_id: BuildTypeId) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.clear_request(CameoId::Object(type_id));
        }
    }

    /// Select6AAD50 reads the retained entry's link, not its queue-head type.
    /// Dead or replaced Factory handles cannot be dereferenced by input.
    pub fn cameo_factory<'a>(
        &self,
        sim: &'a crate::sim::world::Simulation,
        owner: InternedId,
        type_id: BuildTypeId,
    ) -> Option<FactoryView<'a>> {
        let link = self
            .factory_links
            .get(&type_id)
            .filter(|link| link.owner == owner)?;
        let factory = sim.production().factories().view(owner, link.category)?;
        (factory.construction_order() == link.construction_order).then_some(factory)
    }

    /// Building734270: NULL resets both references; a product clears the
    /// first matching slot. Factory state and the placement cursor stay owned
    /// by their respective owners.
    pub fn clear_ready_building(&mut self, building: Option<u64>) {
        let Some(building) = building else {
            self.ready_buildings = [None; 2];
            return;
        };
        if self.ready_buildings[0] == Some(building) {
            self.ready_buildings[0] = None;
        } else if self.ready_buildings[1] == Some(building) {
            self.ready_buildings[1] = None;
        }
    }

    /// Building7342A0/B0 returns the tab's published reference, not a poll of
    /// complete Factories. Resolve its foreign identity through the world.
    pub fn ready_building_for_tab(
        &self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
        tab: SidebarTab,
    ) -> Option<(InternedId, u64)> {
        if !self
            .cameos
            .as_ref()
            .is_some_and(|(local, _)| *local == owner)
        {
            return None;
        }
        let (slot, category) = match tab {
            SidebarTab::Building => (0, ProductionCategory::Building),
            SidebarTab::Defense => (1, ProductionCategory::Defense),
            _ => return None,
        };
        // VERA `PerFactoryQueues=yes`: several yards may hold ready
        // buildings of a kind, so a published one placed since gives way to
        // the next below. Stock play returns the published reference as is.
        let per_factory = sim
            .production()
            .factories()
            .player_building_factories(owner, category)
            .next()
            .is_some();
        if let Some(held) = self.ready_buildings[slot]
            && let Some((entity, status)) = sim.entities().get_with_status(held)
            && (!per_factory || status.in_limbo())
        {
            return Some((entity.type_ref(), held));
        }
        // In PerFactoryQueues mode, multiple Construction Yards may hold ready
        // structures in the same category; fall back to the next ready building
        // once the first one has been placed.
        for (_, factory) in sim
            .production()
            .factories()
            .player_building_factories(owner, category)
        {
            if let Some(obj) = factory.view().complete_object()
                && let Some(held) = obj.entity_id
                && let Some(entity) = sim.entities().get(held)
            {
                return Some((entity.type_ref(), held));
            }
        }
        None
    }

    /// StripAI6A8D07..6A8D7A polls every retained Building/Defense entry,
    /// including offscreen entries. A linked Factory must be complete and
    /// still hold a Building object; pending requests or orphan types do not
    /// flash a tab. Keep the same validated Factory handles input/draw use.
    pub fn ready_building_tabs(
        &self,
        sim: &crate::sim::world::Simulation,
        frame: &crate::app::presentation::frame::PresentationFrame,
        owner: InternedId,
    ) -> [bool; 2] {
        use crate::map::entities::EntityCategory;
        use crate::ui::sidebar::SidebarTab;

        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return [false; 2];
        };
        if *local_owner != owner {
            return [false; 2];
        }
        [SidebarTab::Building, SidebarTab::Defense].map(|tab| {
            let cat = match tab {
                SidebarTab::Defense => ProductionCategory::Defense,
                _ => ProductionCategory::Building,
            };
            let per_factory_ready = sim
                .production()
                .factories()
                .player_building_factories(owner, cat)
                .any(|(_, factory)| {
                    factory
                        .view()
                        .complete_object()
                        .and_then(|object| object.entity_id)
                        .and_then(|id| frame.object(id))
                        .is_some_and(|object| object.category() == EntityCategory::Structure)
                });
            per_factory_ready
                || strips.items(tab).iter().any(|entry| {
                    let CameoId::Object(type_id) = entry.id else {
                        return false;
                    };
                    self.cameo_factory(sim, owner, type_id)
                        .and_then(|factory| factory.complete_object())
                        .and_then(|object| object.entity_id)
                        .and_then(|id| frame.object(id))
                        .is_some_and(|object| object.category() == EntityCategory::Structure)
                })
        })
    }

    /// StripDraw6A9812/6A9822/6A985D/6A9E9C reads each entry's linked
    /// Factory and retained request for Ready, stage and Hold. Input resolves
    /// these same handles and request records. With Ares a finished building
    /// is Ready only while its own `FindFactory(1, 1)` finds a powered
    /// factory (StripClass_Draw_Power, Ares.dll `100251D0`, hook
    /// `0x006A9822`); otherwise it draws as still building.
    /// Sources: tools/sidebar_oracle/cameo_order.md (retained rearm) and
    /// pending_production.json (request/clock instructions and controls).
    /// `PerFactoryQueues=yes`: the per-category factory scope the cameos
    /// draw from, set each frame by the bottom bar.
    pub(crate) fn set_factory_scope(&mut self, scope: Vec<(ProductionCategory, Vec<u64>)>) {
        self.factory_scope = scope;
    }

    pub fn factory_statuses(
        &self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
    ) -> Vec<crate::ui::sidebar::CameoFactoryStatus> {
        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return Vec::new();
        };
        if *local_owner != owner {
            return Vec::new();
        }
        retained_cameo_ids(strips)
            .filter_map(|id| {
                let CameoId::Object(type_id) = id else {
                    return None;
                };
                let factory = if rules.general.per_factory_queues {
                    sim.interner()
                        .object_type_in_category(type_id.id, type_id.category, rules)
                        .and_then(|obj| {
                            let cat = crate::sim::production::category_for_object(obj);
                            let scope = self
                                .factory_scope
                                .iter()
                                .find(|(category, _)| *category == cat)
                                .map_or(&[][..], |(_, scope)| scope.as_slice());
                            let mut best: Option<(FactoryView<'_>, u16)> = None;
                            for (building, f) in sim
                                .production()
                                .factories()
                                .player_building_factories(owner, cat)
                            {
                                if !scope.is_empty() && scope.binary_search(&building).is_err() {
                                    continue;
                                }
                                let view = f.view();
                                if view.object.is_none_or(|o| o.type_id != type_id.id) {
                                    continue;
                                }
                                let rank = if view.complete_object().is_some() {
                                    10_000
                                } else if view.is_running() {
                                    5_000 + view.progress
                                } else {
                                    view.progress
                                };
                                if best.as_ref().is_none_or(|(_, r)| rank > *r) {
                                    best = Some((view, rank));
                                }
                            }
                            best.map(|(v, _)| v)
                        })
                } else {
                    self.cameo_factory(sim, owner, type_id)
                };
                let request = self.cameo_request(type_id);
                if factory.is_none() && request.is_none() {
                    return None;
                }
                let is_ready = factory
                    .as_ref()
                    .and_then(|factory| factory.complete_object())
                    .is_some_and(|object| {
                        let building = |id| {
                            sim.entities().get(id).is_some_and(|o| {
                                o.category() == crate::map::entities::EntityCategory::Structure
                            })
                        };
                        !rules.ares_form()
                            || object.entity_id.is_none_or(|id| {
                                !building(id)
                                    || sim.object_find_factory(rules, id, true, true).is_some()
                            })
                    });
                let predicted = self.cameo_strips().request_stage(id).unwrap_or(0);
                let progress = match factory.as_ref() {
                    Some(factory) if !is_ready && request == Some(CameoRequestState::Started) => {
                        pending_production_smoothed_stage(i32::from(factory.progress), predicted)
                    }
                    Some(factory) => i32::from(factory.progress),
                    None if request == Some(CameoRequestState::Started) => {
                        pending_production_smoothed_stage(0, predicted)
                    }
                    None => 0,
                };
                let running = factory.as_ref().is_some_and(|factory| factory.is_running());
                Some(crate::ui::sidebar::CameoFactoryStatus {
                    type_id,
                    progress: progress as u16,
                    is_ready,
                    is_building: !is_ready
                        && if factory.is_some() {
                            running
                        } else {
                            request == Some(CameoRequestState::Started)
                        },
                    is_on_hold: !is_ready
                        && (factory.is_some() && !running
                            || request == Some(CameoRequestState::Held)),
                })
            })
            .collect()
    }

    pub fn cameo_request(&self, type_id: BuildTypeId) -> Option<CameoRequestState> {
        self.cameos
            .as_ref()?
            .1
            .request_state(CameoId::Object(type_id))
    }

    /// Select6AB0C9/6AB573/6AB7E4..6AB94D write local strip requests after
    /// the ordinary command decision. No object, queue, payment or hold is
    /// created here: those remain with the queued event's Factory receiver.
    pub fn record_cameo_click(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        type_id: BuildTypeId,
        click: crate::app::input::sidebar_eva::CameoClick,
    ) {
        self.record_click(sim, rules, owner, type_id, click, true);
    }

    /// Auto play's PRODUCE, through the press above.
    ///
    /// The agent answers a build option, not a drawn button: the House pass that
    /// inserts the cameo (`AddCameo`) runs in the frame its order executes, one
    /// projection pass after this write. So the option is answered by the press
    /// when the button already stands, and otherwise waits for
    /// [`Self::apply_auto_play_orders`] to answer it once it does.
    ///
    /// Writing the request before retention was the alternative, and it is what
    /// drew a wrong countdown: with no Factory link the strip reads
    /// `pending_production_smoothed_stage(0, predicted)`, which is half the
    /// real progress, and nothing clears it when the build ends. An agent's
    /// hand is not a different hand from a player's — only earlier.
    ///
    /// The agent asks again on every frame the plan wants the item, so a
    /// request that already stands is the answer and is left alone: restarting
    /// it is a clock that never finishes.
    /// Mirror one auto-play command into the strip.
    ///
    /// The pairing this owns is the one the player would notice: an order with a
    /// visible half must show it, and an order without one must not invent one.
    /// Auto play goes through here and nowhere else.
    pub fn mirror_auto_play(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        command: &crate::sim::command::Command,
    ) {
        match cameo_mirror(command) {
            Some(CameoMirror::Produce(type_id)) => {
                self.record_auto_play_order(sim, rules, owner, type_id)
            }
            None => {}
        }
    }

    pub(crate) fn record_auto_play_order(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        type_id: InternedId,
    ) {
        use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
        // Upstream keys every cameo by (InternedId, ObjectCategory), so a bare
        // type id is not enough any more: resolve the category the same way the
        // save loader does before touching any strip.
        let Some(object) = sim.interner().object_type(type_id, rules) else {
            return;
        };
        let type_id = BuildTypeId::new(type_id, object.category);
        let current_owner = self.cameos.as_ref().is_some_and(|(house, _)| *house == owner);
        if current_owner {
            if self.cameo_request(type_id).is_some() {
                return;
            }
            self.record_click(
                sim,
                rules,
                owner,
                type_id,
                CameoClick {
                    order: Some(CameoOrder::Produce),
                    ..CameoClick::default()
                },
                true,
            );
            if self.cameo_request(type_id).is_some() {
                return;
            }
        }
        let pending = (owner, type_id);
        if !self.auto_play_orders.contains(&pending) {
            self.auto_play_orders.push(pending);
        }
    }

    /// Answer the options auto play asked for before their buttons were drawn,
    /// now that the House pass has run. Called once per frame, after the strip
    /// and the Factory links are reconciled.
    pub(crate) fn apply_auto_play_orders(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
    ) {
        use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
        let pending = std::mem::take(&mut self.auto_play_orders);
        for (house, type_id) in pending {
            if house != owner || self.cameo_request(type_id).is_some() {
                continue;
            }
            self.record_click(
                sim,
                rules,
                owner,
                type_id,
                CameoClick {
                    order: Some(CameoOrder::Produce),
                    ..CameoClick::default()
                },
                true,
            );
            // Tried once, and dropped whether or not it landed: the agent asks
            // again on every frame it still wants the item, so keeping the
            // option around only lets it be answered long after its build is
            // over. A request written then has no Factory behind it, draws half
            // the real progress, and nothing ever clears it — the ghost clock
            // that sits at 55% and never refreshes.
        }
    }

    fn record_click(
        &mut self,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        owner: InternedId,
        type_id: BuildTypeId,
        click: crate::app::input::sidebar_eva::CameoClick,
        retained_only: bool,
    ) {
        use crate::app::input::sidebar_eva::CameoOrder;
        let Some((local, _)) = self.cameos.as_ref() else {
            return;
        };
        if *local != owner {
            return;
        }
        let Some(object) =
            sim.interner()
                .object_type_in_category(type_id.id, type_id.category, rules)
        else {
            return;
        };
        let category = crate::sim::production::category_for_object(object);
        let id = CameoId::Object(type_id);
        if retained_only && !retained_cameo_ids(self.cameo_strips()).any(|entry| entry == id) {
            return;
        }
        if rules.general.per_factory_queues {
            // Live `FactoryHolder::PlayerBuilding` state drives cameo clocks
            // and readiness directly in PerFactoryQueues mode, so avoid leaving
            // stale `FactoryHolder::House`-bound prediction requests on strips.
            if let Some((_, strips)) = self.cameos.as_mut() {
                strips.clear_request(id);
            }
            return;
        }
        let frame = sim.session().binary_frame() as i32;
        // The synchronized-command owner retains negotiated ahead timing.
        // Native A8B550 producer equivalence outside this current input
        // domain remains bounded by the pending-production evidence.
        let max_ahead = sim.input_delay_ticks() as i32;
        let linked = self.cameo_factory(sim, owner, type_id);
        match click.order {
            Some(CameoOrder::Suspend) if linked.is_none() => {
                self.cameos.as_mut().unwrap().1.hold_request(id);
            }
            Some(CameoOrder::Produce) => {
                let clock = if let Some(factory) = linked
                    .as_ref()
                    .filter(|factory| !factory.is_running() && factory.complete_object().is_none())
                {
                    // Select6AB4E3 marks House5005B0 before the resumed
                    // PRODUCE, including Infantry's Vehicle/Ship fallthrough.
                    self.set_prediction_category(category, object.naval, true, rules.ares());
                    let predicted = self.cameo_strips().request_stage(id).unwrap_or(0);
                    Some((
                        pending_production_smoothed_stage(i32::from(factory.progress), predicted),
                        i32::from(factory.build_step_rate(sim, rules)) + 1,
                    ))
                } else {
                    let factory = sim.production().factories().view(owner, category);
                    let busy = factory.as_ref().is_some_and(|factory| {
                        factory.is_running()
                            || factory.object.is_some()
                            || !factory.queue.is_empty()
                    });
                    if busy || self.prediction_categories.contains(&category) {
                        return;
                    }
                    // Select6AB718..6AB73C marks House5005B0 only when the
                    // House has no Factory for the category (500510); an idle
                    // one still gets the early clock (6AB7CC..6AB94D).
                    if factory.is_none() {
                        self.set_prediction_category(category, object.naval, true, rules.ares());
                    }
                    let cost = sim.cost_of(owner, object, rules);
                    let available = crate::sim::production::credits_for_owner(
                        sim,
                        sim.interner().resolve(owner),
                    );
                    if available >= pending_production_affordability(cost, max_ahead)
                        && sim
                            .find_factory(rules, owner, object, true, false, false)
                            .is_some()
                    {
                        let mut duration = crate::sim::production::type_build_time(
                            object,
                            rules,
                            sim.production().live_rules(),
                        );
                        // Select6AB8B6..6AB8DA: Building Wall's coefficient
                        // follows the shared type vt+88 duration. The actual
                        // Time_To_Build has its own later wall arm6F4917.
                        // Ares SelectClass_ProcessInput_BuildTime (hook
                        // 6AB8BB ->10041950) skips it with BuildTime.Speed.
                        if object.wall_build_speed_applies() {
                            use crate::util::native_x87::MaskedX87Chop53 as X87;
                            duration = X87::ftol_i32_low_masked(X87::mul(
                                X87::load_i32(duration),
                                X87::load_f64(rules.production.wall_build_speed_coefficient),
                            ));
                        }
                        Some((0, pending_production_prediction_rate(duration, max_ahead)))
                    } else {
                        None
                    }
                };
                let strips = &mut self.cameos.as_mut().unwrap().1;
                if retained_only {
                    strips.start_request(id, frame, clock);
                } else {
                    strips.start_request_before_retention(id, frame, clock);
                }
            }
            _ => {}
        }
    }

    /// The original Infantry set/clear arm5005CC/5007BE falls through to
    /// the Naval-selected Vehicle slot; its getter reads only Infantry.
    /// Ares 3.0 sets only the Infantry flag: HouseClass_SetFactoryCreatedManually
    /// (1005CBD0, hook 0x5005CC), HouseClass_ClearFactoryCreatedManually
    /// (1005CB30, hook 0x50067C) and HouseClass_SetFactoryCreatedManually2
    /// (1005CBF0, hook 0x5007BE).
    fn set_prediction_category(
        &mut self,
        category: ProductionCategory,
        naval: bool,
        set: bool,
        ares: bool,
    ) {
        let mut update = |category| {
            if set {
                self.prediction_categories.insert(category);
            } else {
                self.prediction_categories.remove(&category);
            }
        };
        update(category);
        if category == ProductionCategory::Infantry && !ares {
            update(if naval {
                ProductionCategory::Ship
            } else {
                ProductionCategory::Vehicle
            });
        }
    }

    /// StripAI6A8F7C advances presentation once per native frame, independently
    /// of Draw. A linked stopped/cash-stalled Factory suppresses prediction.
    /// Residual: VERA steps it on every sidebar refresh, not once per Sidebar
    /// Action visit. A predicted clock runs only until its PRODUCE executes,
    /// one input delay, so the different step count is not visible.
    pub fn advance_cameo_requests(
        &mut self,
        sim: &crate::sim::world::Simulation,
        owner: InternedId,
    ) {
        let Some((local_owner, strips)) = self.cameos.as_ref() else {
            return;
        };
        if *local_owner != owner {
            return;
        }
        let states: Vec<_> = strips
            .requested_ids()
            .map(|id| {
                let stopped = match id {
                    CameoId::Object(type_id) => self
                        .cameo_factory(sim, owner, type_id)
                        .is_some_and(|factory| !factory.is_running() || factory.on_hold),
                    CameoId::SuperWeapon(_) => false,
                };
                (id, stopped)
            })
            .collect();
        let strips = &mut self.cameos.as_mut().unwrap().1;
        for (id, stopped) in states {
            strips.advance_request(id, sim.session().binary_frame() as i32, stopped);
        }
    }

    pub fn cameo_strips(&self) -> &CameoStrips {
        &self
            .cameos
            .as_ref()
            .expect("reconcile cameos before building the view")
            .1
    }

    pub fn selectable_tab(&self, index: i32) -> Option<crate::ui::sidebar::SidebarTab> {
        self.cameos.as_ref()?.1.selectable_tab(index)
    }

    /// The six tabs' unit tab has entries
    /// ([`CameoStrips::six_tab_has_entries`](crate::ui::sidebar::cameo_order::CameoStrips::six_tab_has_entries)).
    pub(crate) fn six_tab_has_entries(&self, tab: crate::ui::sidebar::SidebarTab) -> bool {
        self.cameos
            .as_ref()
            .is_some_and(|(_, strips)| strips.six_tab_has_entries(tab))
    }

    pub fn cameo_redraw_requested(&self, frame: i32) -> bool {
        self.cameos
            .as_ref()
            .is_some_and(|(_, strips)| strips.redraw_requested(frame))
    }

    /// The layout's cameo columns, taken by the strips at the next reconcile.
    pub(crate) fn set_cameo_columns(&mut self, columns: usize) {
        self.cameo_columns = crate::ui::sidebar::cameo_order::StripColumns::new(columns);
    }

    /// Update the filtered unit counts `[Vehicle, Aircraft, Naval]` for
    /// experimental 6-tab scrolling (`None` restores stock 4-tab scrolling).
    pub(crate) fn set_six_tab_unit_counts(&mut self, counts: Option<[usize; 3]>) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_six_tab_unit_counts(counts);
        }
    }

    /// The observer strip's House count for the strips' scroll rules
    /// ([`CameoStrips::set_observer_entries`]), after the reconcile.
    pub(crate) fn set_observer_entries(&mut self, houses: Option<usize>) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_observer_entries(houses);
        }
    }

    pub(crate) fn set_cameo_frame(&mut self, frame: i32) {
        if let Some((_, strips)) = self.cameos.as_mut() {
            strips.set_frame(frame);
        }
    }

    /// The rules own typed-array identity; retained strip entries alone own
    /// the flash deadline. TAction115 6E4150 / Sidebar6AC5F0.
    pub fn flash_cameo(
        &mut self,
        category: ProductionCategory,
        type_index: i32,
        duration: i32,
        frame: i32,
        interner: &crate::sim::intern::StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some((_, strips)) = self.cameos.as_mut() else {
            return;
        };
        let index_of = |id| {
            match id {
                CameoId::Object(id) => {
                    rules.type_array_index(id.category, interner.try_resolve(id.id)?)
                }
                // The native index-only search also admits a SuperWeapon
                // entry already retained on the Defense strip.
                CameoId::SuperWeapon(id) => {
                    i32::try_from(rules.super_weapon_index(interner.try_resolve(id)?)?).ok()
                }
            }
        };
        //6AC5F0 dispatches the selected native pointer's tab/index. Do not
        //resolve its name again: broad object lookup can select another kind.
        let tab = crate::ui::sidebar::SidebarTab::for_category(category);
        strips.flash_type_index(tab, type_index, duration, frame, index_of, rules.ares());
    }

    pub fn set_scroll_row(&mut self, tab: crate::ui::sidebar::SidebarTab, row: usize) {
        self.cameos
            .as_mut()
            .expect("reconcile cameos before scrolling")
            .1
            .set_scroll_row(tab, row);
    }

    /// A fired scroll arrow or scroll command; see [`CameoStrips::queue_scroll`].
    pub(crate) fn queue_scroll(
        &mut self,
        tab: crate::ui::sidebar::SidebarTab,
        down: bool,
        visible_rows: usize,
        rows: usize,
    ) -> bool {
        self.cameos
            .as_mut()
            .is_some_and(|(_, strips)| strips.queue_scroll(tab, down, visible_rows, rows))
    }

    /// Roll queued scroll rows for `visits` Sidebar Actions (one per
    /// simulation frame); see [`CameoStrips::step_pending_scroll`].
    pub(crate) fn step_pending_scroll(&mut self, visible_rows: usize, visits: u64) {
        let Some((_, strips)) = self.cameos.as_mut() else {
            return;
        };
        for _ in 0..visits {
            if !strips.has_pending_scroll() {
                break;
            }
            strips.step_pending_scroll(visible_rows);
        }
    }

    pub fn saved_credits_counter(&self, owner: &str) -> Option<i32> {
        self.displayed_credits.get(owner).copied()
    }

    /// MouseClass::Save5BE6D0 (5BE715) / Load5BDF70 (5BE092) copy CreditsClass+4, and
    /// TabClass::NoInit5BE9B0 leaves it intact. Replace outgoing caches before
    /// the first refreshed view; a load neither seeds from cash nor visits AI.
    pub fn restore_credits_counter(&mut self, owner: Option<&str>, displayed: Option<i32>) {
        self.displayed_credits.clear();
        if let Some((owner, displayed)) = owner.zip(displayed) {
            self.displayed_credits.insert(owner.to_owned(), displayed);
        }
    }

    /// A fresh scenario's counter starts at zero and counts up to the balance:
    /// InitializeScenarioFromINI reaches InitSideMixFiles, whose
    /// TabClass::LoadSHPs @ 0x006D02B0 (call 0x00535347) clears
    /// CreditsClass+4. Saved games run it before MouseClass::Load
    /// (0x0067E761, 0x0067E870), so loads keep the saved value instead.
    pub fn start_scenario_credits_counter(&mut self, owner: Option<&str>) {
        self.restore_credits_counter(owner, Some(0));
    }

    /// Return the owner's retained display value. An owner neither started
    /// nor restored (a save without the counter) is seeded from the actual
    /// balance without animating during projection build.
    pub fn displayed_credits_or_seed(&mut self, owner: &str, actual: i32) -> i32 {
        *self
            .displayed_credits
            .entry(owner.to_string())
            .or_insert(actual)
    }

    /// Advance one native CreditsClass AI step for an already observed owner.
    /// An owner neither started nor restored starts at the actual balance.
    ///
    /// Returns the step's [`CreditTick`]: `Some(CreditTick { counting_up })`
    /// when the displayed value changed (native sets `animating(+0xA) = 1` and
    /// `counting_up(+0x9) = step > 0` at `0x004A2740..0x004A2751` only on a
    /// changed step), `None` otherwise.
    pub fn advance_credits(&mut self, owner: &str, actual: i32) -> Option<CreditTick> {
        use std::collections::hash_map::Entry;

        let mut entry = match self.displayed_credits.entry(owner.to_string()) {
            Entry::Vacant(entry) => {
                entry.insert(actual);
                return None;
            }
            Entry::Occupied(entry) => entry,
        };
        let displayed = entry.get_mut();
        if *displayed == actual {
            return None;
        }

        // gamemd `CreditsClass::AI / FUN_004A2600 @ 0x004A2600`:
        // |actual-displayed| / 8, clamped to [1, 143]. The stored 1/3 value
        // does not delay this call's step (SIDEBAR_SYSTEM_GHIDRA_REPORT §30).
        let difference = (i64::from(actual) - i64::from(*displayed)).unsigned_abs();
        let step = (difference / 8).clamp(1, 143) as i32;
        let before = *displayed;
        let counting_up = actual > *displayed;
        if counting_up {
            *displayed = displayed.saturating_add(step).min(actual);
        } else {
            *displayed = displayed.saturating_sub(step).max(actual);
        }
        (*displayed != before).then_some(CreditTick { counting_up })
    }

    /// `CreditsClass::AI @ 0x004A2600` for the observer
    /// (`0x004A2614..0x004A2678`): the counter is set to the scenario's
    /// elapsed seconds, with no counting step and no `CreditTicks` cue.
    pub(crate) fn set_observer_clock(&mut self, owner: &str, seconds: i32) {
        self.displayed_credits.insert(owner.to_owned(), seconds);
    }
}

/// Project comparison fields from their existing owners. The full build
/// roster supplies live costs even for a retained cameo about to be removed.
/// Super additions follow their native type-array order, not interned-ID order.
///
/// An object stays available only while the strip keeps it. A finished
/// product is no exception: `StripClass::Recalculate @ 0x006AA600` removes
/// the entry whose FindFactory or CanBuild fails (`0x006AA74D..0x006AA7B6`)
/// whatever its Factory holds. The same House pass's ABANDON has already
/// released that product when the projection prunes.
pub fn cameo_candidates(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    owner: InternedId,
    options: &[crate::sim::production::BuildOption],
    supers: &[crate::sim::superweapon::SuperWeaponView],
) -> Vec<Cameo> {
    let mut candidates: Vec<_> = options
        .iter()
        .filter_map(|item| {
            object_cameo(
                sim,
                rules,
                csf,
                owner,
                item.build_type(),
                item.visible_in_sidebar(),
                item.cost,
            )
        })
        .collect();
    let mut supers: Vec<_> = supers.iter().collect();
    supers.retain(|item| item.ares_show_cameo);
    supers.sort_by_key(|item| rules.super_weapon_index(sim.interner().resolve(item.type_id)));
    candidates.extend(
        supers
            .into_iter()
            .filter_map(|item| super_cameo(sim, rules, csf, item.type_id)),
    );
    candidates
}

/// Hydrate comparison inputs without taking ownership of production admission.
fn object_cameo(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    owner: InternedId,
    id: BuildTypeId,
    available: bool,
    cost: i32,
) -> Option<Cameo> {
    use crate::rules::object_type::ObjectCategory;
    use crate::ui::sidebar::SidebarTab;
    let object = sim
        .interner()
        .object_type_in_category(id.id, id.category, rules)?;
    let side = sim
        .houses()
        .get(&owner)
        .and_then(|house| rules.country_side_index(sim.interner().resolve(house.house_type_id())))
        .map(|side| i32::from(side.0));
    let vehicle = matches!(
        object.category,
        ObjectCategory::Vehicle | ObjectCategory::Aircraft
    );
    Some(Cameo {
        id: CameoId::Object(id),
        tab: SidebarTab::for_category(crate::sim::production::category_for_object(object)),
        available,
        key: CameoKey::Techno {
            own_side: side == Some(object.ai_base_planning_side),
            considered_aircraft: vehicle && object.considered_aircraft,
            naval: vehicle && object.naval,
            tech_level: sim.object_tech_level(object),
            cost,
            name: crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf),
        },
    })
}

fn super_cameo(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    id: InternedId,
) -> Option<Cameo> {
    let kind = rules.super_weapon(sim.interner().try_resolve(id)?)?;
    Some(Cameo {
        id: CameoId::SuperWeapon(id),
        tab: crate::ui::sidebar::SidebarTab::Defense,
        available: true,
        key: super_weapon_cameo_key(kind, csf),
    })
}

/// A superweapon's `BuildType::SortsBefore` (0x006A8420) inputs: RechargeTime,
/// then its UI name.
pub(crate) fn super_weapon_cameo_key(
    kind: &crate::rules::superweapon_type::SuperWeaponType,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> CameoKey {
    CameoKey::SuperWeapon {
        recharge_frames: kind.recharge_time_frames,
        name: crate::assets::csf_file::type_ui_name(kind.ui_name.as_deref(), csf),
    }
}

/// Validate the saved presentation against the loaded interner and rules before
/// committing either world. Mouse Load 5BDF70 restores counts/identities/order;
/// Sidebar NoInit 6A4F20 resets progress only. It never sorts retained entries.
/// CSF is reapplied by the first normal projection refresh after commit.
pub fn prepare_saved_order(
    saved: Option<crate::sim::snapshot::SavedSidebarOrder>,
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<PreparedSidebarOrder>, String> {
    let Some(saved) = saved else {
        return Ok(None);
    };
    let crate::sim::snapshot::SavedSidebarOrderParts {
        owner,
        strips: saved_strips,
        flash_deadlines,
        redraw_until,
        request_states,
        factory_links: saved_factory_links,
        prediction_categories: saved_categories,
        active_tab,
        sw_sidebar_expanded,
    } = saved.into_parts();
    let active_tab = *SidebarTab::all()
        .get(usize::from(active_tab))
        .ok_or("saved sidebar has an invalid active tab")?;
    let prediction_categories: HashSet<_> = saved_categories.iter().copied().collect();
    if prediction_categories.len() != saved_categories.len() {
        return Err("saved sidebar has duplicate prediction categories".into());
    }
    if sim.session().current_house() != Some(owner) || !sim.houses().contains_key(&owner) {
        return Err("saved sidebar owner differs from the loaded current house".into());
    }
    let ares = rules.ares();
    let mut seen = std::collections::HashSet::new();
    let mut strips: [Vec<Cameo>; 4] = std::array::from_fn(|_| Vec::new());
    let mut factory_links = HashMap::new();
    for (index, identities) in saved_strips.into_iter().enumerate() {
        // One deadline per entry, then at most the native strip's empty
        // records ([`CameoStrips::saved_flash`]).
        let deadlines = flash_deadlines[index].len();
        if deadlines < identities.len()
            || deadlines
                > identities
                    .len()
                    .max(crate::ui::sidebar::cameo_order::STRIP_RECORDS)
        {
            return Err(format!(
                "saved sidebar strip {index} has mismatched flash deadlines"
            ));
        }
        if request_states[index].len() != identities.len() {
            return Err(format!(
                "saved sidebar strip {index} has mismatched request states"
            ));
        }
        if saved_factory_links[index].len() != identities.len() {
            return Err(format!(
                "saved sidebar strip {index} has mismatched Factory links"
            ));
        }
        if request_states[index].iter().any(|state| *state > 2) {
            return Err(format!(
                "saved sidebar strip {index} has an invalid request state"
            ));
        }
        // AddCameo admits one entry past 75 (cameo_order.rs); an Ares strip is
        // unbounded (Ares.dll 1002C160, hook 0x6A63B7).
        if strip_rejects_entry(identities.len().saturating_sub(1), ares) {
            return Err(format!(
                "saved sidebar strip {index} exceeds native admission capacity"
            ));
        }
        for (slot, saved) in identities.into_iter().enumerate() {
            use crate::sim::snapshot::SavedCameoId;
            let id = match saved {
                SavedCameoId::SuperWeapon(name) => CameoId::SuperWeapon(name),
                SavedCameoId::ClassifiedObject(key) => CameoId::Object(key),
                SavedCameoId::Object(name) => {
                    // Older saves stored the result of the broad name lookup.
                    let kind = sim
                        .interner()
                        .object_type(name, rules)
                        .ok_or_else(|| format!("unknown saved sidebar object {name:?}"))?;
                    CameoId::Object(BuildTypeId::new(name, kind.category))
                }
            };
            if matches!(id, CameoId::SuperWeapon(_)) && request_states[index][slot] != 0 {
                return Err("saved SuperWeapon cameo has a production request".into());
            }
            if !seen.insert(id) {
                return Err(format!("duplicate saved sidebar identity {id:?}"));
            }
            let item = match id {
                CameoId::Object(type_id) => sim
                    .interner()
                    .object_type_in_category(type_id.id, type_id.category, rules)
                    .and_then(|kind| {
                        object_cameo(
                            sim,
                            rules,
                            None,
                            owner,
                            type_id,
                            false,
                            sim.cost_of(owner, kind, rules),
                        )
                    }),
                CameoId::SuperWeapon(type_id) => super_cameo(sim, rules, None, type_id),
            }
            .ok_or_else(|| format!("unknown saved sidebar identity {id:?}"))?;
            if item.tab.tab_index() != index {
                return Err(format!(
                    "saved sidebar identity {id:?} belongs on another strip"
                ));
            }
            if let Some(visit) = saved_factory_links[index][slot] {
                let CameoId::Object(type_id) = id else {
                    return Err("saved SuperWeapon cameo has a Factory link".into());
                };
                let kind = sim
                    .interner()
                    .object_type_in_category(type_id.id, type_id.category, rules)
                    .expect("saved object identity validated above");
                if visit.type_id != type_id.id
                    || visit.category != crate::sim::production::category_for_object(kind)
                    || crate::ui::sidebar::SidebarTab::for_category(visit.category).tab_index()
                        != index
                    || !sim
                        .production()
                        .factories()
                        .view(owner, visit.category)
                        .is_some_and(|factory| {
                            factory.construction_order() == visit.construction_order
                        })
                {
                    return Err(format!(
                        "saved sidebar identity {id:?} has an invalid Factory link"
                    ));
                }
                factory_links.insert(
                    type_id,
                    CameoFactoryLink {
                        owner,
                        category: visit.category,
                        construction_order: visit.construction_order,
                    },
                );
            }
            strips[index].push(item);
        }
    }
    // Load_Game_From_File 67E68F -> TabClass Init 6D03A0 -> SidebarClass Init
    // 6A5310 -> ToggleSidebar 6A7D70 (0, then 1): every strip shows its top row.
    let mut strips = CameoStrips::from_retained(strips, [0; 4]);
    strips.restore_flash(flash_deadlines, redraw_until);
    strips.restore_requests(request_states, sim.session().binary_frame() as i32);
    Ok(Some(PreparedSidebarOrder {
        owner,
        strips,
        factory_links,
        prediction_categories,
        active_tab,
        sw_sidebar_expanded,
    }))
}

/// The `[AudioVisual] CreditTicks` cue for one changed step, or `None` when
/// the list holds fewer than two names (`CreditsClass::Draw @ 0x004A2505`:
/// `CMP [Rules+0x6dc],2 / JL skip`). Index 0 while counting up, 1 while
/// counting down (`0x004A2520`/`0x004A252A`).
pub(crate) fn credit_tick_sound(credit_ticks: &[String], tick: CreditTick) -> Option<&str> {
    if credit_ticks.len() < 2 {
        return None;
    }
    Some(credit_ticks[usize::from(!tick.counting_up)].as_str())
}

#[cfg(any(test, feature = "test-support"))]
impl SidebarModel {
    /// Strip/projection test fixtures supply their admitted identities; real
    /// Building admission is exercised separately through production.
    pub fn reconcile_fixture(
        &mut self,
        owner: InternedId,
        candidates: &[Cameo],
        rows: usize,
        ares: bool,
    ) -> crate::ui::sidebar::cameo_order::CameoReconcile {
        let additions: Vec<_> = candidates
            .iter()
            .filter_map(|item| match item.id {
                CameoId::Object(id) if item.available => Some(id),
                _ => None,
            })
            .collect();
        for &type_id in &additions {
            self.apply_lifecycle_output(
                &LifecycleOutput::SidebarConstructionOption { owner, type_id },
                Some(owner),
                ares,
            );
        }
        self.reconcile_cameos(owner, candidates, rows, &additions, ares)
    }
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::ui::sidebar::SidebarTab;

    fn linked_strip_fixture() -> (
        crate::sim::world::Simulation,
        crate::rules::ruleset::RuleSet,
        InternedId,
        SidebarProjectionState,
    ) {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E1\n1=E2\n[VehicleTypes]\n0=MTNK\n\
                 [AircraftTypes]\n0=ORCA\n[E1]\nCost=100\nStrength=100\n\
                 [E2]\nCost=200\nStrength=100\n[MTNK]\nCost=200\nStrength=100\n\
                 [ORCA]\nCost=100\nStrength=100\nConsideredAircraft=no\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 50_000, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        for (order, name) in ["E2", "MTNK", "ORCA"].into_iter().enumerate() {
            let id = sim.interner().get(name).unwrap();
            let kind = rules.object(name).unwrap();
            assert!(
                sim.production_mut_for_test()
                    .factories_mut_for_test()
                    .test_enqueue_kernel(
                        owner,
                        crate::sim::production::category_for_object(kind),
                        id,
                        order as u64,
                        kind.cost,
                    )
            );
        }
        let candidates: Vec<_> = ["E1", "E2", "ORCA", "MTNK"]
            .into_iter()
            .map(|name| {
                object_cameo(
                    &sim,
                    &rules,
                    None,
                    owner,
                    BuildTypeId::new(
                        sim.interner().get(name).unwrap(),
                        rules.object(name).unwrap().category,
                    ),
                    true,
                    rules.object(name).unwrap().cost,
                )
                .unwrap()
            })
            .collect();
        let mut projection = SidebarProjectionState::default();
        projection
            .model
            .reconcile_fixture(owner, &candidates, 1, false);
        (sim, rules, owner, projection)
    }

    #[test]
    fn autoplay_v4_borrowed_cameo_ids_match_saved_order() {
        let (_, _, _, projection) = linked_strip_fixture();
        let strips = projection.model.cameo_strips();
        let expected: Vec<_> = strips.saved_identities().into_iter().flatten().collect();
        assert!(!expected.is_empty());
        assert_eq!(retained_cameo_ids(strips).collect::<Vec<_>>(), expected);
        let empty = CameoStrips::default();
        assert_eq!(retained_cameo_ids(&empty).count(), 0);
    }

    #[test]
    fn autoplay_v4_first_strip_retains_pending_factory_link() {
        let (sim, rules, owner, _) = linked_strip_fixture();
        let category = ProductionCategory::Infantry;
        let type_id = sim.interner().get("E2").unwrap();
        let build = category.build_type(type_id);
        let order = sim.production().factories().view(owner, category)
            .unwrap().construction_order();
        let mut model = SidebarModel::default();
        model.apply_lifecycle_output(
            &LifecycleOutput::ProductionFactoryLinked {
                owner, type_id, category, construction_order: order,
            },
            Some(owner), false,
        );
        assert_eq!(model.pending_factory_links.len(), 1);
        let cameo = object_cameo(&sim, &rules, None, owner, build, true, 200).unwrap();
        model.reconcile_cameos(owner, &[cameo], 3, &[build], false);
        model.reconcile_frame_factory_requests(&sim, &rules, owner);
        assert!(model.pending_factory_links.is_empty());
        assert_eq!(model.cameo_factory(&sim, owner, build).unwrap().construction_order(), order);
    }

    #[test]
    fn autoplay_v4_deferred_press_retries_once_after_retention() {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n0=E2\n[E2]\nCost=100\nStrength=100\n",
        )).unwrap();
        let mut sim = Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test().register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        let id = sim.interner().get("E2").unwrap();
        let build = ProductionCategory::Infantry.build_type(id);
        let mut model = SidebarModel::default();
        model.record_auto_play_order(&sim, &rules, owner, id);
        model.record_auto_play_order(&sim, &rules, owner, id);
        assert_eq!(model.auto_play_orders, vec![(owner, build)]);
        let cameo = object_cameo(&sim, &rules, None, owner, build, true, 100).unwrap();
        model.reconcile_cameos(owner, &[cameo], 3, &[build], false);
        model.reconcile_frame_factory_requests(&sim, &rules, owner);
        assert!(!model.auto_play_orders_pending());
        assert_eq!(model.cameo_request(build), Some(CameoRequestState::Started));
        model.clear_production_request(build);
        model.reconcile_frame_factory_requests(&sim, &rules, owner);
        assert!(model.cameo_request(build).is_none(), "no ghost retry");
    }

    #[test]
    fn autoplay_v4_pending_presses_do_not_cross_owner_or_load() {
        let (mut sim, rules, owner, _) = linked_strip_fixture();
        let other = sim.intern("Russians");
        let id = sim.interner().get("E2").unwrap();
        let mut model = SidebarModel::default();
        model.record_auto_play_order(&sim, &rules, other, id);
        model.record_auto_play_order(&sim, &rules, owner, id);
        model.reconcile_cameos(owner, &[], 3, &[], false);
        assert_eq!(model.auto_play_orders.len(), 1);
        assert_eq!(model.auto_play_orders[0].0, owner);
        model.restore_order(None);
        assert!(!model.auto_play_orders_pending());
    }

    #[test]
    fn saved_links_preserve_retained_visit_order_and_old_cameo_associations() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let (mut sim, rules, owner, mut projection) = linked_strip_fixture();
            for name in ["E1", "E2", "MTNK", "ORCA"] {
                let type_id = sim.interner().get(name).unwrap();
                let category =
                    crate::sim::production::category_for_object(rules.object(name).unwrap());
                let construction_order = sim
                    .production()
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .construction_order();
                projection.model.apply_lifecycle_output(
                    &LifecycleOutput::ProductionFactoryLinked {
                        owner,
                        type_id,
                        category,
                        construction_order,
                    },
                    Some(owner),
                    ares_way,
                );
            }
            let visits = projection.model.production_factory_visits(&sim);
            assert_eq!(
                visits
                    .iter()
                    .map(|visit| sim.interner().resolve(visit.type_id))
                    .collect::<Vec<_>>(),
                ["E1", "E2", "ORCA", "MTNK"]
            );
            assert_eq!(
                visits[0].construction_order, visits[1].construction_order,
                "an old E1 cameo still reaches the Infantry Factory now holding E2"
            );
            let e1 = visits[0].category.build_type(visits[0].type_id);
            projection
                .model
                .cameos
                .as_mut()
                .unwrap()
                .1
                .start_request(CameoId::Object(e1), 0, None);
            projection.model.clear_production_request(e1);
            assert!(projection.model.cameo_request(e1).is_none());
            let saved = projection.model.saved_order().unwrap();
            let bytes = crate::util::save_codec::serialize(&saved).unwrap();
            let roundtrip = crate::util::save_codec::deserialize(&bytes).unwrap();
            let prepared = prepare_saved_order(Some(roundtrip), &sim, &rules).unwrap();
            let mut restored = SidebarProjectionState::default();
            restored.model.restore_order(prepared);
            assert_eq!(restored.model.production_factory_visits(&sim), visits);
            assert_eq!(restored.model.saved_order(), Some(saved.clone()));
            let mut invalid = saved.factory_links().clone();
            invalid[2][0].as_mut().unwrap().construction_order += 1;
            assert!(
                prepare_saved_order(Some(saved.with_factory_links(invalid)), &sim, &rules).is_err(),
                "load cannot install a stale or replacement Factory association"
            );
            let foreign = sim.intern("Russians");
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(foreign));
            assert!(restored.model.production_factory_visits(&sim).is_empty());
        }
    }

    // The Infantry request mark falls through to the Vehicle one only without
    // Ares (FactoryClass flag fixes 1005CBD0/1005CB30/1005CBF0, hooks
    // 0x5005CC/0x50067C/0x5007BE).
    #[test]
    fn begin_attempt_clears_the_first_request_gate_without_discarding_failed_request() {
        use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E2\n[E2]\nCost=100\nStrength=100\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Russians");
        let other_owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 1, None, true, 50_000, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let e2 = ProductionCategory::Infantry.build_type(sim.interner().get("E2").unwrap());
        let mut projection = SidebarProjectionState::default();
        let cameo = Cameo {
            id: CameoId::Object(e2),
            tab: SidebarTab::Infantry,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "E2".into(),
            },
        };
        projection
            .model
            .reconcile_cameos(owner, &[cameo.clone()], 3, &[e2], false);
        let produce = CameoClick {
            order: Some(CameoOrder::Produce),
            ..CameoClick::default()
        };
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Started)
        );
        assert!(
            projection
                .model
                .prediction_categories
                .contains(&ProductionCategory::Infantry)
        );
        assert!(
            projection
                .model
                .prediction_categories
                .contains(&ProductionCategory::Vehicle),
            "original Infantry mark falls through to its nonnaval Vehicle slot"
        );
        let saved = projection.model.saved_order().unwrap();
        let prepared = prepare_saved_order(Some(saved), &sim, &rules).unwrap();
        let mut loaded = SidebarProjectionState::default();
        loaded.model.restore_order(prepared);
        assert_eq!(
            loaded.model.prediction_categories, projection.model.prediction_categories,
            "HouseSave504080/Load503040 preserve the independent prediction gates"
        );
        projection.model.record_cameo_click(
            &sim,
            &rules,
            owner,
            e2,
            CameoClick {
                order: Some(CameoOrder::Suspend),
                ..CameoClick::default()
            },
        );
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Held),
            "another pending Left queues PRODUCE without reinitializing this first request"
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::ProductionBeginAttempted {
                owner: other_owner,
                category: ProductionCategory::Infantry,
                naval: false,
            },
            Some(owner),
            false,
        );
        assert!(
            projection
                .model
                .prediction_categories
                .contains(&ProductionCategory::Infantry)
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::ProductionBeginAttempted {
                owner,
                category: ProductionCategory::Infantry,
                naval: false,
            },
            Some(owner),
            false,
        );
        assert!(projection.model.prediction_categories.is_empty());
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Held),
            "Begin clears its category gate before even a refused builder lookup"
        );
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Started),
            "a retained failed request must not stand in for the cleared first-request gate"
        );
        let clock = projection
            .model
            .cameo_strips()
            .request_clock(cameo.id)
            .unwrap();
        let mut repriced = cameo.clone();
        repriced.key = CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost: 300,
            name: "changed comparison key".into(),
        };
        projection
            .model
            .reconcile_cameos(owner, &[repriced], 3, &[], false);
        assert_eq!(
            projection.model.cameo_strips().request_clock(cameo.id),
            Some(clock),
            "ordinary key refresh preserves the retained request and clock"
        );
        let mut unavailable = cameo.clone();
        unavailable.available = false;
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            false,
        );
        projection
            .model
            .reconcile_cameos(owner, &[unavailable], 3, &[], false);
        assert!(
            projection.model.cameo_request(e2).is_none(),
            "actual membership removal discards the request"
        );
        for reset in 0..3 {
            projection.model.reset_cameo_seed();
            projection
                .model
                .reconcile_cameos(owner, &[cameo.clone()], 3, &[e2], false);
            projection
                .model
                .record_cameo_click(&sim, &rules, owner, e2, produce);
            match reset {
                0 => projection.model.reset_cameo_seed(),
                1 => projection.clear(),
                _ => {
                    projection.model.reconcile_cameos(
                        other_owner,
                        &[cameo.clone()],
                        3,
                        &[e2],
                        false,
                    );
                }
            }
            assert!(projection.model.cameo_request(e2).is_none());
            assert!(projection.model.prediction_categories.is_empty());
        }
    }

    /// Select6AB718..6AB73C sets House5005B0 only when Fetch_Factory 500510
    /// finds none; an idle Factory still starts the early clock.
    #[test]
    fn an_idle_factory_starts_the_clock_without_the_first_request_mark() {
        use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E2\n[E2]\nCost=100\nStrength=100\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Russians");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 1, None, true, 50_000, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let e2 = ProductionCategory::Infantry.build_type(sim.interner().get("E2").unwrap());
        let factories = sim.production_mut_for_test().factories_mut_for_test();
        assert!(factories.test_enqueue_kernel(owner, ProductionCategory::Infantry, e2.id, 0, 100));
        let factory = factories
            .test_factory_mut(owner, ProductionCategory::Infantry)
            .unwrap();
        factory.set_object_for_test(None);
        factory.set_suspended_for_test(true);
        let mut projection = SidebarProjectionState::default();
        let cameo = Cameo {
            id: CameoId::Object(e2),
            tab: SidebarTab::Infantry,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "E2".into(),
            },
        };
        projection
            .model
            .reconcile_cameos(owner, &[cameo], 3, &[e2], false);
        let produce = CameoClick {
            order: Some(CameoOrder::Produce),
            ..CameoClick::default()
        };
        projection
            .model
            .record_cameo_click(&sim, &rules, owner, e2, produce);
        assert_eq!(
            projection.model.cameo_request(e2),
            Some(CameoRequestState::Started)
        );
        assert!(projection.model.prediction_categories.is_empty());
    }

    /// Original whole Sidebar6ABAD0→Strip6ABB60 clears both retained
    /// associations while preserving the Factory and the independent strip.
    /// This tests the private cache owner against executed native links;
    /// actual same-Factory promotion is covered by paid input integration.
    #[test]
    fn admitted_abandon_consumes_native_all_matching_factory_unlinks() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
                "tools/sidebar_oracle/cameo_order.json",
            ))
            .unwrap();
            let history = corpus["ready_building_histories"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["id"] == "rearmed_factory_sidebar_abandon_unlinks_all_retains_factory"
                })
                .unwrap();
            let step = history["steps"].as_array().unwrap().last().unwrap();
            assert_eq!(
                step["before"]["factory_registry"],
                step["after"]["factory_registry"]
            );
            let registry = step["before"]["factory_registry"].as_array().unwrap();
            let owner = crate::sim::intern::test_intern("Americans");
            let mut projection = SidebarProjectionState::default();
            let cameos: Vec<_> = step["before"]["sidebar_entries"]
                .as_object()
                .unwrap()
                .iter()
                .flat_map(|(tab, entries)| {
                    let tab = if tab == "0" {
                        SidebarTab::Building
                    } else {
                        SidebarTab::Defense
                    };
                    entries.as_array().unwrap().iter().map(move |entry| Cameo {
                        id: CameoId::Object(ProductionCategory::Building.build_type(
                            crate::sim::intern::test_intern(entry["type"].as_str().unwrap()),
                        )),
                        tab,
                        available: true,
                        key: CameoKey::Techno {
                            own_side: true,
                            considered_aircraft: false,
                            naval: false,
                            tech_level: 0,
                            cost: 0,
                            name: String::new(),
                        },
                    })
                })
                .collect();
            projection.model.reconcile_fixture(owner, &cameos, 3, false);
            for (tab, entries) in step["before"]["sidebar_entries"].as_object().unwrap() {
                let category = match tab.as_str() {
                    "0" => ProductionCategory::Building,
                    "1" => ProductionCategory::Defense,
                    _ => {
                        assert!(entries.as_array().unwrap().is_empty());
                        continue;
                    }
                };
                for entry in entries.as_array().unwrap() {
                    let factory = registry
                        .iter()
                        .position(|factory| factory["id"] == entry["factory"])
                        .unwrap();
                    let _ = projection.model.apply_lifecycle_output(
                        &LifecycleOutput::ProductionFactoryLinked {
                            owner,
                            type_id: crate::sim::intern::test_intern(
                                entry["type"].as_str().unwrap(),
                            ),
                            category,
                            construction_order: factory as u64,
                        },
                        Some(owner),
                        ares_way,
                    );
                }
            }
            let target = registry
                .iter()
                .position(|factory| factory["id"] == step["inputs"]["factory"])
                .unwrap();
            let _ = projection.model.apply_lifecycle_output(
                &LifecycleOutput::ProductionFactoryUnlinked {
                    owner,
                    category: ProductionCategory::Building,
                    construction_order: target as u64,
                },
                Some(owner),
                ares_way,
            );
            for entries in step["after"]["sidebar_entries"]
                .as_object()
                .unwrap()
                .values()
            {
                for entry in entries.as_array().unwrap() {
                    let type_id = crate::sim::intern::test_intern(entry["type"].as_str().unwrap());
                    let actual = projection
                        .model
                        .factory_links
                        .get(&ProductionCategory::Building.build_type(type_id))
                        .map(|link| &registry[link.construction_order as usize]["id"]);
                    assert_eq!(
                        actual,
                        (!entry["factory"].is_null()).then_some(&entry["factory"]),
                        "{}",
                        entry["type"]
                    );
                }
            }
            assert_eq!(
                projection.model.factory_links.len(),
                1,
                "the independent GAPILL association survives"
            );
        }
    }

    /// TabClass::LoadSHPs 0x006D02B0 zeroes the counter on every fresh
    /// scenario, even over the previous match's value for the same House, so
    /// a 10000 start rolls up from 0 by the 0x8F step cap with up ticks.
    #[test]
    fn fresh_scenario_counter_rolls_up_from_zero() {
        let mut projection = SidebarProjectionState::default();
        projection
            .model
            .displayed_credits_or_seed("Americans", 10_000);
        projection
            .model
            .start_scenario_credits_counter(Some("Americans"));
        assert_eq!(
            projection
                .model
                .displayed_credits_or_seed("Americans", 10_000),
            0
        );
        assert_eq!(
            projection.model.advance_credits("Americans", 10_000),
            Some(CreditTick { counting_up: true })
        );
        assert_eq!(
            projection.model.displayed_credits.get("Americans").copied(),
            Some(0x8F)
        );
    }

    /// GSI-09.01 §2.22: `CreditsClass::AI` raises `animating`/`counting_up`
    /// only on a step that changed the displayed value; `Draw` then plays
    /// `CreditTicks[0]` (up) / `[1]` (down) once per such step, and nothing on
    /// a settled counter, on the first observation, or with a short list.
    #[test]
    fn credit_tick_up_down_and_no_change() {
        let ticks = vec!["CreditUp".to_string(), "CreditDown".to_string()];
        let mut projection = SidebarProjectionState::default();
        // First observation seeds silently.
        assert_eq!(projection.model.advance_credits("Americans", 100), None);
        // Counting up.
        let up = projection.model.advance_credits("Americans", 900);
        assert_eq!(up, Some(CreditTick { counting_up: true }));
        assert_eq!(credit_tick_sound(&ticks, up.unwrap()), Some("CreditUp"));
        // Counting down.
        let down = projection.model.advance_credits("Americans", 0);
        assert_eq!(down, Some(CreditTick { counting_up: false }));
        assert_eq!(credit_tick_sound(&ticks, down.unwrap()), Some("CreditDown"));
        // Settle, then no change → no tick.
        while projection.model.advance_credits("Americans", 0).is_some() {}
        assert_eq!(
            projection.model.displayed_credits.get("Americans").copied(),
            Some(0)
        );
        assert_eq!(projection.model.advance_credits("Americans", 0), None);
        // A list shorter than two names never plays.
        let short = vec!["CreditUp".to_string()];
        assert_eq!(
            credit_tick_sound(&short, CreditTick { counting_up: true }),
            None
        );
        assert_eq!(
            credit_tick_sound(&[], CreditTick { counting_up: false }),
            None
        );
    }

    #[test]
    fn saved_credits_replace_warm_and_cold_counters_without_an_ai_step() {
        let mut saved = SidebarModel::default();
        saved.displayed_credits_or_seed("Americans", 1000);
        saved.advance_credits("Americans", 0);
        let display = saved.saved_credits_counter("Americans");
        assert_ne!(display, Some(1000), "save during the counter's animation");

        let mut warm = SidebarModel::default();
        warm.displayed_credits_or_seed("Americans", 50_000);
        warm.displayed_credits_or_seed("Russians", 2000);
        warm.restore_credits_counter(Some("Americans"), display);
        assert_eq!(warm.saved_credits_counter("Americans"), display);
        assert_eq!(warm.saved_credits_counter("Russians"), None);

        let mut cold = SidebarModel::default();
        cold.restore_credits_counter(Some("Americans"), display);
        assert_eq!(
            cold.displayed_credits_or_seed("Americans", 1000),
            display.unwrap()
        );
        let next_tick = saved.advance_credits("Americans", 1000);
        assert_eq!(warm.advance_credits("Americans", 1000), next_tick);
        assert_eq!(cold.advance_credits("Americans", 1000), next_tick);
        assert_eq!(
            warm.saved_credits_counter("Americans"),
            saved.saved_credits_counter("Americans")
        );
        assert_eq!(
            cold.saved_credits_counter("Americans"),
            saved.saved_credits_counter("Americans")
        );

        // A save before the first observation must discard an outgoing cache.
        warm.restore_credits_counter(Some("Americans"), None);
        assert_eq!(warm.saved_credits_counter("Americans"), None);
        assert_eq!(warm.displayed_credits_or_seed("Americans", 1000), 1000);
    }
}
