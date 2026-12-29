//! Authoritative scenario initialization after map objects are installed.
//!
//! This owns the `ScenarioClass::Post_Map_Init @ 0x00686890` tail that must
//! complete before tick 0: native tiberium queue construction, navigation
//! publication, the AI enemy-search delays and skirmish credit grant, crate RNG, the
//! final HouseClass alliance pass, the Special-house ally pass, Secret Lab
//! rewards, and the post-`Full_Init` setup tail of
//! `FUN_00684C30` (per-load particle-system ID, OreTwinkle Scenario
//! draws). The app submits immutable map/session inputs and consumes only the
//! receipt.

use crate::map::houses::HouseRoster;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_make_stuff_up::ares_make_stuff_up_rules;
use crate::sim::ares_tiberium_storage::tiberium_gift;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::crates::CratePlacement;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_diplomacy::apply_squad_alliances;
use crate::sim::house_diplomacy::install_house_alliances;
use crate::sim::house_diplomacy::make_ally;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::has_world_follow_ups;
use crate::sim::world::house_by_country_index;
use crate::sim::world::initialize_scenario_sight;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::opening_view_on_player_technos;
use crate::sim::world::{FrameEffects, Simulation};

/// A picture has the same initial scene as a match but will never tick.
/// Movement and route caches have no readers in that world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenarioPurpose {
    Play,
    MapPicture,
}

/// Immutable inputs for the one-shot post-map scenario command.
pub(crate) struct ScenarioPostMapInput<'a> {
    pub(crate) map_width: u16,
    pub(crate) map_height: u16,
    /// Map Basic.FillSilos after the fresh Scenario reset(false).
    pub(crate) fill_silos: bool,
    pub(crate) rules: &'a RuleSet,
    pub(crate) overlay_registry: &'a OverlayTypeRegistry,
    pub(crate) house_roster: &'a HouseRoster,
    /// Fresh map rules, which can differ from a legacy replay's live rules.
    pub(crate) construction_rules: RulePolicy,
    pub(crate) skirmish_session: Option<&'a crate::sim::scenario_bootstrap::MatchLaunchDescriptor>,
    /// Every fresh campaign installation, including continuation and retry.
    pub(crate) campaign_map: Option<&'a crate::map::map_file::MapFile>,
    pub(crate) stage_home_global: Option<bool>,
}

/// Presentation/logging facts returned after authoritative initialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenarioPostMapOutput {
    pub navigation_published: bool,
    pub crates: Option<CratePlacement>,
    pub(crate) ore_twinkle: crate::sim::ore_twinkle::OreTwinkleReceipt,
    /// Scenario View1..4: a campaign's HomeCell, otherwise the Cell of
    /// [`Self::opening_view_coord`].
    pub opening_view_cell: Option<(u16, u16)>,
    /// A non-campaign scenario's exact opening view coordinate, in leptons.
    /// A campaign opens on the centre of [`Self::opening_view_cell`].
    pub opening_view_coord: Option<[i32; 3]>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) skirmish_order: [Option<ScenarioPostMapStep>; 4],
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScenarioPostMapStep {
    StartupCrates,
    AiOpeningCredits,
    LaunchAlliances,
    SpecialAllies,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's one read of the simulation before the Special-House pass
    /// ([`observe_before_special_allies`]).
    static BEFORE_SPECIAL_ALLIES: std::cell::RefCell<Option<Box<dyn FnOnce(&Simulation)>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `load` and have `observe` read the simulation once, right before the
/// first Special-House pass inside it
/// ([`ally_special_house_with_every_house`]), which walks every
/// starting unit's sight again. `None` when `load` reaches no such pass.
#[cfg(any(test, feature = "test-support"))]
pub fn observe_before_special_allies<R: 'static, T>(
    observe: impl FnOnce(&Simulation) -> R + 'static,
    load: impl FnOnce() -> T,
) -> (T, Option<R>) {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let sink = std::rc::Rc::clone(&seen);
    BEFORE_SPECIAL_ALLIES.with_borrow_mut(|hook| {
        assert!(hook.is_none(), "nested Special-House observers");
        *hook = Some(Box::new(move |sim| *sink.borrow_mut() = Some(observe(sim))));
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            BEFORE_SPECIAL_ALLIES.with_borrow_mut(|hook| *hook = None);
        }
    }
    let reset = Reset;
    let result = load();
    drop(reset);
    (result, seen.take())
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn finalize_scenario_post_map(
        &mut self,
        input: ScenarioPostMapInput<'_>,
    ) -> Result<ScenarioPostMapOutput, crate::sim::crates::RuntimeOverlayError> {
        self.finalize_scenario_post_map_for(ScenarioPurpose::Play, input)
    }

    /// Finish the initial scene once, in scenario order. A second call
    /// would repeat the AI grant, crate draws and ore scheduler reset.
    /// Snapshot restore has its own reconstruction path.
    pub(crate) fn finalize_scenario_post_map_for(
        &mut self,
        purpose: ScenarioPurpose,
        input: ScenarioPostMapInput<'_>,
    ) -> Result<ScenarioPostMapOutput, crate::sim::crates::RuntimeOverlayError> {
        // Crate searches require no matching zone, and their height and
        // bridge checks prefer the live terrain over navigation. Keep the
        // same placement code even when the movement grids are absent.
        let navigation_published = purpose == ScenarioPurpose::Play
            && self.rebuild_dynamic_navigation(input.rules);
        let uses_launch_houses = !self.session.uses_campaign_world();

        #[cfg(any(test, feature = "test-support"))]
        let mut skirmish_order = [None; 4];
        let uses_match_crates = input.construction_rules.uses_match_crates();
        let crates =
            if uses_match_crates && (input.skirmish_session.is_some() || !uses_launch_houses) {
                let player_count = crate::sim::crates::human_player_count(&self.houses);
                #[cfg(any(test, feature = "test-support"))]
                {
                    skirmish_order[0] = Some(ScenarioPostMapStep::StartupCrates);
                }
                let placement = crate::sim::crates::place_scenario_start_crates_for(
                    purpose,
                    self,
                    input.rules,
                    input.overlay_registry,
                    player_count,
                )?;
                // Startup OverlayClass::Mark completes synchronously before native
                // proceeds to AI credits; the placement refreshed the bridge
                // records and navigation from the now-final CellClass state.
                Some(placement)
            } else {
                None
            };

        if self.session.rule_policy().runs_ai_strategy() {
            // ScenarioClass::Post_Map_Init006869EA..00686A2B starts every
            // nonhuman/nonpassive House's timer, before its credit grant.
            // The timer writes consume no RNG and do not affect credits or
            // alliances. Restore never enters this fresh-load owner.
            let frame = self.session.binary_frame() as i32;
            for house in self.houses.values_mut() {
                house.initialize_enemy_search_timer(frame, &input.rules.general);
            }
        }

        if let Some(descriptor) = input.skirmish_session {
            #[cfg(any(test, feature = "test-support"))]
            {
                skirmish_order[1] = Some(ScenarioPostMapStep::AiOpeningCredits);
            }
            crate::sim::scenario_bootstrap::apply_skirmish_ai_opening_credits(
                &mut self.houses,
                input.rules,
                self.session.rule_policy(),
            );
            #[cfg(any(test, feature = "test-support"))]
            {
                skirmish_order[2] = Some(ScenarioPostMapStep::LaunchAlliances);
            }
            // Read_Scenario raises ScenarioInit on entry and releases it only
            // after Apply_Squad_Alliances (0x00684B63). The launch diplomacy
            // install runs inside that bracket, so its sight walks must not
            // take the live DiscoveredBy arms.
            let bracket = self.object_placement_scope.open();
            crate::sim::scenario_bootstrap::apply_skirmish_launch_alliances(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &self.session,
                &mut self.fog,
                &mut self.house_alliances,
                &mut self.houses,
                &mut self.reveal_viewers,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                descriptor.session(),
                input.rules,
            );
            self.object_placement_scope.close(bracket);
        } else {
            // A map House's Allies= is read only in GameMode0 (0x006877B9).
            if self.session.campaign_mission_counter().is_none() && !uses_launch_houses {
                // Read_Scenario's ScenarioInit bracket also covers the map's
                // House allies pass; its sight walks must not record live
                // discoveries.
                let bracket = self.object_placement_scope.open();
                install_house_alliances(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &mut self.fog,
                    &mut self.house_alliances,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(
                        input.house_roster.alliance_map(),
                    ),
                    input.rules,
                );
                self.object_placement_scope.close(bracket);
            }
        }
        self.apply_post_map_step_follow_ups(input.rules);

        // Post_Map_Init runs for non-campaign scenarios only. Its camera step
        // (`0x006869A6`) follows the starting units and crates; the AI credits
        // and alliances after it change no owner or Limbo state it reads. The
        // base query is PlayerPtr's, so a network game stamps no shared Dummy.
        let player_view = if uses_launch_houses {
            let network = self.session.execution_topology().is_lockstep();
            let cells = self.map.resolved_terrain.as_ref().map(|terrain| {
                crate::map::resolved_terrain::NativeCellQuery::for_local_input(terrain, network)
            });
            opening_view_on_player_technos(
                &self.substrate.entities,
                &self.session,
                &self.houses,
                cells.as_ref(),
            )
        } else {
            None
        };

        // Post_Map_Init's Special-House pass (lookup `0x006869AB..0x006869BC`,
        // alliances `0x00686A9E..0x00686AC1`), in the same GameMode>0 segment
        // as the AI credits and before the Secret Lab call (`0x00686AFE`) below.
        if uses_launch_houses {
            #[cfg(any(test, feature = "test-support"))]
            {
                skirmish_order[3] = Some(ScenarioPostMapStep::SpecialAllies);
            }
            #[cfg(any(test, feature = "test-support"))]
            {
                let observe = BEFORE_SPECIAL_ALLIES.with_borrow_mut(Option::take);
                if let Some(observe) = observe {
                    observe(self);
                }
            }
            ally_special_house_with_every_house(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.object_placement_scope,
                &mut self.fog,
                &mut self.house_alliances,
                &mut self.sound_events,
                &self.projectiles,
                &*self.team_script_vm,
                &mut self.houses,
                &mut self.reveal_viewers,
                &self.map,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                &input,
            );
            self.apply_call_follow_ups(input.rules, &mut FrameEffects::default());
            self.apply_post_map_step_follow_ups(input.rules);
        }

        // Post_Map_Init686AFE calls68C050 after launch alliances. Authored
        // Full_Init687BC8..687BF1 skips that pass in GameMode0 (campaign).
        // Generated/.SED maps have a separate684990 call, but the admitted
        // generated family is noncampaign. Restore never reruns this owner.
        if uses_launch_houses {
            Self::assign_secret_lab_production(
                &mut self.interner,
                &mut self.scenario_rng,
                &mut self.substrate,
                input.rules,
            );
        }

        // Full_Init687C16, after Post_Map_Init and the deferred-finalization
        // drain, in every mode: Ares ValidateThings100677B0's CanMakeStuffUp
        // draws, only when Ares plays. Restore never enters this fresh-only
        // owner.
        if input.rules.ares() {
            ares_make_stuff_up_rules(
                &mut self.ares_made_up_rules,
                &mut self.scenario_rng,
                input.rules,
            );
        }

        // FillInData684D47..684EC1, before the silos, the sight walk and the
        // OreTwinkle rolls.
        if input.rules.map_timers_draw_after_the_starting_units() {
            self.classify_map_triggers(input.rules);
        }

        // ReadScenario684ACE → FillInData684F02..684F7F, before restamp
        // and the particle/OreTwinkle tail. Restore never enters this
        // fresh-only owner or repeats its credits.
        if input.fill_silos {
            fill_silos(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &mut self.houses,
                input.rules,
            );
        }

        // Fill_In_Data684F81..684F89: Map4ADCD0(1,0) visits mobile sources
        // before the later first-House full pass. This does not consume +24B.
        // Fill_In_Data is inside Read_Scenario's ScenarioInit bracket
        // (0x00684C36 raises it again; 0x00684B63 releases the outer one), so
        // this walk must not record live Tag/building discoveries.
        let bracket = self.object_placement_scope.open();
        initialize_scenario_sight(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            crate::sim::world::UninitContext::new(input.rules),
        );
        self.object_placement_scope.close(bracket);
        self.apply_post_map_step_follow_ups(input.rules);

        // Original684C30 performs586BF0 after the zone rebuilds and before its
        // particle/twinkle tail. This command is fresh-load-only: restore writes
        // saved real flags, and ordinary navigation rebuilds never rerun it.
        if let (Some(terrain), Some(bridges)) = (
            self.map.resolved_terrain.as_mut(),
            self.map.bridge_state.as_ref(),
        ) {
            crate::sim::bridge_state::gap_restamp::restamp_inactive_high_records(
                terrain,
                bridges.endpoint_records(),
                |_, index, flags| {
                    if let Some(index) = index {
                        self.map
                            .real_cell_bridge_flags_0x1180
                            .set_allocated_cell(index, flags);
                    }
                },
            );
        }

        // Native `FUN_00684C30` runs after `Full_Init` (and therefore after the
        // Post_Map_Init credit/crate/alliance work above): the GasCloudSys
        // particle-system ID, then the OreTwinkle Scenario draws.
        let ore_twinkle = self.run_post_load_ore_twinkle_pass(
            input.rules,
            input.overlay_registry,
            input.map_width,
            input.map_height,
        )?;

        // gamemd Fill_In_Data684C9A..684D43 reads Evade+0 (8A38E0), the
        // incoming global0 captured by CampaignCarryOver::Save4C6180.
        // NewCampaign52DF05->Clear4C6140 clears it. A continuation/retry
        // uses that retained record before Restore4C6210 writes the new
        // Scenario's globals; its current live global0 is not the selector.
        // Basic Read68A601..68A656 reads both indexes with current defaults;
        // fresh SetDefaults683622/683628 initializes both to699.
        let opening_view_cell = input.campaign_map.and_then(|map| {
            let incoming = input.stage_home_global.unwrap_or_else(|| {
                self.session
                    .campaign_restart_carry_over()
                    .is_some_and(|record| record.globals()[0])
            });
            let waypoint = if incoming {
                map.basic.alt_home_cell
            } else {
                map.basic.home_cell
            };
            u32::try_from(waypoint.unwrap_or(699)).ok().map(|index| {
                map.waypoints
                    .get(&index)
                    .map_or((0, 0), |waypoint| (waypoint.rx, waypoint.ry))
            })
        });

        // ReadScenario684B45..684B53, after 684C30 and before the initial
        // Techno capture: the WOL clan alliances. Native still holds
        // ScenarioInit here; GameMode 4 skips MakeAlly's initialization
        // bypass, so its live tail runs while CanAlly and the sight walks
        // still take their initialization arms.
        let bracket = self.object_placement_scope.open();
        apply_squad_alliances(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &mut self.session,
            &self.object_placement_scope,
            &mut self.fog,
            &mut self.house_alliances,
            &mut self.sound_events,
            &self.projectiles,
            &*self.team_script_vm,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.map,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            input.rules,
            Some(input.overlay_registry),
        );
        self.apply_call_follow_ups(input.rules, &mut FrameEffects::default());
        self.object_placement_scope.close(bracket);
        self.apply_post_map_step_follow_ups(input.rules);

        // ReadScenario684ACE completes684C30 before684C05..684C1B captures
        // each House's initial Technos. Saved-world restore never enters this
        // fresh-only owner and therefore retains, rather than recaptures, them.
        Self::retain_initial_house_technos(&self.substrate, &mut self.houses);

        Ok(ScenarioPostMapOutput {
            navigation_published,
            crates,
            ore_twinkle,
            opening_view_cell: opening_view_cell.or(player_view.map(|(_, cell)| cell)),
            opening_view_coord: player_view.map(|(coord, _)| coord),
            #[cfg(any(test, feature = "test-support"))]
            skirmish_order,
        })
    }

    /// What a post-map step's alliance walks, sight pass and anims left for
    /// the world ([`Simulation::apply_world_follow_ups`]), applied before
    /// the next step reads the world or draws the Scenario RNG (the Secret
    /// Lab and OreTwinkle draws), as gamemd runs it inside that step. None
    /// waits into the first frame, and none is saved.
    fn apply_post_map_step_follow_ups(&mut self, rules: &RuleSet) {
        if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
            self.apply_world_follow_ups(rules, &mut FrameEffects::default());
        }
    }
}

/// `[Basic] FillSilos=`, `Fill_In_Data 0x00684F02..0x00684F7C`: each
/// House of the House array in order takes its Available_Money once as a
/// budget; while that budget exceeds the first Tiberium's `Value=` and
/// Available_Storage (`0x004F69D0`, read each pass) is positive, it gets
/// one unit of tiberium type 0 through GiveTiberium (`0x00684F58`) and
/// the budget loses that Value. The stock GiveTiberium pays cash and
/// stores nothing, so the budget ends the loop; when the money takes its
/// Ares form, a campaign or human House stores each unit in its silos
/// until Available_Storage reaches 0.
///
/// VERA reads GiveTiberium's inputs once per House
/// ([`Self::tiberium_gift`]) and Available_Storage again only after a
/// gift that can store: nothing else in the loop moves them.
///
/// gamemd fails on two inputs, where VERA carries on: with no Tiberium
/// type it reads `Tiberium[0]` without a count check (`0x00684F36`), and
/// VERA fills nothing; and a pass that changes neither the budget (a
/// first `Value=0`) nor Available_Storage repeats forever, so VERA ends
/// that House's fill after it. A negative Value still runs until the
/// budget wraps, as natively.
fn fill_silos(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    rules: &RuleSet,
) {
    let Some(value) = rules
        .tiberium_types
        .types()
        .first()
        .map(|tiberium| tiberium.value)
    else {
        log::warn!(
            "[Basic] FillSilos=yes, but the rules define no Tiberium type to fill the silos with"
        );
        return;
    };
    for owner in houses.order().to_vec() {
        let Some(gift) = tiberium_gift(entities, interner, session, &*houses, owner, 0, rules)
        else {
            continue;
        };
        let Some(house) = houses.get_mut(&owner) else {
            continue;
        };
        let mut budget = house.economy().available_money();
        let mut free = house.available_storage();
        while budget > value && free > 0 {
            let before = free;
            gift.give(
                house.economy_mut(),
                crate::util::native_x87::NativeF32Bits::ONE,
            );
            if gift.stores() {
                free = house.available_storage();
            }
            budget = budget.wrapping_sub(value);
            if value == 0 && free == before {
                break;
            }
        }
    }
}

/// `Post_Map_Init`'s Special-House pass. Before its per-House loop
/// (`0x006869D2..0x00686ACE`), native resolves the literal at `0x00817318`
/// ("Special") as a Country through `HouseTypeClass::FindIndexOfName @
/// 0x005117D0` and takes that Country's first House through
/// `HouseClass::Find_By_Country_Index @ 0x00502D30`
/// (`0x006869AB..0x006869BC`). The loop's tail (`0x00686A9E..0x00686AC1`)
/// then `HouseClass::Make_Ally @ 0x004F9B70`s it with every other
/// registered House, house→Special then Special→house, each with announce
/// 0. The same loop grants the AI opening credits first; neither pass reads
/// what the other writes, so VERA runs them one after the other.
///
/// Native uses the House unchecked: the fixed CreateHouses tail
/// (`crate::sim::scenario_bootstrap::populate_special_houses`) supplies it
/// in every nonzero game mode. The early return only covers rules without
/// a Special Country.
///
/// The whole pass runs inside the object-placement scope because native
/// still holds the ScenarioInit counter `[0xA8E7AC]` here: `CanAlly @
/// 0x00501540` returns before its defeated and remaining-enemy gates
/// (`0x005015A1..0x005015AE`). `Make_Ally` skips its live Paranoid,
/// target and announcement tail (`0x004F9C1F..0x004F9C28`) except in
/// GameMode 4, which skips that bypass. Outside the scope a single-live-
/// House Special would be refused by the leaves-no-enemy gate, which no
/// native start is.
///
/// That arm keeps `Make_Ally`'s sight brackets (`0x004F9B9A`, and
/// `0x004F9C2A..0x004F9C31` jumps to `0x004F9F46`). The starting units
/// already stand (`Generate_Starting_Units @ 0x005D6D80`, called at
/// `0x00686937`), so each admitted call releases (`Map 0x004ADEE0`,
/// ReReveal `0x0070B1D0`) and re-admits (`Map 0x004ADCD0`, UpdateReveal
/// `0x0070AF50`) the sight of every discovered Techno of the player on
/// the player's map. `MapCell 0x004A9CA0` recomputes both edge frames on
/// every call (`0x004A9D09`, `0x004A9D41`), so a starting unit's cells
/// leave the pass with the frames its whole footprint gives, not the
/// ones its Unlimbo's own walk stored.
fn ally_special_house_with_every_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &mut ObjectPlacementScope,
    fog: &mut FogState,
    alliances: &mut HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    input: &ScenarioPostMapInput<'_>,
) {
    let Some(special) = input
        .rules
        .country_index_of_name("Special")
        .and_then(|country| house_by_country_index(interner, &*houses, country, input.rules))
    else {
        return;
    };
    let order = houses.order().to_vec();
    let bracket = object_placement_scope.open();
    {
        for owner in order {
            if owner == special {
                continue;
            }
            make_ally(
                playfield_bounds,
                playfield_size_height,
                &mut *substrate,
                interner,
                terrain_objects,
                session,
                &*object_placement_scope,
                &mut *fog,
                &mut *alliances,
                &mut *sounds,
                projectiles,
                teams,
                &mut *houses,
                &mut *reveal_viewers,
                map,
                &mut *dirty_cells,
                &mut *power_states,
                triggers,
                owner,
                special,
                input.rules,
                Some(input.overlay_registry),
                &mut FrameEffects::default(),
                false,
            );
            make_ally(
                playfield_bounds,
                playfield_size_height,
                &mut *substrate,
                interner,
                terrain_objects,
                session,
                &*object_placement_scope,
                &mut *fog,
                &mut *alliances,
                &mut *sounds,
                projectiles,
                teams,
                &mut *houses,
                &mut *reveal_viewers,
                map,
                &mut *dirty_cells,
                &mut *power_states,
                triggers,
                special,
                owner,
                input.rules,
                Some(input.overlay_registry),
                &mut FrameEffects::default(),
                false,
            );
        }
    }
    object_placement_scope.close(bracket);
}

pub use crate::sim::world::bridge_orchestrator::refresh_bridge_runtime_after_crate_mark;

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    use crate::map::map_file::MapFile;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};

    use crate::rules::ini_parser::IniFile;

    use crate::sim::house_state::HouseState;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::trigger_runtime::{
        attach_object_trigger_tag, classify_map_triggers, initialize_trigger_definitions,
    };

    const MAP_SIZE: u16 = 8;

    fn post_map_rules_and_overlays() -> (RuleSet, OverlayTypeRegistry) {
        let ini = IniFile::from_str(
            "[General]\n\
             TiberiumGrows=yes\n\
             TiberiumSpreads=yes\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Tiberiums]\n\
             0=Riparius\n\
             [Riparius]\n\
             Image=1\n\
             Growth=2200\n\
             GrowthPercentage=.06\n\
             Spread=2200\n\
             SpreadPercentage=.06\n\
             [OverlayTypes]\n\
             0=TIBCELL\n\
             1=WOOD\n\
             2=WATER\n\
             [TIBCELL]\n\
             Tiberium=yes\n\
             [WOOD]\n\
             Crate=yes\n\
             [WATER]\n\
             Crate=yes\n\
             [CrateRules]\n\
             CrateImg=WOOD\n\
             WoodCrateImg=WOOD\n\
             WaterCrateImg=WATER\n\
             CrateMinimum=1\n\
             CrateMaximum=1\n",
        );
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        (
            RuleSet::from_ini(&ini).expect("post-map rules"),
            OverlayTypeRegistry::from_ini(&ini, None),
        )
    }

    fn flat_terrain() -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(MAP_SIZE, MAP_SIZE, |rx, ry| ResolvedTerrainCell {
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_tiberium_cell(rx, ry)
        })
    }

    fn twinkle_rules_and_overlays() -> (RuleSet, OverlayTypeRegistry) {
        rules_and_overlays_with("")
    }

    /// [`twinkle_rules_and_overlays`] with `more` sections or keys.
    fn rules_and_overlays_with(more: &str) -> (RuleSet, OverlayTypeRegistry) {
        let mut ini = IniFile::from_str(
            "[General]\n\
             OreTwinkle=TWNK1\n\
             TiberiumGrows=no\n\
             TiberiumSpreads=no\n\
             [AudioVisual]\n\
             OreTwinkleChance=2\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Tiberiums]\n\
             0=Riparius\n\
             [Riparius]\n\
             Image=1\n\
             Value=25\n\
             [OverlayTypes]\n\
             0=TIBCELL\n\
             [TIBCELL]\n\
             Tiberium=yes\n",
        );
        ini.merge(&IniFile::from_str(more));
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        let mut rules = RuleSet::from_ini(&ini).expect("twinkle rules");
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
            "[TWNK1]\nLoopCount=-1\nRandomLoopDelay=120,300\nDetailLevel=2\nHideIfNoOre=true\nRate=450\n",
        ));
        art.bind_anim_frame_count_for_test("TWNK1", 8);
        rules.replace_art_registry_for_test(art);
        (rules, OverlayTypeRegistry::from_ini(&ini, None))
    }

    fn generic_post_map_input<'a>(
        rules: &'a RuleSet,
        overlays: &'a OverlayTypeRegistry,
        house_roster: &'a HouseRoster,
    ) -> ScenarioPostMapInput<'a> {
        ScenarioPostMapInput {
            map_width: MAP_SIZE,
            map_height: MAP_SIZE,
            fill_silos: false,
            rules,
            overlay_registry: overlays,
            house_roster,
            construction_rules: RulePolicy::stock_campaign(),
            skirmish_session: None,
            campaign_map: None,
            stage_home_global: None,
        }
    }

    #[test]
    fn campaign_opening_view_uses_the_saved_incoming_global_zero() {
        let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("SOV07TMD.MAP")
        else {
            return;
        };
        let map = crate::map::map_file::MapFile::from_bytes(&bytes).unwrap();
        assert_eq!(
            (map.basic.home_cell, map.basic.alt_home_cell),
            (Some(17), Some(699))
        );
        let (rules, overlays) = post_map_rules_and_overlays();
        let roster = HouseRoster::default();
        // FillInData684C9A reads Evade+0, captured from the previous mission
        // by4C6180. It does not read the new Scenario's live global0.
        for (incoming, current, expected) in [(true, false, (107, 109)), (false, true, (149, 148))]
        {
            let mut previous = Simulation::new();
            Simulation::set_trigger_variable(
                &previous.session,
                &mut previous.scenario_rng,
                &mut previous.trigger_runtime,
                true,
                0,
                incoming,
            );
            let record = crate::sim::campaign_carry_over::save_campaign_carry_over(
                &previous.session,
                &previous.houses,
                &previous.trigger_runtime,
            );
            let mut sim = Simulation::from_descriptor(&Default::default());
            sim.session
                .initialize_campaign_startup(1, 7, None, 1, record, None)
                .unwrap();
            Simulation::set_trigger_variable(
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.trigger_runtime,
                true,
                0,
                current,
            );
            let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "", 0);
            let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
                .unwrap()
                .sim;
            let before = crate::sim::world::rng_state(
                &loaded.scenario_rng,
                &loaded.main_rng,
                &loaded.mapgen_rng,
            );
            let mut input = generic_post_map_input(&rules, &overlays, &roster);
            input.campaign_map = Some(&map);
            let output = loaded.finalize_scenario_post_map(input).unwrap();
            assert_eq!(
                output.opening_view_cell,
                Some(expected),
                "incoming={incoming}, current={current}"
            );
            assert_eq!(
                output.opening_view_coord, None,
                "campaigns open on HomeCell"
            );
            assert_eq!(
                crate::sim::world::rng_state(
                    &loaded.scenario_rng,
                    &loaded.main_rng,
                    &loaded.mapgen_rng
                ),
                before
            );
        }
    }

    #[test]
    fn campaign_opening_view_matches_original_new_game_basic_start_rows() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/input_oracle/campaign_start.json",
        ))
        .unwrap();
        let (rules, overlays) = post_map_rules_and_overlays();
        let roster = HouseRoster::default();
        let mut compared = 0;
        for row in native["basic_start"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["alternate"].as_i64() == Some(0))
        {
            let mut map = crate::map::map_file::MapFile::from_bytes(
                b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
            )
            .unwrap();
            let ini = IniFile::from_sections_for_test(["Basic", "Waypoints"].map(|name| {
                let mut section = crate::rules::ini_parser::IniSection::new(name.to_string());
                for (key, value) in row["sections"][name].as_object().unwrap() {
                    section.set(key, value.as_str().unwrap());
                }
                section
            }));
            map.basic = crate::map::basic::parse_basic_section(&ini);
            map.waypoints = crate::map::waypoints::parse_waypoints(&ini);
            // Ordinary NewCampaign cleared Evade; a different AltHome must
            // not alter the selected HomeCell in this shared post-load owner.
            map.basic.alt_home_cell = Some(-1);
            let mut sim = Simulation::from_descriptor(&Default::default());
            sim.session
                .initialize_campaign_startup(
                    1,
                    1,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                )
                .unwrap();
            let before =
                crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            let mut input = generic_post_map_input(&rules, &overlays, &roster);
            input.campaign_map = Some(&map);
            let output = sim.finalize_scenario_post_map(input).unwrap();
            assert_eq!(
                output.opening_view_cell,
                Some((
                    row["cell"][0].as_u64().unwrap() as u16,
                    row["cell"][1].as_u64().unwrap() as u16
                )),
                "{}",
                row["filename"]
            );
            assert_eq!(
                crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                before
            );
            compared += 1;
        }
        assert_eq!(
            compared, 2,
            "alternate1 remains continuation-bound evidence"
        );
    }

    #[test]
    fn campaign_post_map_keeps_the_once_installed_house_graph_and_constructor_cursors() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/input_oracle/campaign_start_houses.json",
        ))
        .unwrap();
        let row = native["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "one_way_allies")
            .unwrap();
        assert_eq!(row["scenario_init"], 2);
        let ini = IniFile::from_sections_for_test(row["sections"].as_object().unwrap().iter().map(
            |(name, values)| {
                let mut section = crate::rules::ini_parser::IniSection::new(name.clone());
                for (key, value) in values.as_object().unwrap() {
                    section.set(key, value.as_str().unwrap());
                }
                section
            },
        ));
        let (rules, overlays) = post_map_rules_and_overlays();
        let roster = crate::map::houses::parse_house_roster(&ini, &[], Some(&rules));
        let mut sim = Simulation::new();
        sim.session
            .initialize_campaign_startup(
                1,
                1,
                None,
                0,
                crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                None,
            )
            .unwrap();
        crate::sim::scenario_bootstrap::initialize_map_roster_houses(
            &mut sim,
            &roster,
            &rules,
            Some(&ini),
        );
        assert!(crate::map::houses::is_allied_with(
            sim.house_alliances.as_map(),
            "A",
            "B"
        ));
        assert!(!crate::map::houses::is_allied_with(
            sim.house_alliances.as_map(),
            "B",
            "A"
        ));
        let alliances = sim.house_alliances.as_map().clone();
        let order = sim.houses.order().to_vec();
        let house_ids: Vec<_> = order
            .iter()
            .map(|owner| sim.houses[owner].native_unique_id())
            .collect();
        let rng = crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        let ids = sim.native_unique_ids.as_ref().unwrap().current_raw();
        let absent_late_roster = HouseRoster::default();
        let output = sim
            .finalize_scenario_post_map(generic_post_map_input(
                &rules,
                &overlays,
                &absent_late_roster,
            ))
            .unwrap();
        assert_eq!(sim.house_alliances.as_map(), &alliances);
        assert_eq!(sim.houses.order(), order);
        assert_eq!(
            order
                .iter()
                .map(|owner| sim.houses[owner].native_unique_id())
                .collect::<Vec<_>>(),
            house_ids
        );
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng
        );
        // Original68503B constructs GasCloudSys even without OreTwinkle.
        // It spends one ID after the House pass, never another House/Super ID.
        assert_eq!(
            output.ore_twinkle,
            crate::sim::ore_twinkle::OreTwinkleReceipt {
                particle_system_id_consumed: true,
                ..Default::default()
            }
        );
        assert_eq!(
            sim.native_unique_ids.as_ref().unwrap().current_raw(),
            ids.wrapping_add(1)
        );
    }

    /// `FUN_00684C30 @ 0x0068504D..0x006850F3`: one `RandomRanged(0, N-1)`
    /// Scenario draw per resource cell in `CellIterator` order, one native ID
    /// for the GasCloudSys particle system first, and one `AnimClass` per zero
    /// roll at the cell centre with draw flags 0x600.
    #[test]
    fn post_load_ore_twinkle_pass_rolls_each_resource_cell_in_native_order() {
        use crate::sim::native_identity::build_noncampaign_fresh_id_prefix;
        use crate::sim::ore_twinkle::OreTwinkleReceipt;
        use crate::sim::rng::SimRng;

        let (rules, overlays) = twinkle_rules_and_overlays();
        let seed = 0x0037_7EA5;
        let mut sim = Simulation::with_seed(seed);
        sim.session.set_map_width_for_test(MAP_SIZE);
        sim.session.set_map_height_for_test(MAP_SIZE);
        sim.map.resolved_terrain = Some(flat_terrain());
        let mut overlay_grid = OverlayGrid::new(MAP_SIZE, MAP_SIZE);
        // The (8,8) fixed-grid diamond admits only x+y > 8 here; the cells are
        // deliberately listed out of native order.
        let ore_cells: [(u16, u16); 4] = [(7, 7), (3, 7), (7, 2), (5, 4)];
        for (rx, ry) in ore_cells {
            overlay_grid.place_overlay(rx, ry, 0, 3);
        }
        // Outside the native diamond: never visited, never rolled.
        overlay_grid.place_overlay(1, 1, 0, 3);
        sim.map.overlay_grid = Some(overlay_grid);
        sim.native_unique_ids =
            Some(build_noncampaign_fresh_id_prefix(0, 0, 0, 0, 0, 0, 1, 1).into_cursor());
        let native_before = sim
            .native_unique_ids
            .as_ref()
            .expect("native cursor")
            .current_raw();
        let main_before = sim.main_rng.state();
        let roster = HouseRoster::default();

        let output = sim
            .finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();

        let native_order: Vec<(u16, u16)> =
            crate::map::authored_overlay::NativeOverlayMapShape::new(8, 8)
                .recalc_cells()
                .into_iter()
                .filter_map(|(x, y)| {
                    let cell = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
                    ore_cells.contains(&cell).then_some(cell)
                })
                .collect();
        assert_eq!(native_order, vec![(5, 4), (7, 2), (3, 7), (7, 7)]);
        let mut expected = SimRng::new(seed);
        let mut expected_spawns = Vec::new();
        for cell in &native_order {
            if expected.next_range_u32_inclusive(0, 1) == 0 {
                expected_spawns.push(*cell);
            }
        }
        assert!(
            !expected_spawns.is_empty() && expected_spawns.len() < native_order.len(),
            "seed must exercise both roll outcomes: {expected_spawns:?}"
        );
        assert_eq!(sim.scenario_rng.state(), expected.state());
        assert_eq!(
            sim.main_rng.state(),
            main_before,
            "Main RNG is absent from this corridor"
        );
        assert_eq!(
            output.ore_twinkle,
            OreTwinkleReceipt {
                resource_cells_rolled: 4,
                spawned: expected_spawns.len() as u32,
                spawn_failures: 0,
                particle_system_id_consumed: true,
            }
        );
        let anims: Vec<((i32, i32, i32), i32, u32)> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                (
                    (
                        anim.world_coord().x,
                        anim.world_coord().y,
                        anim.world_coord().z,
                    ),
                    anim.native_unique_id(),
                    anim.draw_flags(),
                )
            })
            .collect();
        let expected_anims: Vec<((i32, i32, i32), i32, u32)> = expected_spawns
            .iter()
            .enumerate()
            .map(|(index, (rx, ry))| {
                (
                    (i32::from(*rx) * 256 + 128, i32::from(*ry) * 256 + 128, 0),
                    // One ID for the particle system, then one per twinkle.
                    native_before.wrapping_add(2 + index as u32) as i32,
                    0x600,
                )
            })
            .collect();
        assert_eq!(anims, expected_anims);
    }

    /// Rules for `[Basic] FillSilos=`: Riparius, the first Tiberium, worth
    /// `value` (no `[Tiberiums]` type when `None`), and a SILO of `storage`.
    fn fill_silos_rules(value: Option<i32>, storage: i32) -> RuleSet {
        let tiberium = value.map_or(String::new(), |value| {
            format!("[Tiberiums]\n0=Riparius\n[Riparius]\nValue={value}\n")
        });
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "{tiberium}[BuildingTypes]\n0=SILO\n[SILO]\nStrength=300\nStorage={storage}\n"
        )))
        .unwrap()
    }

    /// Registers House `name` holding `credits`, with a SILO when `silo`.
    fn fill_silos_house(
        sim: &mut Simulation,
        rules: &RuleSet,
        (name, human, credits, silo): (&str, bool, i32, bool),
    ) -> crate::sim::intern::InternedId {
        let owner = sim.interner.intern(name);
        let cell = 2 + 3 * sim.houses.order().len() as u16;
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, human, credits, 10,
            ));
        if silo {
            sim.spawn_object("SILO", name, cell, cell, 0, rules)
                .unwrap();
        }
        owner
    }

    /// The post-map pass with `[Basic] FillSilos=` set to `fill`.
    fn finish_with_fill_silos(sim: &mut Simulation, rules: &RuleSet, fill: bool) {
        let overlays = OverlayTypeRegistry::from_ini(&IniFile::from_str(""), None);
        let roster = HouseRoster::default();
        let mut input = generic_post_map_input(rules, &overlays, &roster);
        input.fill_silos = fill;
        sim.finalize_scenario_post_map(input).unwrap();
    }

    /// `Fill_In_Data 0x00684F02..0x00684F7C` with the stock GiveTiberium
    /// against the native rows of `tools/house_money_oracle.py`: the flag,
    /// the capacity, the budget against Value, a negative Value's wrap and
    /// the score's.
    #[test]
    fn fill_silos_matches_the_original() {
        let corpus: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/house_money_oracle.json"))
                .unwrap();
        let int = |value: &serde_json::Value| i32::try_from(value.as_i64().unwrap()).unwrap();
        let rows = corpus["fill_silos"].as_array().unwrap();
        for row in rows {
            assert_eq!(
                row["income_ppm"], 1_000_000,
                "IncomeMult 1.0 without a country"
            );
            let capacity = int(&row["capacity"]);
            let rules = fill_silos_rules(Some(int(&row["value"])), capacity);
            let mut sim = Simulation::new();
            let house = ("Americans", false, int(&row["balance"]), capacity != 0);
            let owner = fill_silos_house(&mut sim, &rules, house);
            let economy = sim.houses.get_mut(&owner).unwrap().economy_mut();
            economy.set_score_for_test(int(&row["score"]));
            economy.set_spent_for_test(int(&row["spent"]));
            finish_with_fill_silos(&mut sim, &rules, row["enabled"].as_bool().unwrap());
            let economy = sim.houses[&owner].economy();
            let expected = &row["expected"];
            assert_eq!(
                (economy.credits(), economy.score(), economy.spent_credits()),
                (
                    int(&expected["balance"]),
                    int(&expected["score"]),
                    int(&expected["spent"])
                ),
                "{}",
                row["name"]
            );
        }
        assert_eq!(rows.len(), 9);
    }

    /// With the money in its Ares form FillSilos gives through Ares'
    /// GiveTiberium (`10024290`): a human House's units fill its silos until
    /// Available_Storage (`0x004F69D0`) reaches 0, scoring 5 each and paying
    /// nothing, while a computer House in a skirmish is paid cash.
    #[test]
    fn ares_fill_silos_fills_a_human_house_silos() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = fill_silos_rules(Some(25), 3);
        let mut sim = Simulation::new();
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        let human = fill_silos_house(&mut sim, &rules, ("Americans", true, 5000, true));
        let computer = fill_silos_house(&mut sim, &rules, ("Russians", false, 5000, true));
        finish_with_fill_silos(&mut sim, &rules, true);
        let stored = |owner| {
            let economy = sim.houses[&owner].economy();
            let store = economy.ares_storage().house_store().total_amount();
            (store, economy.credits(), economy.score())
        };
        assert_eq!(stored(human), (3, 5000, 15));
        assert_eq!(stored(computer), (0, 9975, 995));
    }

    /// Rules without a `[Tiberiums]` type leave FillSilos nothing to give:
    /// gamemd reads `Tiberium[0]` unchecked (`0x00684F36`); VERA fills
    /// nothing and the scenario starts.
    #[test]
    fn fill_silos_without_a_tiberium_type_fills_nothing() {
        let rules = fill_silos_rules(None, 1);
        assert!(rules.tiberium_types.types().is_empty());
        let mut sim = Simulation::new();
        let owner = fill_silos_house(&mut sim, &rules, ("Americans", false, 5000, true));
        finish_with_fill_silos(&mut sim, &rules, true);
        let economy = sim.houses[&owner].economy();
        assert_eq!((economy.credits(), economy.score()), (5000, 0));
    }

    struct TaggedStartingView {
        sim: Simulation,
        rules: RuleSet,
        overlays: OverlayTypeRegistry,
        enemy: u64,
        player: crate::sim::intern::InternedId,
    }

    fn tagged_starting_view(campaign_startup: bool) -> TaggedStartingView {
        let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[Countries]\n\
             0=Americans\n\
             1=French\n\
             [Americans]\n\
             [French]\n\
             [VehicleTypes]\n\
             0=TAGUNIT\n\
             [TAGUNIT]\n\
             Strength=100\n\
             Speed=6\n\
             SpeedType=Track\n\
             MovementZone=Normal\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [ENGINEER]\n\
             Sight=0\n\
             [OverlayTypes]\n\
             239=WOOD\n\
             [WOOD]\n\
             Crate=yes\n\
             [CrateRules]\n\
             WoodCrateImg=WOOD\n\
             CrateMinimum=1\n\
             CrateMaximum=1\n\
             [Tiberiums]\n\
             0=Riparius\n\
             [Riparius]\n\
             Image=1\n\
             Value=25\n\
             [General]\n\
             TiberiumGrows=no\n\
             TiberiumSpreads=no\n",
        );
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        sim.session.set_game_mode(ScenarioGameMode::Campaign);
        if campaign_startup {
            sim.session
                .initialize_campaign_startup(
                    0,
                    1,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                )
                .expect("campaign startup");
        }
        for (index, name, human) in [(0, "Americans", true), (1, "French", false)] {
            let owner = sim.interner.intern(name);
            sim.houses.register(HouseState::new(
                owner,
                index,
                Some(owner),
                human,
                10_000,
                10,
            ));
        }
        let player = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(player));
        sim.session.game_options_mut_for_test().fog_of_war = true;
        sim.fog.set_width_for_test(32);
        sim.fog.set_height_for_test(32);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));

        // E1 Sight=5; four cells apart, so Fill_In_Data's first walk sees him.
        // Spawn with zero sight: otherwise Unlimbo would discover the enemy
        // before the Tag is attached, and the load would have nothing to fire.
        let enemy = sim
            .spawn_object("TAGUNIT", "French", 20, 10, 0, &rules)
            .unwrap();
        let scout = sim
            .spawn_object("ENGINEER", "Americans", 16, 10, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(scout)
            .unwrap()
            .seldom
            .sight
            .set_vision_range_for_test(5);
        // Generate_Starting_Units leaves each starting Techno discovered on
        // its owner's map; without that mark the first sight walk skips its
        // own source and this test would never reach the enemy. Direct
        // spawn_object does not set the playfield membership that map load
        // gives every placed Techno.
        for id in [enemy, scout] {
            sim.substrate
                .entities
                .status_mut_for_test(id)
                .unwrap()
                .set_in_playfield_for_test(true);
        }
        crate::sim::arena_fixture::discover(&mut sim, scout);

        let map = MapFile::from_bytes(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=0,0,32,32\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
             [Triggers]\nFOUND=French,<none>,Found,0,1,1,1,0\n\
             [Events]\nFOUND=1,4,0,0\n[Tags]\nTAG=0,Found,FOUND\n\
             [Actions]\nFOUND=1,108,0,0,0,0,0,0,A\n[Waypoints]\n0=14014\n"
                .as_bytes(),
        )
        .unwrap();
        initialize_trigger_definitions(
            &sim.session,
            &mut sim.trigger_runtime,
            &map,
            &crate::rules::team_ai_ini::TeamAiIniRegistry::from_sources(
                &IniFile::empty(),
                &map.ini,
                RulePolicy::stock_campaign(),
            ),
            None,
            None,
            None,
        );
        classify_map_triggers(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &mut sim.trigger_runtime,
            &rules,
        );
        sim.session.install_waypoints(&map.waypoints);
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            enemy,
            Some("TAG"),
        );

        TaggedStartingView {
            sim,
            rules,
            overlays,
            enemy,
            player,
        }
    }

    fn crate_count(sim: &Simulation, rules: &RuleSet) -> usize {
        let grid = sim.map.overlay_grid.as_ref().unwrap();
        (0..32u16)
            .flat_map(|y| (0..32u16).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                grid.cell(x, y).overlay_id.is_some_and(|id| {
                    rules
                        .overlay_registry()
                        .flags(id)
                        .is_some_and(|flags| flags.crate_type)
                })
            })
            .count()
    }

    #[test]
    fn load_time_initial_sight_does_not_fire_a_discovered_tag() {
        let TaggedStartingView {
            mut sim,
            rules,
            overlays,
            enemy,
            player,
        } = tagged_starting_view(true);

        assert_eq!(crate_count(&sim, &rules), 0, "no crate before the load");
        assert!(
            !crate::sim::world::lifecycle::techno_discovered_by_viewer(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                enemy,
                player
            ),
            "the enemy is not discovered before the load"
        );

        let roster = HouseRoster::default();
        let mut input = generic_post_map_input(&rules, &overlays, &roster);
        input.map_width = 32;
        input.map_height = 32;
        sim.finalize_scenario_post_map(input)
            .expect("post-map initialization");
        sim.apply_world_follow_ups(&rules, &mut FrameEffects::default());

        assert_eq!(
            crate_count(&sim, &rules),
            0,
            "ScenarioInit's first sight walk must not raise the Discovered Tag"
        );
        assert!(
            crate::sim::world::lifecycle::techno_discovered_by_viewer(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                enemy,
                player
            ),
            "the starting view must have discovered the enemy"
        );
    }

    #[test]
    fn map_house_alliances_see_scenario_init_in_production_finalize() {
        let TaggedStartingView {
            mut sim,
            rules,
            overlays,
            enemy,
            player,
        } = tagged_starting_view(false);
        let roster = crate::map::houses::parse_house_roster(
            &IniFile::from_str(
                "[Houses]\n\
                 0=Americans\n\
                 1=French\n\
                 [Americans]\n\
                 Country=Americans\n\
                 Allies=French\n\
                 [French]\n\
                 Country=French\n",
            ),
            &rules.color_schemes,
            Some(&rules),
        );
        assert_eq!(roster.houses.len(), 2);
        assert!(
            !crate::sim::world::lifecycle::techno_discovered_by_viewer(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                enemy,
                player
            ),
            "the enemy is not discovered before the map House pass"
        );

        let mut input = generic_post_map_input(&rules, &overlays, &roster);
        input.map_width = 32;
        input.map_height = 32;
        sim.finalize_scenario_post_map(input)
            .expect("post-map initialization");
        sim.apply_world_follow_ups(&rules, &mut FrameEffects::default());

        assert_eq!(
            crate_count(&sim, &rules),
            0,
            "the map House alliance walk must run under ScenarioInit"
        );
        assert!(
            crate::sim::world::lifecycle::techno_discovered_by_viewer(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                enemy,
                player
            ),
            "the map House walk must still record the discovery"
        );
    }

    #[test]
    fn launch_house_alliances_see_scenario_init_in_production_finalize() {
        let TaggedStartingView {
            mut sim,
            rules,
            overlays,
            player,
            ..
        } = tagged_starting_view(false);
        sim.session.set_game_mode(ScenarioGameMode::Wol);
        assert_eq!(
            crate_count(&sim, &rules),
            0,
            "no crate before the launch pass"
        );

        // Both launch seats share Team 0, so the launch alliance map turns
        // the tagged French enemy into an ally while its sight walk runs.
        let mut session = crate::skirmish_launch::battle_session("launch-tag.map", &[]);
        session.humans[0].name = "Americans".to_string();
        session.humans[0].slot.team = crate::skirmish_launch::LaunchTeam::Team(0);
        let mut french = session.humans[0].clone();
        french.name = "French".to_string();
        french.raw_slot_index = Some(1);
        french.slot.color_index = 1;
        session.humans.push(french);
        let launch = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(session)
            .expect("launch fixture is fully resolved");

        let roster = HouseRoster::default();
        let mut input = generic_post_map_input(&rules, &overlays, &roster);
        input.map_width = 32;
        input.map_height = 32;
        input.skirmish_session = Some(&launch);
        sim.finalize_scenario_post_map(input)
            .expect("post-map initialization");
        sim.apply_world_follow_ups(&rules, &mut FrameEffects::default());

        assert_eq!(
            crate_count(&sim, &rules),
            0,
            "the launch alliance walk must run under ScenarioInit"
        );
        let french_owner = sim.interner.get("French").expect("French launch house");
        assert!(
            sim.house_alliances
                .is_allied(&sim.interner, player, french_owner),
            "the launch alliance graph must be installed"
        );
    }

    /// A random map timer (event 51) draws once the map's objects stand. In a
    /// match played from a CnCNet recording it waits, as in the original
    /// (`0x00684D47`), until the secret labs have their choice (`0x00686AFE`),
    /// and still draws before the ore rolls for its twinkles (`0x0068504D`).
    #[test]
    fn a_recorded_map_timer_draws_between_the_secret_labs_and_the_ore_twinkles() {
        use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
        use crate::rules::recording_rules::RecordingRules;
        use crate::sim::rng::trace_draws;

        let map = MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,8,8\nLocalSize=0,0,8,8\n\
              [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
              [Triggers]\nT=French,<none>,Later,0,1,1,1,0\n[Events]\nT=1,51,0,1000\n\
              [Actions]\nT=1,55,0,0,0,0,0,0,A\n[Tags]\nTAG=0,Later,T\n",
        )
        .unwrap();
        for client in [None, Some(V9_5_3), Some(V9_5_4)] {
            let (mut rules, overlays) = rules_and_overlays_with(
                "[InfantryTypes]\n0=E1\n1=E2\n2=E3\n[BuildingTypes]\n0=LAB\n\
                 [LAB]\nStrength=100\nSecretLab=yes\n[General]\nSecretInfantry=E1,E2,E3\n",
            );
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let mut sim = Simulation::with_seed(0x51);
            sim.session.set_game_mode(ScenarioGameMode::Skirmish);
            sim.session.set_map_width_for_test(MAP_SIZE);
            sim.session.set_map_height_for_test(MAP_SIZE);
            let mut ore = OverlayGrid::new(MAP_SIZE, MAP_SIZE);
            for (rx, ry) in [(7, 7), (3, 7)] {
                ore.place_overlay(rx, ry, 0, 3);
            }
            let ((), draws) = trace_draws(|| {
                crate::sim::runtime::populate_staged_fixture(
                    &mut sim,
                    &map,
                    &flat_terrain(),
                    "TEMPERATE",
                    &rules,
                    Some(&overlays),
                    Some(ore),
                    crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
                    &crate::sim::scenario_session::ScenarioDescriptor::default(),
                    None,
                    |sim| {
                        let owner = sim.interner.intern("French");
                        sim.houses
                            .register(HouseState::new(owner, 0, Some(owner), false, 0, 10));
                    },
                )
                .unwrap();
                sim.spawn_object_limbo_at_height("LAB", "French", 5, 4, 0, 0, &rules)
                    .unwrap();
                let roster = HouseRoster::default();
                sim.finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
                    .unwrap();
                // Another pass finds the timer registered.
                sim.classify_map_triggers(&rules);
            });
            let sources = [
                "assign_secret_lab_production",
                "shared_trigger_tag",
                "run_post_load_ore_twinkle_pass",
            ];
            let mut order: Vec<_> = draws
                .iter()
                .filter_map(|draw| {
                    let callers = draw["callers"].as_str().unwrap();
                    sources.iter().position(|source| callers.contains(source))
                })
                .collect();
            order.dedup();
            let expected = if client.is_some() {
                [0, 1, 2]
            } else {
                [1, 0, 2]
            };
            assert_eq!(order, expected, "{client:?}");
        }
    }
}
