//! `TemporalClass`: the Chrono Legionnaire's erase beam (and the IFV's chrono
//! gunner weapon).
//!
//! Native owner: one `TemporalClass` (`operator new(0x50)`, vtable
//! `0x007F5180`) per Techno whose rookie weapon 0 warhead is `Temporal=`
//! (`TechnoClass::Init_Managers @ 0x006F4154..0x006F41BD`, `TechnoClass+0x274`
//! TemporalImUsing). The firer's Inviso shot reaches the Temporal arm of
//! `BulletClass::DetonateAtCoord` (`0x00469423..0x004694C6`), which calls
//! [`Simulation::temporal_initiate_warp`] on the bullet's target. The TARGET
//! owns the tick: each class's AI calls its chain head's `Update` (vtable
//! `+0x5C`) first (Unit `0x00736204`, Infantry `0x0051BB6E`, Aircraft
//! `0x00414BDB`, Building `0x0043FCF9`) and then, while warped, returns
//! before FootClass::AI or TechnoClass::AI_Update: none of its missions,
//! managers, repair, stance, deploy or animation work runs. VERA runs parts of
//! that AI in their own frame phases, and each consults
//! [`GameEntity::ai_frozen`]: idle actions, fear, deploy, building repair and
//! the AI's low-credit sale, depot service, spawn managers, boarding and
//! unloading, construction, facing and turrets, the sprite stage, engineer,
//! bridge-repair and C4 orders, gates, aircraft docks and bunker installs.
//! The head subtracts its own weapon's `Damage=` and every chained attacker's
//! from `WarpRemaining`, which the first attacker set to the target's
//! `Strength=` times ten; at zero the target is erased: `WarpAway=`, no
//! death, no survivors.
//!
//! State: the firer holds its link ([`TemporalState`]'s `link`, `+0x274`:
//! target `+0x28`, the chain's `+0x40` Prev and `+0x44` Next, `+0x48`
//! WarpRemaining); the target holds only the chain head (`head`, `+0x278`),
//! independently of the shared `+0x270` BeingWarpedOut byte. Attacker entity
//! ids stand for their TemporalClass. This module owns the chain links.
//!
//! Releases (`TemporalClass::LetGo @ 0x0071ABC0`): the attacker retargets
//! (`0x0071AF61`); a new warp's victim lets its own victim go (`0x0071B162`);
//! the attacker enters a new cell (the PerCellProcess tail `0x006F5090` at
//! `0x006F50B4`), enters idle mode (`TechnoClass::Enter_Idle_Mode @
//! 0x00709A54`, reached from the Unit and Infantry leaves through
//! `0x004D82D9` and from the Aircraft leaf only past its mission checks,
//! `0x00417782`; the Attack mission's idle exit after a Stop is one such
//! entry), expires (`0x0071AB7A`), changes house through CaptureManager
//! (`0x004723F3`), strays beyond `OpenToppedWarpDistance=` from an open
//! transport (`0x0071A841`), or leaves an IFV's gunner seat (`0x00746557`).
//! Nothing heals: the victim resumes at full health and a later attacker
//! starts again at `Strength * 10`.
//!
//! Scenario draws: none in the stock Temporal functions themselves
//! (InitiateWarp, CanWarpTarget, Update, SumChainDamage, LetGo, ClearLinkedList
//! and the pointer-expiry forward call no RNG). With the Phobos switch on, the
//! Temporal chain helper's `Temporal.ApplyMultiplier` read calls
//! `CalculateArmorMultipliers(..., realHit=false)` and draws one `RandomDouble`
//! per active restricted AttachEffect armor-multiplier chance (no delay or
//! HitAnim side effects). A warp's start can draw through the spawns it kills
//! and the captives it frees, its erase through the target's UnInit and the
//! attackers' idle selection.
//!
//! Evidence: control flow and ordering read from the disassembly at the
//! addresses cited here. Native execution, compared in the `native_` tests:
//! `tools/spatial_oracle/temporal_update.py` runs the original Update with
//! SumChainDamage, LetGo, ClearLinkedList, Sqrt_Approx and ftol (the step, the
//! chain sum and its depth cap, the erase test and its callees in order, the
//! no-target erase, the corrupt-head release, the open-topped release
//! boundary); `tools/spatial_oracle/temporal_initiate_warp.py` runs the
//! original InitiateWarp with CanWarpTarget, LetGo and Contact_With_Whom
//! (`Strength * 10` and its wrap, the insert after the head, the refusals, the
//! releases, the notices). Read, not executed: the per-class prologues and
//! the sparkle cadence, the pointer-expiry forward, the gunner hand-over and
//! the release sites. Retail data: `[ChronoBeam]
//! Temporal=yes` on `[NeutronRifle]` (8), `[NeutronRifleE]` (16) and the IFV's
//! `[CRNeutronRifle]` (5), all Inviso; `[General] WarpAway=`,
//! `ChronoSparkle1=`; `[CombatDamage] OpenToppedWarpDistance=`.
//!
//! RESIDUALS:
//! - `Mark(2)` at warp start and release (vtable `+0x124`) is presentation.
//!   A building's online latch and slot-anim freeze (`0x004521C0`/`0x00452210`)
//!   are `ObjectSubstrate::set_building_online_for_temporal`.
//! - House `+0x1FC`, set at a building's warp start (`0x0071B13A`), release
//!   (`0x0071AC49`, `0x0071AD17`) and erase (`0x0071AA60`), asks the House
//!   update for the Super passes (`0x004F92F6`, `0x004F92FD`). VERA tests a
//!   Super's online providers every frame (`superweapon`) and refreshes the
//!   grants at the erase; for the player house it also refreshes the
//!   building options and sidebar strips (`0x004F926C`), presentation.
//! - The online latch's readers VERA wires are Is_Operational, power drain,
//!   radar, the refinery's and an absorber's CanEnter (`0x0043C422`), the
//!   depot probe (`0x0043C7FB`), the Super hold pass (`0x0050B020`,
//!   `0x0050B04F`, in `superweapon`), and `ObjectTypeClass::FindFactory @
//!   0x005F7900`'s online argument where the player's sidebar darkens a
//!   cameo and a PRODUCE event looks for a factory (`production::can_build`).
//!   Building lifecycle callbacks also run HouseUpdateFactoryQueue509140:
//!   only-offline factories suspend a retained build with Suspend0, and a
//!   later real callback can resume its system hold. Forced promotion uses
//!   the shared held-start Resume owner. Temporal pause/release themselves
//!   make no queue callback: warp alone keeps producing, while release alone
//!   preserves a hold caused by another building's loss. Ares adds that
//!   callback (hooks `0x004521C8`, `0x00452218`), run at the next factory
//!   sweep. Fix Original Gameplay Bugs enables the same refresh.
//!   GoOffline/GoOnline's power switch remains separate from the freeze.
//!   Not wired:
//!   - `HouseClass::CanBuild`'s upgrade-prerequisite scan
//!     (`0x004F7DE6..0x004F7E4E`: an upgrade prerequisite counts only on an
//!     online, unsold host; plain prerequisites use the house counters),
//!     CheckDockArrayOccupancy (`0x0044E855`). Effect: an option enabled by a
//!     warped upgrade host
//!     stays available.
//!   - The sensor-range circle (`0x00456750`), presentation. The separate
//!     House4F92D2→Building4456D0 membership pass does honor the online latch:
//!     existing cameos may stay dark while new additions wait for release.
//!     `0x0044017E` reads660 for Tesla charging, not construction options.
//! - `WarpPerStep` (`+0x4C`, written each step, read by no sim function) and
//!   the `+0x2C` timer and `+0x38`/`+0x3C` fields (no writer) are not kept.
//! - An engineer turned away from a warped building (`0x00519EF2`) is not
//!   given `Set_Destination(0, 1)` and the scatter (`vtable+0x174`): VERA's
//!   adjacent capture simply waits and captures on release. The Selling arm
//!   before it (`0x00519EB2`) has no VERA state: a sale completes at once.
//! - `UnitClass::Receive_Radio` answers WANT_RIDE (`0x24`) with 0 while
//!   warped (`0x0073745C..0x00737473`); the message is dormant in stock YR
//!   and not represented.
//! - The cursor readers of `+0x270` (What_Action: Techno `0x006FFF07`,
//!   `0x007005CD`, `0x00700731`; Infantry `0x0051E59B`; Unit `0x00740165`,
//!   `0x007402CA`) belong to the app; the sim accepts an Attack order on a
//!   warped target that the native cursor would not offer, and fire
//!   admission drops it.
//! - Voxel animation and harvest-overlay frames keep stepping for a warped
//!   object; their native owners are not established (the sprite stage steps
//!   in TechnoClass::AI_Update at `0x006FAC4D` and holds).

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::attach_effect::{AttachEffectAnimOwners, update_phobos_attach_effects_temporal};
use crate::sim::combat::building_death_announcement;
use crate::sim::combat::gattling::gattling_update;
use crate::sim::combat::in_range::assign_target_fire_teardown;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_target_before;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::teleport_movement::process_teleport;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::unit_in_contact_war_factory;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar_jammer::remove_radar_jammer;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::AresChronoWarps;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::cost_of;
use crate::sim::world::dispatch_unit_lost_events;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::notify_house_under_attack;
use crate::sim::world::object_deselect;
use crate::sim::world::submit_under_attack_warning;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

/// `SumChainDamage @ 0x0071AB10` recurses while the depth is at most this
/// (`0x0071AB22 CMP EAX,0x32; JG`).
const CHAIN_DEPTH_LIMIT: i32 = 0x32;
/// Phobos `TemporalClass_GetWarpPerStep` (`Ext/Techno/Hooks.cpp:2298-2379`)
/// breaks before processing when its incremented helper count exceeds 50,
/// so a Phobos chain sums at most 50 helper links after the head.
const PHOBOS_TEMPORAL_HELPER_LIMIT: i32 = 50;
/// `AnimClass(type, coord, 0, 1, 0x600, 0, 0)` for WarpAway, the sparkles
/// and KillOccupants' assault anim.
const TEMPORAL_ANIM_DRAW_FLAGS: u32 = 0x600;
/// The sparkle's frame phase: `frame % 24 == 0` (`0x0073622F..0x0073623E`).
const SPARKLE_PERIOD_FRAMES: i32 = 24;
/// A Foot's sparkle sits 0x78 leptons east and south of its Location
/// (`0x00736274`, `0x00736280`).
const SPARKLE_OFFSET_LEPTONS: i32 = 0x78;
/// The ZAdjust of an anim at an occupied building's firing port
/// (`anim+0x100 = -200`): the Temporal port sparkle (`0x004404CF`) and
/// KillOccupants' assault anim (`0x004586C0`).
pub(crate) const PORT_ANIM_Z_ADJUST: i32 = -200;

/// One `TemporalClass`, owned by the attacker that fires it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemporalLink {
    /// `+0x28` the object being warped.
    target: Option<u64>,
    /// `+0x40` the attacker whose link precedes this one on the target.
    prev: Option<u64>,
    /// `+0x44` the attacker whose link follows.
    next: Option<u64>,
    /// `+0x48` the warp left; read on the chain head only.
    warp_remaining: i32,
}

/// An object's Temporal state: its own link when it fires a Temporal weapon,
/// and the head of the chain warping it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemporalState {
    /// `TechnoClass+0x274` TemporalImUsing.
    link: Option<Box<TemporalLink>>,
    /// `TechnoClass+0x278` TemporalTargetingMe: the chain head's attacker.
    head: Option<u64>,
}

const DEFAULT_TEMPORAL_STATE: TemporalState = TemporalState {
    link: None,
    head: None,
};

impl crate::util::sparse::SparseDefault for TemporalState {
    fn sparse_default() -> &'static Self {
        &DEFAULT_TEMPORAL_STATE
    }
}

impl TemporalState {
    /// Whether an erase chain currently targets this object (`Techno+278`).
    pub fn is_warped(&self) -> bool {
        self.head.is_some()
    }

    /// `TechnoClass+0x278`: the attacker heading the chain warping this
    /// object.
    pub fn chain_head(&self) -> Option<u64> {
        self.head
    }

    /// `vtable+0x1DC` (`0x0070C5D0`): a link that holds a target.
    pub fn is_warping_someone(&self) -> bool {
        self.warp_target().is_some()
    }

    /// The object this one is warping.
    pub fn warp_target(&self) -> Option<u64> {
        self.link.as_ref().and_then(|link| link.target)
    }

    /// `TechnoClass+0x274` is set.
    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }

    /// `TemporalClass+0x48 WarpRemaining` on this object's own link.
    pub fn warp_remaining(&self) -> Option<i32> {
        self.link.as_ref().map(|link| link.warp_remaining)
    }

    /// Every object id this state names, for the snapshot reference check.
    pub(crate) fn references(&self) -> impl Iterator<Item = u64> + '_ {
        self.head.into_iter().chain(
            self.link
                .iter()
                .flat_map(|link| link.target.into_iter().chain(link.prev).chain(link.next)),
        )
    }

    /// A target warped by `head`, for fixtures outside this module.
    #[cfg(any(test, feature = "test-support"))]
    pub fn warped_by_for_test(head: u64) -> Self {
        Self {
            link: None,
            head: Some(head),
        }
    }
}

impl GameEntity {
    /// Stamp the coherent normal Temporal fixture through both state owners.
    /// Native ClearLinkedList's exceptional still-offline state is configured
    /// independently with the building power owner's fixture hook.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_temporal_for_test(
        &mut self,
        status: &mut crate::sim::entity_store::HotStatus,
        state: TemporalState,
    ) {
        let _ = self.note_names();
        self.set_temporal(state);
        status.set_warped_out_for_test(self.temporal().is_warped());
        self.set_building_online_for_test(!self.temporal().is_warped());
    }

    /// The frozen branch of every class's AI while the object is warped
    /// out: the leaf returns (Unit `0x0073635A`, Infantry `0x0051BC17`,
    /// Aircraft `0x00414D2B`, Building `0x0043FD14` -> `0x0044057A`) before
    /// FootClass::AI (`0x0073647B`, `0x0051BC9F`, `0x00414DA3`) or
    /// TechnoClass::AI_Update (`0x0043FE56`), so none of its missions,
    /// managers, repair, stance, deploy or animation work runs. VERA runs
    /// parts of that AI in their own frame phases; each consults this. The
    /// Unit (7362FB) and Aircraft (414CCC) also hold while warping in under
    /// an erase head. Infantry (51BBD1) tests only the shared +270 byte.
    #[inline]
    pub fn ai_frozen(&self, status: crate::sim::entity_store::HotStatus) -> bool {
        status.is_warped_out()
            || self.seldom.warp_in_extra_delay.get() > 0
            || (matches!(
                self.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            ) && self.temporal().chain_head().is_some()
                && self.is_warping_in())
    }

    /// The native class visits the erase head even after +270 clears. A quiet
    /// turn may skip this prologue only when it has no warp work at all.
    #[inline]
    pub(crate) fn needs_warp_ai(&self, status: crate::sim::entity_store::HotStatus) -> bool {
        self.temporal().chain_head().is_some()
            || status.is_warped_out()
            || self.seldom.warp_in_extra_delay.get() > 0
            || self.is_warping_in()
    }

    /// `TechnoClass+0x271` (vtable `+0x1D8`, `0x0070C5C0`): the teleport's
    /// warp-in.
    #[inline]
    pub fn is_warping_in(&self) -> bool {
        self.teleport_state()
            .is_some_and(|teleport| teleport.warp_in_active())
            || self.chrono_warp().is_some_and(|warp| warp.warping_in())
    }
}

/// `TechnoClass::Init_Managers @ 0x006F4154..0x006F41BD`: a link for every
/// class whose rookie `GetWeapon(0)` warhead is Temporal (the managers are
/// built before a map reader sets veterancy, as for the CaptureManager).
pub(crate) fn init_temporal(object_type: &ObjectType, rules: &RuleSet) -> TemporalState {
    let temporal = crate::sim::combat::combat_weapon::weapon_for_index(object_type, 0, 0)
        .and_then(|record| record.weapon_id)
        .and_then(|weapon_name| rules.weapon(weapon_name))
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_some_and(|warhead| warhead.temporal);
    TemporalState {
        link: temporal.then(Box::<TemporalLink>::default),
        head: None,
    }
}

/// The bullet's target as the Temporal arm reads it (`bullet+0x10C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TemporalShotTarget {
    /// No target: the arm ends before InitiateWarp.
    None,
    /// A cell: InitiateWarp runs with no Techno, which only drops the
    /// firer's current victim.
    Cell,
    /// A Techno.
    Object(u64),
}

impl Simulation {
    fn temporal_link(substrate: &ObjectSubstrate, attacker: u64) -> Option<&TemporalLink> {
        substrate
            .entities
            .get(attacker)
            .and_then(|entity| entity.temporal().link.as_deref())
    }

    /// The Temporal arm of `BulletClass::DetonateAtCoord` (`0x00469423..
    /// 0x004694C6`): no firer or no target ends it; a Foot outside the ground
    /// layer is not warped (`0x0046946C`, InWhichLayer `!= 2`); a Unit in a
    /// Tank Bunker hands the firer its bunker, which the firer retargets and
    /// warps instead (`0x0046946B..0x004694A5`). The layer is the Foot's
    /// locomotor answer ([`entity_layer`]): an aircraft taking off or landing
    /// below two levels already answers Top, so it is not warped.
    ///
    /// RESIDUAL: `0x004694C1` calls through `+0x274` with no null test, so a
    /// Temporal warhead on a firer without a link would crash natively; no
    /// stock firer lacks one, and VERA does nothing.
    ///
    /// [`entity_layer`]: crate::sim::world::entity_layer
    pub(crate) fn temporal_detonation(
        &mut self,
        firer: u64,
        target: TemporalShotTarget,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.substrate.entities.contains(firer) {
            return;
        }
        let victim = match target {
            TemporalShotTarget::None => return,
            TemporalShotTarget::Cell => None,
            TemporalShotTarget::Object(id) => {
                let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
                    return;
                };
                let foot = matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                );
                if foot {
                    use crate::sim::world::display_layers::DisplayLayer;
                    let layer = crate::sim::world::entity_layer(
                        entity,
                        status,
                        self.map.resolved_terrain.as_ref(),
                        Some((rules, &self.interner)),
                    );
                    // Ares 3.0 BulletClass_DetonateAt_CanTemporalTarget
                    // (1005C600, hook 0x469467) also warps a Foot in the Air
                    // or Top layer.
                    let warpable_layer = layer == DisplayLayer::GROUND
                        || rules.ares()
                            && (layer == DisplayLayer::AIR || layer == DisplayLayer::TOP);
                    if !warpable_layer {
                        return;
                    }
                }
                match entity.bunker.link().installed_in() {
                    Some(bunker) if entity.category() == EntityCategory::Unit => {
                        // vtable +0x3C8 Assign_Target(bunker) on the firer.
                        let requested = Some(crate::sim::combat::TargetKind::Entity(bunker));
                        let before = module_target_before(
                            &self.substrate.entities,
                            &self.trigger_runtime,
                            firer,
                        );
                        let stored = crate::sim::mission::concrete_effects::assign_target_stored(
                            &self.substrate.entities,
                            self.terrain_objects.objects(),
                            firer,
                            requested,
                            Some((rules, &self.interner)),
                        );
                        if let Some(firer_mission) = self.substrate.entities.mission(firer)
                            && let Some((firer_entity, attack_target, passive_scan)) = self
                                .substrate
                                .entities
                                .get_mut_with_target_and_passive_scan(firer)
                            && crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                                firer_entity,
                                firer_mission,
                                attack_target,
                                passive_scan,
                                requested,
                                stored,
                                rules.ares_form(),
                                rules.keeps_interrupted_burst(),
                            )
                        {
                            assign_target_fire_teardown(&self.substrate.occupancy, &mut self.substrate.entities, &self.interner, &self.terrain_objects, &self.house_alliances, self.map.resolved_terrain.as_ref(), self.map.overlay_grid.as_ref(), self.session.binary_frame(), firer, rules, registry);
                        }
                        // Wasm module `TargetChanged` (`ext_modules::control`).
                        if let Some(event) = ModuleEvent::target_changed(
                            &self.trigger_runtime,
                            &self.substrate.entities,
                            firer,
                            before,
                        ) {
                            self.raise_module_event(rules, effects, event);
                        }
                        Some(bunker)
                    }
                    _ => Some(id),
                }
            }
        };
        if Self::temporal_link(&self.substrate, firer).is_none() {
            return;
        }
        self.temporal_initiate_warp(firer, victim, rules, registry, effects);
    }

    /// InitiateWarp's opening (`0x0071AF2F..0x0071AF48`): Kill_All_Spawns
    /// (`0x006B7100`) and CaptureManager FreeAll on the target.
    fn temporal_free_target(
        &mut self,
        target: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if self.substrate.spawn_manager(target).is_some() {
            crate::sim::spawn_manager::kill_all_spawns_with_context(
                self,
                target,
                UninitContext::new(rules).with_effects(effects),
            );
        }
        if self
            .substrate
            .entities
            .get(target)
            .is_some_and(|entity| entity.capture_manager().is_some())
        {
            self.free_all_captures(target, rules, registry, effects);
        }
    }

    /// `TemporalClass::InitiateWarp @ 0x0071AF20`.
    pub(crate) fn temporal_initiate_warp(
        &mut self,
        attacker: u64,
        target: Option<u64>,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        // 0x0071AF2F..0x0071AF48: the target's spawns die and its captives
        // go free before anything else is decided. Ares
        // TemporalClass_Fire_UnwarpableA (hook 0x71AF2B) skips this to
        // 0x71AF4D and does it once the target proves warpable (below).
        if !ares && let Some(target) = target {
            self.temporal_free_target(target, rules, registry, effects);
        }
        // 0x0071AF4D..0x0071AF61: the attacker drops its previous victim.
        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            attacker,
            rules.refreshes_temporal_factories(),
        );
        let Some(target) = target else {
            return;
        };
        if !can_warp_target(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.ares_chrono_warps,
            self.session.binary_frame(),
            target,
            rules,
        ) {
            return;
        }
        // Ares TemporalClass_Fire_PrismForwardAndWarpable (10016BD0, hook
        // 0x71AF76): the warpable target's spawns die and its captives go
        // free, and a building leaves its Prism network.
        if ares {
            self.temporal_free_target(target, rules, registry, effects);
            self.substrate.ares_prism_remove_from_network(target, true);
        }
        // 0x0071AF76..0x0071AF81: an attacker being warped cannot start.
        if self
            .substrate
            .entities
            .get(attacker)
            .is_none_or(|entity| entity.temporal().head.is_some())
        {
            return;
        }
        let Some((existing_head, strength)) = self.substrate.entities.get(target).map(|entity| {
            (
                entity.temporal().head,
                self.object_type(entity.type_ref(), rules)
                    .map_or(0, |object| object.strength),
            )
        }) else {
            return;
        };
        if let Some(link) = self.substrate.temporal_link_mut(attacker) {
            link.target = Some(target);
        }
        match existing_head {
            None => {
                // 0x0071AF98..0x0071AFB9: the first attacker heads the chain
                // with Strength * 10 (`LEA x5; SHL 1`).
                let warp = strength.wrapping_mul(10);
                let warp = if ares {
                    ares_health_factor_warp(
                        &self.substrate.entities,
                        &self.interner,
                        attacker,
                        target,
                        strength,
                        warp,
                        rules,
                    )
                } else {
                    warp
                };
                self.substrate.set_temporal_head(target, attacker);
                if let Some(link) = self.substrate.temporal_link_mut(attacker) {
                    link.warp_remaining = warp;
                }
                temporal_warp_start_notice(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    target,
                    rules,
                    effects,
                );
                // Its House Tag walk runs before the warp goes on.
                self.apply_call_follow_ups(rules, effects);
            }
            Some(head) => {
                // 0x0071B0D1..0x0071B0E4: insert right after the head.
                let head_next =
                    Self::temporal_link(&self.substrate, head).and_then(|link| link.next);
                if let Some(link) = self.substrate.temporal_link_mut(attacker) {
                    link.prev = Some(head);
                    link.next = head_next;
                }
                if let Some(link) = self.substrate.temporal_link_mut(head) {
                    link.next = Some(attacker);
                }
                if let Some(next) = head_next
                    && let Some(link) = self.substrate.temporal_link_mut(next)
                {
                    link.prev = Some(attacker);
                }
            }
        }
        // 71B0EA also reasserts +270 when another firer joins an existing
        // head after Teleport state 2 has cleared the byte.
        if let Some(status) = self.substrate.entities.status_mut(target) {
            status.enter_warp_out();
        }
        // 0x0071B0FC..0x0071B10B: a gattling victim winds down one tick.
        if self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| self.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.is_gattling)
        {
            gattling_update(
                &mut self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.super_weapons,
                target,
                rules,
                1,
                effects,
            );
        }
        // 0x0071B110..0x0071B13A: a building marks its House's power, then
        // forces its independent online latch off and freezes its slot anims
        // (`0x004521C0`), then marks the House's Super passes.
        if let Some(owner) = self.substrate.entities.get(target).and_then(|entity| {
            (entity.category() == EntityCategory::Structure).then_some(entity.owner())
        }) {
            Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false); //71B126, before release
            self.substrate.set_building_online_for_temporal(
                target,
                false,
                rules.refreshes_temporal_factories(),
            );
            self.houses.request_house_tech_tree_recheck(owner); //71B13A
        }
        // 0x0071B14E..0x0071B162: a victim that was itself warping lets go.
        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            target,
            rules.refreshes_temporal_factories(),
        );
        // 0x0071B167..0x0071B175: with a current House (`0x00A83D4C`), the
        // victim's Deselect (vt+0x150, `ObjectClass::Deselect`).
        if self.session.current_house().is_some() {
            object_deselect(
                &mut self.substrate.entities,
                &mut self.lifecycle_outputs,
                target,
            );
        }
    }
}

/// The first attacker's notice (`0x0071AFBC..0x0071B0CF`): a harvester
/// raises the ore-miner alert (`CreateRadarEvent(4)` and the EVA, both
/// gated on the player's own house, which the app applies); a building
/// that is not `Insignificant=` and not a 1x1 undeployer (`vtable+0x80`,
/// `0x00465D40`, as on the damage path) notifies its house it is under
/// attack (`0x0071B0CA`), whose call ends by raising event 6 on that
/// House's Tags, left for the caller
/// ([`notify_house_under_attack`]).
fn temporal_warp_start_notice(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    target: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = entities.get(target) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let notify_house = match entity.category() {
        EntityCategory::Unit if object.harvester => false,
        EntityCategory::Structure if !object.insignificant && !object.is_1x1_with_undeploy() => {
            // HouseNotify owns the deployed-miner subtype.
            true
        }
        _ => return,
    };
    // The radar cell is the victim's GetCoords (vt+0x48): a building's
    // foundation centre (`0x00447AC0`; NotifyUnderAttack `0x004F94AE`,
    // `0x004F950E`, `0x004F956A`).
    let Some((rx, ry, _, _)) = crate::sim::combat::resolve_target_coords(
        &crate::sim::combat::TargetKind::Entity(target),
        entities,
        terrain_objects,
        terrain,
    ) else {
        return;
    };
    let event = crate::sim::combat::UnderAttackEvent {
        rx,
        ry,
        owner: entity.owner(),
        victim_type: entity.type_ref(),
        own_alert: true,
        line: if notify_house {
            crate::sim::combat::UnderAttackLine::House { allies: true }
        } else {
            crate::sim::combat::UnderAttackLine::OreMiner
        },
    };
    if notify_house {
        notify_house_under_attack(
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            event,
            rules,
            effects,
        );
        return;
    }
    // Temporal71B04C/71B05F's harvester branch calls radar/EVA directly, with
    // no House Tags, and also completes before returning to the warp.
    submit_under_attack_warning(
        entities,
        interner,
        session,
        fog,
        alliances,
        &mut *sounds,
        houses,
        terrain,
        super_weapons,
        event,
        rules,
        effects,
    );
}

/// `TemporalClass::CanWarpTarget @ 0x0071AE50`: a `Warpable=` type, not
/// under the Iron Curtain or a Force Shield (vtable `+0x160`), and not a
/// Unit still standing in its war factory
/// ([`unit_in_contact_war_factory`]).
///
/// Installed Ares replaces the body (hook `0x71AE50`,
/// TechnoExt::CanWarpTarget `1004F300`): the target must also lack the
/// `UNWARPABLE` rank ability, a building must not be AboutToChronoshift
/// (registered with an Ares ChronoWarp), and only a Unit in a war factory
/// that is not Naval stays (GetWarFactoryOf `10045580`, excludeNaval).
fn can_warp_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    ares_chrono_warps: &AresChronoWarps,
    binary_frame: u32,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(target) else {
        return false;
    };
    // `Warpable=` and Ares' rank `UNWARPABLE` (both refuse before
    // anything else is written), or a module's `ImmunityFlags` bit 4.
    let object = interner.object_type(entity.type_ref(), rules);
    let unwarpable = object.is_none_or(|object| {
        !object.warpable
            || (rules.ares_form()
                && object
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.unwarpable(entity.veterancy.raw())))
    });
    if entity.module_immune(
        crate::sim::ext_modules::modifiers::Immunity::Chrono,
        unwarpable,
    ) {
        return false;
    }
    if crate::sim::superweapon::invulnerability::is_invulnerable(
        entity.invulnerability(),
        binary_frame,
    ) {
        return false;
    }
    if rules.ares_form() {
        if ares_chrono_warps.about_to_chronoshift(target) {
            return false;
        }
        let naval_factory = entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|contact| entities.get(contact))
            .and_then(|factory| interner.object_type(factory.type_ref(), rules))
            .is_some_and(|factory| factory.naval);
        if naval_factory {
            return true;
        }
    }
    !unit_in_contact_war_factory(occupancy, entities, interner, target, rules)
}

impl Simulation {
    /// `TemporalClass::Update @ 0x0071A760`, run for `head` by its target.
    fn temporal_update_head(
        &mut self,
        head: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        // The head's link as this update read it: the release and warp below
        // rewrite it through `&mut self`.
        let Some(link) = Self::temporal_link(&self.substrate, head).copied() else {
            return;
        };
        // 0x0071A76B..0x0071A790: a head with a predecessor releases everyone.
        if let Some(target) = link.target
            && link.prev.is_some()
            && self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.temporal().head == Some(head))
        {
            self.substrate.clear_temporal_target(target);
            temporal_clear_linked_list(&mut self.substrate, head, rules, effects);
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        // 0x0071A79D..0x0071A846: from an open transport, a target beyond
        // OpenToppedWarpDistance cells lets go (a Chrono Legionnaire riding
        // a Battle Fortress that drives off).
        if let Some(target) = link.target
            && in_open_transport(&self.substrate.entities, head)
            && let (Some(owner), Some(victim)) = (
                anim_owner_coords(
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    head,
                ),
                anim_owner_coords(
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    target,
                ),
            )
        {
            let distance = crate::util::native_x87::distance_3d_leptons(
                [victim.x, victim.y, victim.z],
                [owner.x, owner.y, owner.z],
            );
            if distance
                > rules
                    .combat_damage
                    .open_topped_warp_distance
                    .wrapping_mul(256)
            {
                Self::temporal_let_go(
                    &mut self.substrate,
                    &mut self.houses,
                    &mut self.power_states,
                    head,
                    rules.refreshes_temporal_factories(),
                );
                return;
            }
        }
        // A temporal attack interrupts radar jamming and can hide
        // selected effect animations until the target resumes activity.
        if rules.ares_form()
            && let Some(target) = link.target
        {
            remove_radar_jammer(&mut self.substrate.entities, &mut self.power_states, target);
        }
        if rules.ares()
            && let Some(target) = link.target
            && let Some(victim) = self.substrate.entities.get_mut(target)
        {
            for anim in victim.take_temporal_effect_anims(rules, &self.interner) {
                self.destroy_anim_with_context(anim, rules);
            }
        }
        // 0x0071A84E..0x0071A88A: the chain first, then the head's own weapon.
        let chain = link.next.map_or(0, |next| {
            if rules.phobos() {
                let scope_depth = self.object_placement_scope_depth();
                let mut owners = TemporalChainOwners {
                    object_placement_scope_depth: scope_depth,
                    substrate: &mut self.substrate,
                    interner: &mut self.interner,
                    terrain_objects: &mut self.terrain_objects,
                    ore_growth_config: &self.ore_growth_config,
                    ore_growth_state: &mut self.ore_growth_state,
                    session: &self.session,
                    rng: &mut self.scenario_rng,
                    native_unique_ids: &mut self.native_unique_ids,
                    alliances: &self.house_alliances,
                    lifecycle_test_events: &mut self.lifecycle_test_events,
                    sounds: &mut self.sound_events,
                    projectiles: &mut self.projectiles,
                    waves: &mut self.waves,
                    houses: &self.houses,
                    resolved_terrain: &mut self.map.resolved_terrain,
                    shared_cell_dummy: &self.map.shared_cell_dummy,
                    overlay_grid: &mut self.map.overlay_grid,
                    smudge_grid_slot: &mut self.map.smudge_grid,
                    dirty_cells: &mut self.dirty_cells,
                    alpha_shapes: &mut self.alpha_shapes,
                };
                phobos_temporal_chain_damage(&mut owners, next, rules)
            } else {
                temporal_chain_damage(&self.substrate, &self.interner, next, 1, rules)
            }
        });
        let damage = temporal_owner_damage(&self.substrate.entities, &self.interner, head, rules);
        let remaining = link.warp_remaining.wrapping_sub(damage.wrapping_add(chain));
        if let Some(stored) = self.substrate.temporal_link_mut(head) {
            stored.warp_remaining = remaining;
        }
        // Phobos TemporalClass_AI hooks 71A88D after the remaining write;
        // early releases above never visit this target's shield.
        if let Some(target) = link.target {
            crate::sim::shield::enter_temporal(
                &mut self.substrate,
                target,
                self.session.binary_frame() as i32,
            );
            let scope_depth = self.object_placement_scope_depth();
            update_phobos_attach_effects_temporal(
                target,
                rules,
                &mut AttachEffectAnimOwners {
                    object_placement_scope_depth: scope_depth,
                    substrate: &mut self.substrate,
                    interner: &mut self.interner,
                    building_upgrade_art_names: &self.building_upgrade_art_names,
                    terrain_objects: &mut self.terrain_objects,
                    ore_growth_config: &self.ore_growth_config,
                    ore_growth_state: &mut self.ore_growth_state,
                    houses: &self.houses,
                    session: &self.session,
                    rng: &mut self.scenario_rng,
                    native_unique_ids: &mut self.native_unique_ids,
                    fog: &mut self.fog,
                    lifecycle_test_events: &mut self.lifecycle_test_events,
                    sounds: &mut self.sound_events,
                    projectiles: &mut self.projectiles,
                    waves: &mut self.waves,
                    expiry_listeners: &mut self.expiry_listeners,
                    resolved_terrain: &mut self.map.resolved_terrain,
                    shared_cell_dummy: &self.map.shared_cell_dummy,
                    overlay_grid: &mut self.map.overlay_grid,
                    smudge_grid_slot: &mut self.map.smudge_grid,
                    dirty_cells: &mut self.dirty_cells,
                    power_states: &self.power_states,
                    alpha_shapes: &mut self.alpha_shapes,
                },
            );
        }
        if remaining > 0 {
            return;
        }
        self.temporal_erase(head, link.target, rules, registry, effects);
    }
}

/// `SumChainDamage @ 0x0071AB10`: this attacker's damage plus the chain
/// below it, recursing while the depth is at most [`CHAIN_DEPTH_LIMIT`].
fn temporal_chain_damage(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    attacker: u64,
    depth: i32,
    rules: &RuleSet,
) -> i32 {
    let rest = match Simulation::temporal_link(substrate, attacker).and_then(|link| link.next) {
        Some(next) if depth <= CHAIN_DEPTH_LIMIT => {
            temporal_chain_damage(substrate, interner, next, depth.wrapping_add(1), rules)
        }
        _ => 0,
    };
    temporal_owner_damage(&substrate.entities, interner, attacker, rules).wrapping_add(rest)
}

/// The owners the Phobos Temporal chain helper uses: the restricted AttachEffect
/// armor read creates and changes animation state, so the helper takes those
/// owners together rather than the whole simulation.
struct TemporalChainOwners<'a> {
    object_placement_scope_depth: u32,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a mut StringInterner,
    terrain_objects: &'a mut TerrainObjectStore,
    ore_growth_config: &'a OreGrowthConfig,
    ore_growth_state: &'a mut OreGrowthState,
    session: &'a ScenarioSession,
    rng: &'a mut SimRng,
    native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    alliances: &'a HouseAlliances,
    lifecycle_test_events: &'a mut LifecycleTestEvents,
    sounds: &'a mut FrameChannel<SimSoundEvent>,
    projectiles: &'a mut ProjectileStore,
    waves: &'a mut WaveStore,
    houses: &'a Houses,
    resolved_terrain: &'a mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &'a SharedCellDummy,
    overlay_grid: &'a mut Option<OverlayGrid>,
    smudge_grid_slot: &'a mut Option<SmudgeGrid>,
    dirty_cells: &'a mut DirtyCells,
    alpha_shapes: &'a mut AlphaShapes,
}

/// The Phobos `TemporalClass_GetWarpPerStep` restricted-effect armor read
/// (`Ext/Techno/Hooks.cpp:2298-2379`, `CalculateArmorMultipliers` default
/// `realHit=false`): it consumes the per-effect chance draws but does not
/// restart armor-multiplier delays or spawn HitAnims.
fn temporal_armor_multiplier(
    owners: &mut TemporalChainOwners<'_>,
    target_id: u64,
    warhead: &WarheadType,
    source_house: Option<crate::sim::intern::InternedId>,
    rules: &RuleSet,
) -> f64 {
    let warhead_id = owners.interner.intern(warhead.id.as_str());
    crate::sim::attach_effect::attach_effect_armor_multiplier(
        owners.object_placement_scope_depth,
        owners.substrate,
        owners.interner,
        owners.terrain_objects,
        owners.ore_growth_config,
        owners.ore_growth_state,
        owners.session,
        owners.rng,
        owners.native_unique_ids,
        owners.alliances,
        owners.lifecycle_test_events,
        owners.sounds,
        owners.projectiles,
        owners.waves,
        owners.houses,
        owners.resolved_terrain,
        owners.shared_cell_dummy,
        owners.overlay_grid,
        owners.smudge_grid_slot,
        owners.dirty_cells,
        owners.alpha_shapes,
        target_id,
        Some(warhead_id),
        source_house,
        rules,
        false,
    )
}

/// Phobos replaces `SumChainDamage @ 0x0071AB10` with
/// `TemporalClass_GetWarpPerStep` (`Ext/Techno/Hooks.cpp:2298-2379`).
/// Native `TemporalClass::Update @ 0x0071A84E` passes the head's `next`
/// (`+0x44`) and count 1; the hook checks `helperCount > 50` before
/// incrementing, so it processes at most 50 helper links and never the
/// head. The head's own raw weapon damage stays at `0x0071A876..0x0071A88A`.
fn phobos_temporal_chain_damage(
    owners: &mut TemporalChainOwners<'_>,
    first_helper: u64,
    rules: &RuleSet,
) -> i32 {
    let first_source_house = owners
        .substrate
        .entities
        .get(first_helper)
        .map(GameEntity::owner);
    let mut current = Some(first_helper);
    let mut helper_count = 1_i32;
    let mut sum = 0_i32;
    while let Some(attacker) = current {
        if helper_count > PHOBOS_TEMPORAL_HELPER_LIMIT {
            break;
        }
        helper_count += 1;
        let Some(link) = Simulation::temporal_link(&owners.substrate, attacker).copied() else {
            break;
        };
        current = link.next;
        let Some(weapon) = temporal_owner_weapon(
            &owners.substrate.entities,
            &owners.interner,
            attacker,
            rules,
            true,
        ) else {
            continue;
        };
        let mut warp_per_step = weapon.damage;
        let Some(warhead) = weapon
            .warhead
            .as_deref()
            .and_then(|name| rules.warhead(name))
        else {
            sum = sum.wrapping_add(warp_per_step);
            continue;
        };
        let apply_multiplier = warhead
            .temporal_apply_multiplier()
            .unwrap_or(rules.combat_damage.temporal_apply_multiplier);
        let apply_versus = warhead
            .temporal_apply_versus()
            .unwrap_or(rules.combat_damage.temporal_apply_versus);
        if apply_multiplier && let Some(owner) = owners.substrate.entities.get(attacker) {
            let firepower = crate::sim::combat::crit::current_firepower_multiplier(
                &owners.substrate.entities,
                &owners.interner,
                &owners.houses,
                rules,
                owner,
            );
            warp_per_step = crate::sim::attach_effect::scale_i32(warp_per_step, firepower);
        }
        if warp_per_step > 0
            && let Some(target_id) = link.target
        {
            let target_facts = owners.substrate.entities.get(target_id).and_then(|target| {
                owners
                    .interner
                    .object_type(target.type_ref(), rules)
                    .map(|object| {
                        (
                            target.category(),
                            target.is_deployed(),
                            crate::sim::infantry::is_prone_for_damage(target),
                            object.armor_id(),
                        )
                    })
            });
            if let Some((category, deployed, prone, armor_id)) = target_facts {
                let mut multiplier = 1.0_f64;
                if apply_multiplier {
                    let ae_armor = temporal_armor_multiplier(
                        owners,
                        target_id,
                        warhead,
                        first_source_house,
                        rules,
                    );
                    let armor = crate::sim::combat::current_armor_multiplier(
                        &owners.substrate.entities,
                        &owners.interner,
                        &owners.houses,
                        rules,
                        target_id,
                        ae_armor,
                    );
                    multiplier /= armor;
                }
                if apply_versus {
                    if category == EntityCategory::Infantry {
                        if deployed {
                            multiplier *= warhead.phobos_damage_deployed();
                        } else if prone {
                            multiplier *= warhead.prone_damage_f64;
                        }
                    }
                    warp_per_step = crate::sim::combat::damage::kernel::apply_warhead_damage(
                        warp_per_step,
                        warhead.cell_spread_f64,
                        warhead.percent_at_max_f64,
                        warhead.interaction(armor_id).multiplier(),
                        0,
                        owners.session.no_damage(),
                        rules.combat_damage.max_damage,
                    );
                }
                warp_per_step = crate::sim::attach_effect::scale_i32(warp_per_step, multiplier);
            }
        }
        sum = sum.wrapping_add(warp_per_step);
    }
    sum
}

/// The owner's current weapon (`Owner->SelectWeapon(0)` -> `GetWeapon`), or
/// Ares's warp weapon slot when `ares_warp_slot` is requested by the Phobos
/// chain hook (`AresHelper::CanUseAres ? WeaponIndex_Warp : SelectWeapon(0)`).
fn temporal_owner_weapon<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    attacker: u64,
    rules: &'r RuleSet,
    ares_warp_slot: bool,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    if ares_warp_slot && rules.ares() {
        return ares_warp_weapon(entities, interner, attacker, rules);
    }
    let (entity, hot) = entities.get_with_hot(attacker)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let facts = crate::sim::combat::combat_weapon::attacker_facts(entity, hot.mission(), object);
    let index = crate::sim::combat::combat_weapon::what_weapon_should_i_use(
        rules,
        object,
        &facts,
        None,
        |index| {
            crate::sim::combat::combat_weapon::get_weapon(
                entity, object, index, entities, rules, interner,
            )
        },
    );
    crate::sim::combat::combat_weapon::get_weapon(entity, object, index, entities, rules, interner)
}

/// `Owner->GetWeapon(Owner->SelectWeapon(0))->Damage` (vtable `+0x2E4`
/// then `+0x3F8`, `0x0071A860..0x0071A87B`): the current weapon's raw
/// `Damage=`, the elite weapon when elite, with no firepower bonus, armor
/// or Verses.
fn temporal_owner_damage(
    entities: &EntityStore,
    interner: &StringInterner,
    attacker: u64,
    rules: &RuleSet,
) -> i32 {
    temporal_owner_weapon(entities, interner, attacker, rules, false)
        .map_or(0, |weapon| weapon.damage)
}

/// `TechnoClass+0x82` InOpenTransport: inside an `OpenTopped=` transport.
fn in_open_transport(entities: &EntityStore, attacker: u64) -> bool {
    entities
        .get(attacker)
        .is_some_and(|entity| entity.passenger_role().in_open_transport())
}

impl Simulation {
    /// The erase (`0x0071A895..0x0071AB02`).
    fn temporal_erase(
        &mut self,
        head: u64,
        target: Option<u64>,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        let Some(target) = target.filter(|&target| self.substrate.entities.contains(target)) else {
            // 0x0071A895..0x0071A8B5: no target — clear and idle; then the
            // `0x0071A90E` retest jumps to the common tail, which clears and
            // idles again (`0x0071AAE7..0x0071AB02`).
            self.substrate.temporal_clear_fields(head);
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate.temporal_clear_fields(head);
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        };
        // 0x0071A8BD..0x0071A909: WarpAway at the target's Location. Ares
        // TemporalClass_Update_WarpAway (10053CE0, hook 0x71A900) takes the
        // warp weapon's `Temporal.WarpAway=` first.
        let warp_combat = if ares {
            ares_warp_warhead(&self.substrate.entities, &self.interner, head, rules)
                .and_then(WarheadType::ares_combat)
        } else {
            None
        };
        // Phobos `TechnoTypeExt::WarpAway` overrides Ares' warhead anim.
        let type_warp_away = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .and_then(|object| object.warp_away_anims(rules))
            .map(|list| {
                let index = self
                    .scenario_rng
                    .next_range_u32_inclusive(0, list.len() as u32 - 1)
                    as usize;
                list[index].clone()
            });
        let warp_away = match type_warp_away {
            Some(name) => Some(name),
            None => match warp_combat {
                Some(combat) => combat
                    .temporal_warp_away(&rules.general.warp_away.name)
                    .map(str::to_owned),
                None => Some(rules.general.warp_away.name.clone()),
            },
        };
        if let Some(entity) = self.substrate.entities.get(target)
            && let Some(warp_away) = warp_away.as_deref()
        {
            let location = location_coord(entity);
            spawn_once_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                warp_away,
                location,
                None,
                rules,
                Some(&self.houses),
            );
        }
        // 0x0071A917..0x0071A978: a Trainable attacker gains
        // `VeterancyStruct::Add(ownerCost, targetCost)` here, and again in
        // Record_The_Kill below. Ares TemporalClass_Update_Erase (1004BBC0)
        // replaces the whole block (to 0x71A97D): no gain here, and the
        // warp weapon's `UnitLost.Suppress=` silences the loss below.
        let unit_lost_suppressed = if ares {
            warp_combat.is_some_and(|combat| combat.unit_lost_suppress())
        } else {
            // NPATCH (NPExt bug-fix changelog item 7, issue #2942): native
            // pays both — this arm has no alliance gate, so friendly victims
            // still pay, and enemy victims pay twice. Skipping it leaves the
            // single, alliance-gated Record_The_Kill award as the whole
            // payment.
            if !rules.pays_temporal_erase_once() {
                temporal_veterancy(
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    head,
                    target,
                    rules,
                );
            }
            false
        };
        let Some(category) = self
            .substrate
            .entities
            .get(target)
            .map(|entity| entity.category())
        else {
            return;
        };
        if category == EntityCategory::Structure {
            // Ares 3.0 100177B0 (hook 0x71A995): an erased last tunnel
            // entrance kills its owner's network, credited to the eraser
            // (`sim::ares_tunnel`).
            if ares {
                self.ares_kill_tunnel_feet_if_last(
                    target,
                    Some(head),
                    UninitContext::new(rules).with_effects(effects),
                );
            }
            // Temporal71A9A0..71A9A7: only positive true Occupants count
            // calls KillOccupants(NULL), ahead of Cargo disposal/bunker release.
            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.passenger_role().occupants().count() > 0)
            {
                crate::sim::passenger::garrison_eject::kill_building_occupants(
                    self,
                    target,
                    None,
                    UninitContext::new(rules).with_effects(effects),
                );
            }
            // TemporalClass::Update (0x0071A9AC..0x0071A9DC) scalar-deletes Cargo
            // before the parent's kill/UnInit. This private erase runs inside
            // the admitted live object pass, whose active GameState is 1.
            self.scalar_delete_building_cargo(
                target,
                UninitContext::new(rules).with_effects(effects),
                1,
            );
            // 0x0071A9EE..0x0071AA15: a Tank Bunker releases its occupant
            // (`0x004593A0`) after the synchronous Cargo destructors.
            crate::sim::docking::bunker_link::release_sell_destroy(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                self.map.zone_grid.as_ref(),
                &self.ares_tunnels,
                self.session.binary_frame(),
                target,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        // 0x0071AA90: the erased object's own bunker link (`+0x2E4`) names a
        // building — `BuildingClass::ClearBunker @ 0x00459470`, ahead of
        // FreeSlaves (`0x0071AA95`). A stock warp never holds an installed
        // unit (the detonation's Temporal arm retargets the firer at its
        // bunker, `0x0046946B..0x004694A5`), so this arm sleeps until a
        // caller admits the chain.
        if let Some(bunker) = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.bunker.link().installed_in())
            && self
                .substrate
                .entities
                .get(bunker)
                .is_some_and(|building| building.category() == EntityCategory::Structure)
        {
            crate::sim::docking::bunker_link::clear_bunker(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.bunker_wall_events,
                &self.houses,
                &mut self.expiry_listeners,
                &mut self.map,
                &mut self.dirty_cells,
                &self.power_states,
                &self.ares_tunnels,
                &mut self.alpha_shapes,
                bunker,
                rules,
            );
        }
        // 0x0071AA95..0x0071AAA7: an erased master's slaves pass to the
        // attacker's house (FreeSlaves, no supplied house). Its UnInit and
        // owner-change callbacks share this object turn's map inputs.
        self.free_slaves(target, Some(head), None, rules, registry, effects);
        // Ares TemporalClass_Update_Abductor (100564F0, hook 0x71AAAC): an
        // `Abductor.Temporal` warp weapon abducts the erased object instead
        // of announcing, crediting and removing it (to 0x71AAD5).
        if ares
            && let Some(weapon) =
                ares_warp_weapon(&self.substrate.entities, &self.interner, head, rules)
            && weapon.ares_abductor.temporal
            && self.ares_conduct_abduction(head, target, weapon, rules, registry, effects)
        {
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate.temporal_clear_fields(head);
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        if category == EntityCategory::Structure {
            // 0x0071AA3A vtable +0x3B8: `BuildingClass::Death_Announcement @
            // 0x0044D760`, the warp's owner as its Killer.
            building_death_announcement(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.trigger_effects,
                &mut self.sound_events,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                target,
                true,
                unit_lost_suppressed,
                rules,
            );
        } else if !unit_lost_suppressed
            && let Some(entity) = self.substrate.entities.get(target)
            && let Some(object) = self.object_type(entity.type_ref(), rules)
            && let Some(event) = crate::sim::combat::death_announcement_event(
                object,
                entity.type_ref(),
                category,
                entity.position.rx(),
                entity.position.ry(),
                entity.owner(),
                ares,
            )
        {
            // 0x0071AAB5 vtable +0x3B8: Death_Announcement. A bunkered
            // unit's own release already ran above (`0x0071AA90`); no stock
            // warp holds an installed unit, because the detonation redirects
            // to the bunker.
            dispatch_unit_lost_events(
                &mut self.interner,
                &self.session,
                &mut self.sound_events,
                &self.houses,
                &[event],
            );
        }
        // vtable +0xE0 Record_The_Kill(Owner): experience, kill and score.
        self.record_the_kill(
            target,
            crate::sim::combat::KillSource::Techno(Some(head)),
            crate::sim::combat::KillCallback::Terminal,
            UninitContext::new(rules).with_effects(effects),
        );
        let target_owner = self.substrate.entities.get(target).map(GameEntity::owner);
        // vtable +0xF8 UnInit: no death effects, no survivors.
        self.uninit_with_context(target, UninitContext::new(rules).with_effects(effects));
        //71AA5A..71AA60 requests the owner's House tail; the actual late
        //Building destructor separately calls hold/revoke43BEF0.
        if category == EntityCategory::Structure
            && let Some(owner) = target_owner
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        // 0x0071AAD5..0x0071AB02: idle, clear, idle again (the UnInit's
        // pointer expiry already cleared the link and idled once).
        temporal_owner_idle(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            head,
        );
        self.apply_call_follow_ups(rules, effects);
        self.substrate.temporal_clear_fields(head);
        temporal_owner_idle(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            head,
        );
        self.apply_call_follow_ups(rules, effects);
    }
}

/// Ares TechnoExt idxSlot_Warp (+0xA), written by the TechnoClass
/// constructor hook 1004A530: the first slot below `WeaponCount` (two
/// without `TurretCount`) whose weapon or elite weapon has a `Temporal=`
/// warhead. The warp hooks read `GetWeapon(idxSlot_Warp)`'s warhead for
/// the owner's current rank.
///
/// RESIDUAL: native fixes the slot at construction; this reads the
/// owner's current type, which differs only after a type conversion
/// that moves its Temporal weapon to another slot.
fn ares_warp_warhead<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &'r RuleSet,
) -> Option<&'r WarheadType> {
    rules.warhead(
        ares_warp_weapon(entities, interner, owner, rules)?
            .warhead
            .as_deref()?,
    )
}

/// Ares GetWarpWeapon: the owner's weapon in that slot for its rank.
fn ares_warp_weapon<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &'r RuleSet,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    let entity = entities.get(owner)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let count = if object.turret_count > 0 {
        object.weapon_count.max(0) as usize
    } else {
        2
    };
    let temporal = |weapon: Option<&str>| {
        weapon
            .and_then(|weapon| rules.weapon(weapon))
            .and_then(|weapon| weapon.warhead.as_deref())
            .and_then(|warhead| rules.warhead(warhead))
            .is_some_and(|warhead| warhead.temporal)
    };
    let slot = (0..count)
        .find(|&slot| temporal(object.weapon_at(slot)) || temporal(object.elite_weapon_at(slot)))
        .unwrap_or(0);
    crate::sim::combat::combat_weapon::get_weapon(
        entity,
        object,
        slot as i32,
        entities,
        rules,
        interner,
    )
}

/// Ares TemporalClass_Fire_HealthFactor (10053C20, hook 0x71AFB2): the
/// head's warp is `(1 - f) * Strength * 10 + f * 0.0` with
/// `f = (1 - Health / Strength) * Temporal.HealthFactor`, in doubles,
/// truncated when above 1.0 and else 1.
fn ares_health_factor_warp(
    entities: &EntityStore,
    interner: &StringInterner,
    attacker: u64,
    target: u64,
    strength: i32,
    warp: i32,
    rules: &RuleSet,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
    let Some(combat) =
        ares_warp_warhead(entities, interner, attacker, rules).and_then(WarheadType::ares_combat)
    else {
        return warp;
    };
    let health = entities.health(target).map_or(0, |health| health.current());
    let one = || X87::load_f64(NativeF64Bits::ONE);
    let factor = X87::mul(
        X87::sub(
            one(),
            X87::div(X87::load_i32(health), X87::load_i32(strength)),
        ),
        X87::load_f64(combat.temporal_health_factor()),
    );
    let value = X87::add(
        X87::mul(factor, X87::load_f64(NativeF64Bits::from_bits(0))),
        X87::mul(X87::sub(one(), factor), X87::load_i32(warp)),
    );
    if X87::compare(value, one()) == MaskedX87Ordering::Greater {
        X87::ftol_i32_low_masked(value)
    } else {
        1
    }
}

/// `VeterancyStruct::Add(OwnerType cost, TargetType cost)` for a
/// `Trainable=` attacker (`0x0071A917..0x0071A978`). Each cost is the
/// type's Cost_Of for its own object's house: the target's
/// (`0x0071A952`) and the attacker's (`0x0071A968`).
fn temporal_veterancy(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    attacker: u64,
    target: u64,
    rules: &RuleSet,
) {
    let (Some(attacker_entity), Some(target_entity)) =
        (entities.get(attacker), entities.get(target))
    else {
        return;
    };
    let (Some(owner_type), Some(target_type)) = (
        interner.object_type(attacker_entity.type_ref(), rules),
        interner.object_type(target_entity.type_ref(), rules),
    ) else {
        return;
    };
    if !owner_type.trainable {
        return;
    }
    let (owner_cost, target_cost) = (
        cost_of(interner, houses, attacker_entity.owner(), owner_type, rules),
        cost_of(interner, houses, target_entity.owner(), target_type, rules),
    );
    if let Some(attacker_entity) = entities.get_mut(attacker) {
        attacker_entity.veterancy.award_kill(
            owner_cost,
            target_cost,
            true,
            rules.general.veteran_ratio,
            rules.general.veteran_cap,
        );
    }
}

/// `Enter_Idle_Mode(0, 1)` (vtable `+0x484`) on an attacker. Every stock
/// Temporal firer is a Foot; a building or aircraft firer has no VERA
/// idle selector. Left for the caller
/// ([`crate::sim::world::CallFollowUp::Idle`]), which makes it when its
/// call returns.
fn temporal_owner_idle(entities: &EntityStore, call_follow_ups: &mut CallFollowUps, attacker: u64) {
    #[cfg(any(test, feature = "test-support"))]
    IDLE_TRACE.with(|trace| trace.borrow_mut().push(attacker));
    if entities.get(attacker).is_some_and(|entity| {
        matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
    }) {
        call_follow_ups.idle(attacker);
    }
}

impl Simulation {
    /// The `if (+0x274 && +0x274->Target) LetGo()` every release site
    /// shares: retargeting, idle mode (`0x00709A43..0x00709A54`), the cell
    /// entry tail (`0x006F50A3..0x006F50B4`) and CaptureManager's
    /// DecideUnitFate (`0x004723E4..0x004723F3`).
    /// Ordinary Stop only clears TarCom; the due Attack handler invokes this
    /// before its cadence draw. Native deadline/LetGo controls are retained in
    /// `tools/spatial_oracle/temporal_stop.json`.
    pub(crate) fn temporal_release_if_warping(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        power_states: &mut PowerStates,
        attacker: u64,
        refresh_factories: bool,
    ) {
        if substrate
            .entities
            .get(attacker)
            .is_some_and(|entity| entity.temporal().is_warping_someone())
        {
            Self::temporal_let_go(substrate, houses, power_states, attacker, refresh_factories);
        }
    }

    /// `TemporalClass::LetGo @ 0x0071ABC0`: a head hands the chain and its
    /// progress to the next attacker, a lone head frees the target (a building
    /// comes back online), a chained link unlinks. LetGo never idles its own
    /// attacker. Only the last release can bring a factory back online.
    pub(crate) fn temporal_let_go(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        power_states: &mut PowerStates,
        attacker: u64,
        refresh_factories: bool,
    ) {
        // The link as the let-go read it: the walk below rewrites it and its
        // neighbours through `substrate`.
        let Some(link) = Self::temporal_link(substrate, attacker).copied() else {
            return;
        };
        match link.prev {
            None => {
                if let Some(next) = link.next {
                    if let Some(target) = link.target {
                        substrate.set_temporal_head(target, next);
                    }
                    if let Some(next_link) = substrate.temporal_link_mut(next) {
                        next_link.prev = None;
                        next_link.warp_remaining = link.warp_remaining;
                    }
                } else if let Some(target) = link.target {
                    substrate.clear_temporal_target(target);
                    substrate.set_building_online_for_temporal(target, true, refresh_factories);
                    if let Some(owner) = substrate.entities.get(target).and_then(|entity| {
                        (entity.category() == EntityCategory::Structure).then_some(entity.owner())
                    }) {
                        Self::invalidate_house_power(&*houses, power_states, owner, false); //71AC36
                        houses.request_house_tech_tree_recheck(owner); //71AC49
                    }
                }
            }
            Some(prev) => {
                if let Some(next) = link.next
                    && let Some(next_link) = substrate.temporal_link_mut(next)
                {
                    next_link.prev = Some(prev);
                }
                if let Some(prev_link) = substrate.temporal_link_mut(prev) {
                    prev_link.next = link.next;
                }
            }
        }
        substrate.temporal_clear_fields(attacker);
    }
}

/// `ClearLinkedList @ 0x0071ADE0`: frees the target, then walks Next and
/// Prev, unlinking a neighbour's back-link only where it points here
/// (`0x0071AE02`, `0x0071AE19`), and idles each attacker last.
pub(crate) fn temporal_clear_linked_list(
    substrate: &mut ObjectSubstrate,
    attacker: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    clear_linked_list_walk(substrate, attacker, rules, effects, &mut Vec::new());
}

/// [`temporal_clear_linked_list`]'s walk. `entered` holds the links this
/// release has already entered; entering one again returns at once, which
/// ends any walk of a cycle. For a chain whose links all hold a target this
/// is exactly gamemd's walk: a link it has entered is one whose target it
/// has cleared.
fn clear_linked_list_walk(
    substrate: &mut ObjectSubstrate,
    attacker: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    entered: &mut Vec<u64>,
) {
    if entered.contains(&attacker) {
        return;
    }
    entered.push(attacker);
    let Some(link) = Simulation::temporal_link(&*substrate, attacker).copied() else {
        return;
    };
    // A link without a target faults natively (`0x0071ADE9` writes
    // through it). Phobos P124 (`TemporalClass_Release_SlaveTargetFix`,
    // `0x0071ADE4`) returns from the whole call for it (`0x0071AE47`), which
    // leaves the links past it pointing at the released target. VERA skips
    // only what concerns a target (the write and the idle below: its attacker
    // is not warping anything), keeps walking, and clears the link like any
    // other.
    if let Some(target) = link.target {
        substrate.clear_temporal_target(target);
        //71ADE9..71ADF2 clears Warp/Head, without ForceOnline or House
        //dirty writes. This is not ClearWarp71ACD0 and can leave660 false.
        if let Some(stored) = substrate.temporal_link_mut(attacker) {
            stored.target = None;
        }
    }
    if let Some(next) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.next)
    {
        if let Some(next_link) = substrate.temporal_link_mut(next)
            && next_link.prev == Some(attacker)
        {
            next_link.prev = None;
        }
        clear_linked_list_walk(substrate, next, rules, effects, entered);
    }
    // Prev is read again after the Next walk (`0x0071AE12`).
    if let Some(prev) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.prev)
    {
        if let Some(prev_link) = substrate.temporal_link_mut(prev)
            && prev_link.next == Some(attacker)
        {
            prev_link.next = None;
        }
        clear_linked_list_walk(substrate, prev, rules, effects, entered);
    }
    substrate.temporal_clear_fields(attacker);
    if link.target.is_none() {
        return;
    }
    // Sim-scale deviation (notes wait for the world caller): each attacker's
    // idle applies after the whole walk, in the order gamemd makes them as
    // the walk unwinds (0x0071ADE0).
    temporal_owner_idle(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        attacker,
    );
}

/// `0x0071AD40`, the house blow-up's release of the chain warping one of
/// its objects (`HouseClass::Blowup_All @ 0x004FC6D0`, at `0x004FC742`),
/// run on the head: frees the target, then walks Next and Prev through
/// ClearLinkedList, which idles those attackers, but never idles its own.
pub(crate) fn temporal_release_chain_no_idle(
    substrate: &mut ObjectSubstrate,
    attacker: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(target) = Simulation::temporal_link(&*substrate, attacker).map(|link| link.target)
    else {
        return;
    };
    // The head counts as entered: a walk that comes back to it stops there.
    let mut entered = vec![attacker];
    if let Some(target) = target {
        //71AD40 clears only +270/+278 here. Unlike ClearWarp71ACD0,
        //it never calls ForceOnline452210 or dirties the target House.
        substrate.clear_temporal_target(target);
        if let Some(stored) = substrate.temporal_link_mut(attacker) {
            stored.target = None;
        }
    }
    if let Some(next) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.next)
    {
        if let Some(next_link) = substrate.temporal_link_mut(next)
            && next_link.prev == Some(attacker)
        {
            next_link.prev = None;
        }
        clear_linked_list_walk(substrate, next, rules, effects, &mut entered);
    }
    if let Some(prev) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.prev)
    {
        if let Some(prev_link) = substrate.temporal_link_mut(prev)
            && prev_link.next == Some(attacker)
        {
            prev_link.next = None;
        }
        clear_linked_list_walk(substrate, prev, rules, effects, &mut entered);
    }
    substrate.temporal_clear_fields(attacker);
}

/// `TechnoClass::PointerExpired`'s forward (`0x00707B34` ->
/// `0x0071AB60`), outside the removal gate: the attacker's own expiry lets
/// go; its target's expiry clears the link and idles the attacker without
/// relinking the chain.
pub(crate) fn temporal_pointer_expired(
    substrate: &mut ObjectSubstrate,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    listener: u64,
    expired: u64,
    rules: &RuleSet,
) {
    let Some(target) = Simulation::temporal_link(&*substrate, listener).map(|link| link.target)
    else {
        return;
    };
    if expired == listener {
        Simulation::temporal_let_go(
            &mut *substrate,
            &mut *houses,
            &mut *power_states,
            listener,
            rules.refreshes_temporal_factories(),
        );
    } else if target == Some(expired) {
        substrate.temporal_clear_fields(listener);
        temporal_owner_idle(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            listener,
        );
    }
}

impl Simulation {
    /// `UnitClass` vtable `+0x4D8` (`0x007464E0`), when the last passenger
    /// leaves a `Gunner=` transport (`0x004DE738..0x004DE742`): the
    /// TemporalClass returns to the gunner, which lets go of the IFV's victim
    /// (`0x00746557`).
    /// Returns whether the manager moved, so the passenger owner can run
    /// the callback's conditional burst/GetROF/rearm continuation.
    pub(crate) fn temporal_remove_gunner(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        power_states: &mut PowerStates,
        ifv: u64,
        gunner: u64,
        refresh_factories: bool,
    ) -> bool {
        if !substrate.temporal_move_link(ifv, gunner) {
            return false;
        }
        Self::temporal_release_if_warping(
            substrate,
            houses,
            power_states,
            gunner,
            refresh_factories,
        );
        true
    }

    /// `AnimClass(type, coord, 0, 1, 0x600, 0, 0)`, then the ZAdjust store
    /// when given: WarpAway, the Temporal sparkles and KillOccupants' assault
    /// anim (`passenger::garrison_eject::kill_building_occupants`).
    pub(crate) fn spawn_once_anim(
        &mut self,
        anim_name: &str,
        coord: AnimWorldCoord,
        z_adjust: Option<i32>,
        rules: &RuleSet,
    ) {
        spawn_once_anim(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            anim_name,
            coord,
            z_adjust,
            rules,
            Some(&self.houses),
        )
    }
}

/// `AnimClass(type, coord, 0, 1, 0x600, 0, 0)`, then the ZAdjust store
/// when given: WarpAway, the Temporal sparkles and KillOccupants' assault
/// anim (`passenger::garrison_eject::kill_building_occupants`).
pub(crate) fn spawn_once_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    anim_name: &str,
    coord: AnimWorldCoord,
    z_adjust: Option<i32>,
    rules: &RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) {
    if anim_name.is_empty() {
        return;
    }
    let type_id = interner.intern(anim_name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: TEMPORAL_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    let anim = match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
        houses,
    ) {
        Ok(anim) => anim,
        Err(error) => {
            log::debug!("anim [{anim_name}] did not construct: {error}");
            return;
        }
    };
    if let Some(z_adjust) = z_adjust {
        substrate.set_anim_z_adjust(anim, z_adjust);
    }
}

impl Simulation {
    /// Every class AI's prologue (Unit `0x00736204..0x0073635A`, Infantry
    /// `0x0051BADE..0x0051BC17`, Aircraft `0x00414BDB..0x00414D2B`, Building
    /// `0x0043FCF9..0x0043FD26` then `0x004403D4..0x00440573`):
    /// 1. the chain head's Update, and a Foot's sparkle while BeingWarpedOut
    ///    or WarpingIn ([`Self::warp_foot_sparkle`]), Infantry's before the
    ///    Update and the others' after;
    /// 2. a Foot warping in, or warped out with the Chronosphere's latch,
    ///    runs its locomotor's Process an extra time (Unit
    ///    `0x007362A7..0x007362F5`, Infantry `0x0051BB7D..0x0051BBCB`,
    ///    Aircraft `0x00414C78..0x00414CC6`) and returns if that killed it.
    ///    The active Chronosphere warp uses `movement::teleport_chrono`
    ///    (its residuals cover a Drive over it). Ordinary Teleport warp-in
    ///    uses the existing Process's early TimerCheck arm (`0x00719322`),
    ///    including a hidden open-topped passenger;
    /// 3. a warped-out object ([`GameEntity::ai_frozen`]) drops its target
    ///    and NavCom and returns.
    ///
    /// Returns true when the rest of the object's AI must not run this
    /// frame. An erase leaves the dead target's head in place, so it still
    /// sparkles and returns frozen, as native does.
    pub(crate) fn temporal_ai_prologue(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut crate::sim::world::ObjectAiCtx<'_>,
        bridge_state_changed: &mut bool,
    ) -> bool {
        let registry = ctx.overlay_registry;
        let Some((category, untouched)) = self
            .substrate
            .entities
            .get_with_status(id)
            .map(|(entity, status)| (entity.category(), !entity.needs_warp_ai(status)))
        else {
            return true;
        };
        // VERA-only: with no head of its own and neither warped out nor
        // warping in, nothing below acts (no sparkle, no head Update, no warp
        // to process) and the object is not frozen, so one read answers it
        // (the same results).
        if untouched {
            return false;
        }
        // Infantry sparkles before its head's Update; the others after.
        if category == EntityCategory::Infantry {
            warp_foot_sparkle(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                rules,
            );
        }
        if let Some(head) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.temporal().head)
        {
            self.temporal_update_head(head, rules, registry, &mut ctx.effects);
        }
        if matches!(category, EntityCategory::Unit | EntityCategory::Aircraft) {
            warp_foot_sparkle(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                rules,
            );
        }
        if category != EntityCategory::Structure
            && self
                .substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(entity, status)| {
                    entity.is_warping_in() || (status.is_warped_out() && entity.chrono_warp_latch())
                })
        {
            if self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.active_chrono_warp().is_some())
            {
                match self.process_chrono_warp(id, rules, ctx) {
                    Ok(changed) => *bridge_state_changed |= changed,
                    Err(error) => log::warn!("chrono warp {id} prologue Process: {}", error.cause),
                }
            } else {
                // Infantry51BB81..51BBC0 runs the ordinary Teleport's extra
                // Process even in Limbo. Its71930C..719322 early arm calls the
                // existing TimerCheck owner; FootAI's later Limbo gate remains.
                // Native execution: infantry_teleport_prologue.json (Steam gamemd).
                if process_teleport(
                    &mut self.substrate.entities,
                    &self.map,
                    self.session.binary_frame(),
                    id,
                ) {
                    self.teleport_timer_check(id, rules, ctx);
                }
            }
            if self
                .substrate
                .entities
                .status(id)
                .is_none_or(|status| status.is_dying() || !status.is_object_alive())
            {
                return true;
            }
        }
        // Phobos `FootExt::UpdateWarpInDelay` runs from `FootClass_AI`'s tail
        // (`0x004DA54E`), after the object's AI. A live `LastWarpInDelay`
        // therefore freezes that frame and the tail then takes one, so the
        // object resumes on the frame after the count reaches zero.
        let extra_frozen = self
            .substrate
            .entities
            .get_mut(id)
            .is_some_and(|entity| entity.seldom.warp_in_extra_delay.take_frame());
        if !extra_frozen
            && !self
                .substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(entity, status)| entity.ai_frozen(status))
        {
            return false;
        }
        if category == EntityCategory::Structure {
            temporal_building_sparkle(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                rules,
            );
        }
        // Frozen: TarCom drops, and a Foot with a NavCom calls
        // `Set_Destination(0, 1)` (Unit `0x00736321..0x0073634D`, Infantry
        // `0x0051BBDF..0x0051BC0B`, Aircraft `0x00414CF2..0x00414D1E`; a NULL
        // NavCom returns without the call). The setter also ends its path
        // (`UnitClass::Set_Destination @ 0x00741970` resets the path head). For a
        // Drive/Ship Unit that setter also reaches the locomotor Stop, which
        // nulls +34 with no warp gate (Drive `0x004AFE00`, Ship `0x0069F510`;
        // none in `0x00741970` or Foot `0x004D94B0` either), so a released
        // unit only finishes its current track. The locomotor's Move_To
        // refuses while warped (Drive `0x004AFD71`, Walk `0x0075ACD0`), and it
        // does not process.
        if self.substrate.entities.attack_target_of(id).is_some() {
            // Each frozen class calls virtual +3C8 (Infantry51BBEF), not
            // the Techno base write set. Its reached tail also clears a
            // Tesla Trooper's automatic charging intent at51B33F.
            let _ = self.assign_target_represented(id, None, rules, &mut ctx.effects);
        }
        let clears_destination = category != EntityCategory::Structure
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.navigation.nav_com().is_some());
        if clears_destination {
            self.assign_null_destination(id, rules);
            self.apply_call_follow_ups(rules, &mut ctx.effects);
        }
        true
    }
}

/// A Foot's `ChronoSparkle1=` every 24th frame while BeingWarpedOut or
/// WarpingIn (`+0x270 || +0x271`): 0x78 leptons east and south of a Unit's
/// or an infantryman's Location, at an Aircraft's own Location (its
/// constructor row copies the Location unshifted, `0x00414C38..0x00414C60`).
fn warp_foot_sparkle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    if !(status.is_warped_out() || entity.is_warping_in())
        || !sparkle_frame(session.binary_frame(), 0, sparkle_period(rules))
    {
        return;
    }
    let offset = if entity.category() == EntityCategory::Aircraft {
        0
    } else {
        SPARKLE_OFFSET_LEPTONS
    };
    let location = location_coord(entity);
    let coord = AnimWorldCoord {
        x: location.x.wrapping_add(offset),
        y: location.y.wrapping_add(offset),
        z: location.z,
    };
    spawn_once_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        &rules.general.chrono_sparkle1.name,
        coord,
        None,
        rules,
        None,
    );
}

/// A frozen building's sparkle (`0x004403D4..0x0044055D`): a type with
/// `MaxNumberOccupants=` sparkles at each port `i` on frames where
/// `(frame + i) % 24 == 0`, at its `vtable+0xAC` coordinate plus
/// `IsometricPixelToWorld(MuzzleFlash<i>)` with ZAdjust -200; any other
/// building sparkles at its Location every 24th frame.
fn temporal_building_sparkle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let frame = session.binary_frame();
    let period = sparkle_period(rules);
    let location = location_coord(entity);
    let name = &rules.general.chrono_sparkle1.name;
    // Phobos `ChronoSparkleBuildingDisplayPositions`; stock shows every port of
    // a building with `MaxNumberOccupants > 0`, which is the `occupantslots`
    // default, and only the building itself otherwise.
    let positions = if rules.phobos() {
        rules
            .general
            .phobos_chrono_sparkle_building_display_positions
    } else {
        0x4
    };
    let display_on_building = positions & 0x1 != 0;
    let display_on_occupants = positions & 0x2 != 0;
    let display_on_slots = positions & 0x4 != 0;
    let max_ports = crate::rules::art_data::MUZZLE_FLASH_SLOTS as u32;
    let occupant_count = if display_on_slots {
        object.max_number_occupants.min(max_ports)
    } else {
        (entity.passenger_role().occupants().count() as u32).min(max_ports)
    };
    let show_occupy = occupant_count > 0 && (display_on_occupants || display_on_slots);
    // Phobos draws the building's sparkle at `GetCenterCoords`, the
    // foundation centre; stock uses the Object Location (its north-west
    // cell's centre). Read it before any spawn borrows the substrate again.
    let building_coord = if rules.phobos() {
        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
        AnimWorldCoord {
            x,
            y,
            z: location.z,
        }
    } else {
        location
    };
    if show_occupy {
        for port in 0..occupant_count as usize {
            if !sparkle_frame(frame, port as u32, period) {
                continue;
            }
            if let Some(coord) =
                occupant_port_coord(&substrate.entities, &*interner, id, port, rules)
            {
                spawn_once_anim(
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    rng,
                    native_unique_ids_slot,
                    lifecycle_test_events,
                    sounds,
                    projectiles,
                    waves,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlay_grid,
                    smudge_grid_slot,
                    dirty_cells,
                    alpha_shapes,
                    name,
                    coord,
                    Some(PORT_ANIM_Z_ADJUST),
                    rules,
                    None,
                );
            }
        }
    }
    if (!show_occupy || display_on_building) && sparkle_frame(frame, 0, period) {
        spawn_once_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            name,
            building_coord,
            None,
            rules,
            None,
        );
    }
}

/// An occupied building's firing port `port`: its `vtable+0xAC`
/// coordinate plus `IsometricPixelToWorld(MuzzleFlash<port>)` (BuildingType
/// `+0x1588`), at the building's Z. The Temporal port sparkle
/// (`0x004404D5`) and KillOccupants' assault anim (`0x00458613..0x0045866C`)
/// read it.
pub(crate) fn occupant_port_coord(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    port: usize,
    rules: &RuleSet,
) -> Option<AnimWorldCoord> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let location = location_coord(entity);
    let (px, py) = rules
        .art()
        .get(&object.image)
        .or_else(|| rules.art().get(&object.id))
        .and_then(|art| art.muzzle_flash_positions.get(port).copied())
        .unwrap_or((0, 0));
    let (dx, dy) =
        crate::util::pixel_conversion::PixelConversionBounds::isometric_pixel_to_leptons(px, py);
    let (base, _) = crate::sim::movement::ground_pose::building_render_order_parts(
        crate::sim::components::DriveCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        },
        false,
        false,
    );
    Some(AnimWorldCoord {
        x: base.x.wrapping_add(dx),
        y: base.y.wrapping_add(dy),
        z: base.z,
    })
}

impl crate::sim::world::ObjectSubstrate {
    /// The link's target is a name the pointer-expiry index reads, so the
    /// attacker is noted ([`GameEntity::note_names`]).
    fn temporal_link_mut(&mut self, attacker: u64) -> Option<&mut TemporalLink> {
        self.entities.get_mut(attacker).and_then(|entity| {
            let _ = entity.note_names();
            entity
                .temporal_if_stored_mut()
                .and_then(|temporal| temporal.link.as_deref_mut())
        })
    }
    // Reparenting (71ABDF) and IFV link transfers change the head alone.
    fn set_temporal_head(&mut self, target: u64, head: u64) {
        if let Some(entity) = self.entities.get_mut(target) {
            entity.temporal_mut().head = Some(head);
        }
    }

    // Invalid-head Update, lone-head LetGo, ReleaseChainNoIdle and
    // ClearLinkedList clear both fields (71A78A, 71AC17, 71AD4D, 71ADE9).
    fn clear_temporal_target(&mut self, target: u64) {
        if let Some((entity, status)) = self.entities.get_mut_with_status(target) {
            if let Some(temporal) = entity.temporal_if_stored_mut() {
                temporal.head = None;
            }
            status.exit_warp_out();
        }
    }
    fn temporal_clear_fields(&mut self, attacker: u64) {
        if let Some(link) = self.temporal_link_mut(attacker) {
            link.target = None;
            link.next = None;
            link.prev = None;
        }
    }
    /// `UnitClass` vtable `+0x4D4` (`0x00746420`): a gunner's TemporalClass
    /// moves to the IFV, which becomes its owner.
    pub(crate) fn temporal_receive_gunner(&mut self, ifv: u64, gunner: u64) -> bool {
        self.temporal_move_link(gunner, ifv)
    }
    /// Move a TemporalClass to another owner, re-pointing the chain and the
    /// target's head to the new owner's id. Returns false when `from` holds
    /// none (the native null tests at `0x00746434`/`0x007464FC`).
    fn temporal_move_link(&mut self, from: u64, to: u64) -> bool {
        if !self.entities.contains(to) {
            return false;
        }
        let Some(link) = self
            .entities
            .get_mut(from)
            .and_then(|entity| entity.temporal_if_stored_mut())
            .and_then(|temporal| temporal.link.take())
        else {
            return false;
        };
        if let Some(target) = link.target
            && self
                .entities
                .get(target)
                .is_some_and(|entity| entity.temporal().head == Some(from))
        {
            self.set_temporal_head(target, to);
        }
        if let Some(prev) = link.prev
            && let Some(prev_link) = self.temporal_link_mut(prev)
        {
            prev_link.next = Some(to);
        }
        if let Some(next) = link.next
            && let Some(next_link) = self.temporal_link_mut(next)
        {
            next_link.prev = Some(to);
        }
        if let Some(entity) = self.entities.get_mut(to) {
            // The moved link's target is a name the pointer-expiry index reads.
            let _ = entity.note_names();
            entity.temporal_mut().link = Some(link);
        }
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Every `Enter_Idle_Mode` this module issues, in order, for the native
    /// corpus.
    static IDLE_TRACE: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Drain the idle trace (see `IDLE_TRACE`).
#[cfg(any(test, feature = "test-support"))]
fn take_idle_trace() -> Vec<u64> {
    IDLE_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

/// Phobos `ChronoSparkleDisplayDelay` with the stock 24-frame cadence when the
/// extension is off; a non-positive authored value is refused so the modulo
/// cannot divide by zero.
fn sparkle_period(rules: &RuleSet) -> i32 {
    if rules.phobos() {
        rules.general.phobos_chrono_sparkle_display_delay.max(1)
    } else {
        SPARKLE_PERIOD_FRAMES
    }
}

/// Test hook for the clamped Phobos sparkle cadence.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn sparkle_period_for_test(rules: &RuleSet) -> i32 {
    sparkle_period(rules)
}

/// `(frame + phase) % period == 0` under the native signed IDIV.
fn sparkle_frame(frame: u32, phase: u32, period: i32) -> bool {
    (frame as i32)
        .wrapping_add(phase as i32)
        .wrapping_rem(period.max(1))
        == 0
}

/// `ObjectClass+0x9C` Location, the coordinate WarpAway and the sparkle use.
fn location_coord(entity: &GameEntity) -> AnimWorldCoord {
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    }
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "temporal_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "temporal_cargo_disposal_tests.rs"]
mod cargo_disposal_tests;
