//! Trigger action execution: TAction's House selection and helpers, the
//! talk bubble, and the action-family handlers behind
//! `execute_live_trigger_action`.

use super::{
    ACTION_ANNOUNCE_LOSE, ACTION_ANNOUNCE_WIN, ACTION_CENTER_CAMERA,
    ACTION_CHANGE_VISIBLE_MAP_AREA, ACTION_CLEAR_ALTERNATE_BASE, ACTION_CLEAR_GLOBAL,
    ACTION_CLEAR_LOCAL, ACTION_DAMAGE_AT_WAYPOINT, ACTION_DISABLE_TRIGGER, ACTION_ENABLE_TRIGGER,
    ACTION_END_SCENARIO, ACTION_FORCE_TRIGGER, ACTION_JUMP_CAMERA, ACTION_PLAY_SOUND,
    ACTION_PLAY_SOUND_AT_WAYPOINT, ACTION_SET_ALTERNATE_BASE, ACTION_SET_GLOBAL, ACTION_SET_LOCAL,
    ACTION_SET_SUPER_CHARGE_PERCENTAGE, DefinitionReference, RuntimeAction, TagAttachment,
    ThemeRequest, TriggerActionContext, TriggerEffect, parse_visible_map_area,
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_value::crt_atoi;
use crate::sim::anim_class::trigger_drop_zone_flare;
use crate::sim::anim_class::trigger_meteor_shower;
use crate::sim::anim_class::trigger_play_anim_at_waypoint;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::publish_global_lighting;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::particles::spawn::trigger_create_particle_system_at_waypoint;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::chrono_screen::start_chrono_screen;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::ares::ares_execute_action;
use crate::sim::trigger_runtime::lifecycle::trigger_difficulty;
use crate::sim::vision::FogState;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::emit_trigger_sound;
use crate::sim::world::grow_shroud;
use crate::sim::world::home_camera_coordinate;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::house_cheer;
use crate::sim::world::request_player_outcome;
use crate::sim::world::reveal_talk_bubble_actor;
use crate::sim::world::set_spotlight_behavior;
use crate::sim::world::trigger_chemical_strike;
use crate::sim::world::trigger_conceal_area;
use crate::sim::world::trigger_explosion_at_waypoint;
use crate::sim::world::trigger_nuke_strike;
use crate::sim::world::trigger_play_sound_at_random_waypoint;
use crate::sim::world::trigger_play_voxel_anim_at_waypoint;
use crate::sim::world::trigger_reveal_at_waypoint;
use crate::sim::world::trigger_waypoint_coord;
use crate::sim::world::trigger_waypoint_location;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use std::collections::BTreeSet;

/// `TalkBubble::SetObjectAndFrame @ 0x0070F120`, called by trigger
/// action 105 and team script action 52. A null object or frame 0 clears
/// the bubble (`0x0070F194..0x0070F1CC`); otherwise it shows `frame` over
/// `actor` for `TalkBubbleTime` (Rules `+0x1800`).
pub(crate) fn talk_bubble_set_object_and_frame(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    actor: Option<u64>,
    frame: i32,
    context: crate::sim::world::UninitContext<'_>,
) {
    let actor = actor.filter(|_| frame != 0);
    let duration = if actor.is_some() {
        context.rules().general.talk_bubble_time
    } else {
        0
    };
    //70F134/13A/173 commits the request BEFORE Map callbacks. A nested
    //105 from discovery must win.
    trigger_effects.emit_all(vec![TriggerEffect::TalkBubble {
        actor,
        value: if actor.is_some() { frame } else { 0 },
        duration,
    }]);
    if let Some(actor) = actor {
        //70F159..70F189: flags0/0/0/1/1, current player (not the Team
        //owner), literal radius2, including negative values.
        reveal_talk_bubble_actor(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            actor,
            context,
        );
    }
}

/// Shared country selection in6E0AA0/6E0B60/6E3120/6E3180..6E32A0.
///0x2325 (8997) invokes original726910's retained live+2C getter, not Spring's
///incoming authored House. The special/Country lookup has one world owner.
/// Executed controls: trigger_all_change_house.json (Steam gamemd).
pub(super) fn live_action_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    triggers: &TriggerRuntime,
    live: usize,
    value: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    if value == 0x2325 {
        triggers.trigger(live)?.retained_house
    } else if value == -1 {
        None
    } else {
        house_by_trigger_selector(interner, session, houses, value, rules)
    }
}

/// The House of Phobos' superweapon actions: -1 is a random player still in
/// the game, -2 the first neutral House, -3 a random human player still in the
/// game, and any other number selects as in the original's House actions.
pub(super) fn phobos_super_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    scenario_rng: &mut crate::sim::rng::SimRng,
    selector: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    let order = || houses.order().iter().copied();
    if selector == -2 {
        return order().find(|id| {
            houses
                .get(id)
                .is_some_and(|house| house.multiplay_passive())
        });
    }
    if selector != -1 && selector != -3 {
        return house_by_trigger_selector(interner, session, houses, selector, rules);
    }
    let players: Vec<_> = order()
        .filter(|id| {
            houses.get(id).is_some_and(|house| {
                !house.is_defeated()
                    && !session.is_observer_house(*id)
                    && if selector == -1 {
                        !house.multiplay_passive()
                    } else {
                        house.is_controlled_by_human(session.rule_policy())
                    }
            })
        })
        .collect();
    let last = i32::try_from(players.len()).ok()? - 1;
    (last >= 0).then(|| players[scenario_rng.next_range_i32_inclusive(0, last) as usize])
}

/// Resolves the live Trigger's numeric House selector (`6E45E0`) for a live
/// Trigger index already admitted by the caller.
fn selected_action_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    triggers: &TriggerRuntime,
    context: TriggerActionContext,
    value: Option<i32>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    live_action_house(
        interner,
        session,
        houses,
        triggers,
        context.live_index?,
        value?,
        rules,
    )
}

/// Result of one stock action-family match: `Some(result)` is the arm's
/// explicit early return; `None` is an arm that completed and reaches
/// Execute's trailing `true`.
type TriggerActionOutcome = Option<bool>;

/// Values every stock Execute arm reads, destructured under its original local
/// names by the action-family handlers.
#[derive(Clone, Copy)]
struct TriggerActionInput<'a> {
    context: TriggerActionContext,
    entry: &'a crate::map::actions::ActionEntry,
    reference: Option<DefinitionReference>,
    value: Option<i32>,
    sound: Option<&'a crate::rules::sound_ini::SoundReference>,
    rules: &'a crate::rules::ruleset::RuleSet,
    overlay_registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
}

/// Owners the scenario-action family reads or writes, so the handler does not
/// take the whole simulation.
struct ScenarioActionOwners<'a> {
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    session: &'a mut ScenarioSession,
    fog: &'a FogState,
    house_alliances: &'a crate::sim::house_diplomacy::HouseAlliances,
    trigger_effects: &'a mut FrameChannel<TriggerEffect>,
    sound_events: &'a mut FrameChannel<SimSoundEvent>,
    houses: &'a mut Houses,
    terrain: Option<&'a ResolvedTerrainGrid>,
    super_weapons: &'a crate::sim::superweapon::SuperWeapons,
    ore_growth_config: &'a mut crate::sim::ore_growth::OreGrowthConfig,
    type_tech_levels: &'a mut crate::sim::world::TypeTechLevels,
    lighting_sources: &'a mut crate::sim::light_sources::LightingSources,
    lightning_storm: &'a mut crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &'a mut crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
}

impl Simulation {
    /// Action36/6E0B60..6E0C91, Steam gamemd. Two forward mutable
    /// Techno-array passes put Powered/PoweredSpecial Buildings last, then
    /// run their original4549B0 dispatcher even for a same-owner callback.
    /// No own RNG, timer or detach; ChangeOwner and operational consumers
    /// retain their lifecycle/side effects. No extra Alive/limbo filter here.
    fn trigger_change_all_house_objects(
        &mut self,
        owner: crate::sim::intern::InternedId,
        target: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut found = false;
        for powered_pass in [false, true] {
            let mut ordinal = 0;
            while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                    let powered = entity.category().is_structure()
                        && self
                            .interner
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| object.powered || object.powered_special);
                    entity.owner() == owner && powered == powered_pass
                });
                if eligible {
                    self.change_owner_with_rules(id, target, rules, registry, effects);
                    if powered_pass {
                        self.dispatch_building_operational(id, rules, registry, effects);
                    }
                    found = true;
                }
                ordinal += 1;
            }
        }
        found
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn trigger_change_all_house_objects_for_test(
        &mut self,
        owner: crate::sim::intern::InternedId,
        target: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        let mut effects = FrameEffects::default();
        self.trigger_change_all_house_objects(owner, target, rules, None, &mut effects)
    }
}

///Tag6E5380: identity membership of a live Trigger in the Tag's chain.
pub(super) fn tag_contains_live_trigger(
    triggers: &TriggerRuntime,
    attachment: TagAttachment,
    live: usize,
) -> bool {
    triggers
        .attachments
        .get(&attachment)
        .and_then(|&tag| triggers.tag(tag))
        .is_some_and(|tag| tag.triggers.contains(&live))
}

impl Simulation {
    ///TActionCreateBuilding6E4200. Cell486840 runs BEFORE Type+8C45E880;
    ///130's corresponding lookup is after construction. Both callers use
    ///the unique458A80 foundation-clearing placement and ordinary lifecycle.
    fn trigger_create_building_at_waypoint(
        &mut self,
        owner: crate::sim::intern::InternedId,
        waypoint: i32,
        type_name: &str,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(at) = self.session.waypoint_cell(waypoint) else {
            return false;
        };
        let coord = self.map.resolved_terrain.as_ref().and_then(|terrain| {
            let cells = NativeCellQuery::canonical(terrain);
            crate::sim::cell_kernel::native_cell_own_coords(cells.lookup(at), &cells).map(
                |(x, y, z)| crate::sim::components::DriveCoord {
                    x: x as i32,
                    y: y as i32,
                    z: z as i32,
                },
            )
        });
        let Some(coord) = coord else {
            return false;
        };
        let Some(object) = rules.object(type_name).filter(|object| {
            object.category == crate::rules::object_type::ObjectCategory::Building
        }) else {
            return false;
        };
        let Some(created) = self.construct_object_limbo_at_height(
            object.id.as_str(),
            owner,
            0,
            0,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            return false;
        };
        if self
            .place_building_with_cleared_foundation(
                created,
                coord,
                0,
                rules,
                overlay_registry,
                frame_effects,
            )
            .is_none()
        {
            //6E42A5 repeats F8 even when458A80 has already rejected/UnInited.
            self.uninit_with_context(
                created,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
            return false;
        }
        self.grand_opening(
            created,
            false,
            false,
            rules,
            overlay_registry,
            frame_effects,
        );
        // Wasm module `Birth` (RFC 0001 appendix 4.3) after 6E4200's
        // Grand_Opening.
        self.raise_module_event(rules, frame_effects, ModuleEvent::birth(created, None));
        true
    }

    /// [`Self::apply_live_trigger_action`] for live trigger `live_index` (none
    /// for an action no live instance runs) on behalf of `incoming_house`,
    /// with no event input.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_live_trigger_action_for_test(
        &mut self,
        action: &RuntimeAction,
        live_index: Option<usize>,
        incoming_house: Option<crate::sim::intern::InternedId>,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.apply_live_trigger_action(
            action,
            TriggerActionContext::for_test(live_index, incoming_house),
            effects,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    /// [`Self::apply_live_trigger_action`] with the context a dispatch gives
    /// TriggerType `type_index`'s actions: its owner as the incoming House,
    /// with no event input.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_trigger_type_action_for_test(
        &mut self,
        action: &RuntimeAction,
        type_index: usize,
        live_index: Option<usize>,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let context =
            TriggerActionContext::of_trigger_type_for_test(self, type_index, live_index, rules);
        self.apply_live_trigger_action(
            action,
            context,
            effects,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    pub(crate) fn apply_live_trigger_action(
        &mut self,
        action: &RuntimeAction,
        context: TriggerActionContext,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.trigger_runtime.stop_before_action == Some(action.entry.kind) {
            std::panic::panic_any(action.entry.kind);
        }
        #[cfg(any(test, feature = "test-support"))]
        self.trigger_runtime
            .action_trace
            .push((action.entry.kind, action.value.unwrap_or(0)));
        // Force22 must stay outside Execute's large nonrecursive action frame.
        // Even a finite authored chain otherwise multiplies that frame until a
        // client with a smaller thread stack aborts before the depth guard.
        if action.entry.kind == ACTION_FORCE_TRIGGER {
            if let Some(DefinitionReference::Trigger(target)) = action.reference {
                super::dispatch::TriggerDispatch::new(
                    self,
                    effects,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
                .run_forced_triggers(target, 0);
            }
            return true;
        }
        let handled = self.execute_live_trigger_action(
            action,
            context,
            effects,
            rules,
            overlay_registry,
            frame_effects,
        );
        // Execute's arms leave the notes their calls leave (an explosion's
        // area damage, a strike's bullets) for this drain, right after
        // Execute returns, as each arm's own drain did before its return:
        // Execute's large frame then stays off the recursion an area
        // damage's Tag callbacks start (Execute42 -> AreaDamage ->
        // ObjectHealth -> Tag -> Spring), as Force22's does above.
        self.apply_call_follow_ups(rules, frame_effects);
        handled
    }

    /// `Execute` for one stock action kind. Ares hooks run first; each
    /// action family keeps the native arm order, early returns and comments
    /// in its own handler.
    // Keep this frame out of the Force22 recursion path, also in optimized
    // builds. The common dispatcher above owns tracing, forced dispatch and
    // the drain of the notes an arm's calls leave; an arm drains only between
    // two calls.
    #[inline(never)]
    fn execute_live_trigger_action(
        &mut self,
        action: &RuntimeAction,
        context: TriggerActionContext,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        // Ares 3.0 TActionExt::Execute (100396C0, hook 0x6DD8D7) answers its
        // own kinds before the stock switch.
        if rules.ares_form()
            && let Some(handled) = ares_execute_action(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.houses,
                &self.map,
                &mut self.power_states,
                &self.trigger_runtime,
                action,
                context,
                effects,
                rules,
                overlay_registry,
            )
        {
            return handled;
        }
        let input = TriggerActionInput {
            context,
            entry: &action.entry,
            reference: action.reference,
            value: action.value,
            sound: action.sound.as_ref(),
            rules,
            overlay_registry,
        };
        let outcome = match action.entry.kind {
            6
            | 74
            | 75
            | 9
            | 38
            | 3
            | 13
            | 113
            | 126
            | 130
            | 119..=122
            | 37
            | 123
            | 124
            | 36
            | 14 => self.execute_house_selector_action(input, effects, frame_effects),
            128
            | 131
            | 30
            | 35
            | 76..=79
            | ACTION_SET_ALTERNATE_BASE
            | ACTION_CLEAR_ALTERNATE_BASE => {
                self.execute_house_action(input, effects, frame_effects)
            }
            12
            | 70
            | 5
            | 104
            | 4
            | 7
            | 80
            | 107
            | ACTION_ENABLE_TRIGGER
            | ACTION_DISABLE_TRIGGER
            | ACTION_SET_GLOBAL
            | ACTION_CLEAR_GLOBAL
            | ACTION_SET_LOCAL
            | ACTION_CLEAR_LOCAL => self.execute_trigger_team_action(input, effects, frame_effects),
            // Phobos PR 2270's action, only while Phobos plays, or with VERA
            // `DropshipDelivery=Trigger`.
            901 if rules.phobos()
                || rules.general.dropship_delivery
                    == crate::rules::ruleset::general::DropshipDeliveryMode::Trigger =>
            {
                self.execute_trigger_team_action(input, effects, frame_effects)
            }
            52 | 60 | 61 | 62 | 111 => {
                self.execute_building_tag_action(input, effects, frame_effects)
            }
            91 | 81..=84 | 32 => self.execute_unit_tag_action(input, frame_effects),
            31
            | 51
            | 118
            | 125
            | 16
            | 17
            | 108
            | 101
            | 18
            | 59
            | 64..=66
            | ACTION_CHANGE_VISIBLE_MAP_AREA => {
                self.execute_map_action(input, effects, frame_effects)
            }
            88 | 89 | 8 | 41 | 43 | 58 | 42 | ACTION_DAMAGE_AT_WAYPOINT => {
                self.execute_waypoint_spawn_action(input, frame_effects)
            }
            103
            | 20
            | 10
            | 11
            | ACTION_PLAY_SOUND
            | 55
            | 100
            | 117
            | 114
            | 115
            | 127
            | 21
            | 116
            | 98
            | ACTION_PLAY_SOUND_AT_WAYPOINT
            | 145
            | ACTION_CENTER_CAMERA
            | ACTION_JUMP_CAMERA
            | 105 => self.execute_presentation_action(input, effects, frame_effects),
            23..=27
            | 0
            | 85
            | 110
            | 87
            | 97
            | 86
            | 46
            | 47
            | 142..=144
            | 73
            | 71
            | 72
            | 106
            | 1
            | 2
            | ACTION_ANNOUNCE_WIN
            | ACTION_ANNOUNCE_LOSE
            | ACTION_END_SCENARIO => Self::execute_scenario_action(
                ScenarioActionOwners {
                    entities: &self.substrate.entities,
                    interner: &self.interner,
                    session: &mut self.session,
                    fog: &self.fog,
                    house_alliances: &self.house_alliances,
                    trigger_effects: &mut self.trigger_effects,
                    sound_events: &mut self.sound_events,
                    houses: &mut self.houses,
                    terrain: self.map.resolved_terrain.as_ref(),
                    super_weapons: &self.super_weapons,
                    ore_growth_config: &mut self.ore_growth_config,
                    type_tech_levels: &mut self.type_tech_levels,
                    lighting_sources: &mut self.lighting_sources,
                    lightning_storm: &mut self.lightning_storm,
                    psychic_dominator: &mut self.psychic_dominator,
                },
                input,
                effects,
                frame_effects,
            ),
            139
            | 33
            | 34
            | ACTION_SET_SUPER_CHARGE_PERCENTAGE
            | 132..=134
            | 135
            | 136
            | 140
            | 141
            | 90
            | 44
            | 45
            | 102
            | 94
            | 95
            | 96
            | 109 => self.execute_superweapon_action(input, effects, frame_effects),
            506 if rules.phobos() => self.execute_superweapon_action(input, effects, frame_effects),
            600 if rules.phobos() => {
                // Phobos `TActionExt::SetDropCrate` (`Ext/TAction/Body.cpp:690-720`):
                // Value is the override flag (`0` disables, `1` names Param3's
                // `[Powerups]` slot) and lands on every techno whose tag chain
                // lists a trigger typed like the firing one.
                let Some(live) = context.live_index else {
                    return true;
                };
                let Some(firing_type) = self.trigger_runtime.trigger_type_index(live) else {
                    return true;
                };
                let Some(firing_id) = self
                    .trigger_runtime
                    .trigger_type_id(firing_type)
                    .map(str::to_owned)
                else {
                    return true;
                };
                let param3 = action.entry.params.get(2).map_or(0, |text| crt_atoi(text));
                self.phobos_set_drop_crate(&firing_id, action.value.unwrap_or(0), param3);
                Some(true)
            }
            // RESIDUAL (dormant, no retail map uses action 49 or 50): action 49, Zoom In (`0x006DEEB8`),
            // sets Tactical's zoom factor from Rules, locks input (0x00A8ED9C), hides the cursor,
            // cancels the drag (0x006938C0) and sleeps 1000 ms; action 50, Zoom Out (`0x006DEF35`),
            // puts the factor back to 1.0 and restores the lock and cursor. VERA has no handler.
            _ => return false,
        };
        outcome.unwrap_or(true)
    }

    /// Stock Execute arms that resolve a House through the live Trigger
    /// selector (`6E45E0`): house AI, diplomacy, ownership, sell/blowup/restore
    /// and scripted flags.
    fn execute_house_selector_action(
        &mut self,
        input: TriggerActionInput<'_>,
        _effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            6 => {
                // Steam gamemd, Execute6DEBF9..6DEC3B:
                // shared6E45E0 selects the House, then IHouse vt+38 is
                // AllToHunt501400. A NULL Trigger/House is rejected.
                // Native evidence: trigger_action_values --all-to-hunt.
                let Some(owner) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                crate::sim::house_strategy::all_to_hunt(
                    self,
                    rules,
                    owner,
                    overlay_registry,
                    frame_effects,
                );
            }
            74 | 75 => {
                // Steam gamemd:6DF2D1/6DF310 -> existing6E45E0 selector,
                // then only House+1F2=1/0 at6DF2FA/6DF339. No immediate
                // timer, Team, sibling-latch or RNG change belongs here.
                // Native actions/consumer streams: --ai-activation corpus.
                let Some(house) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                )
                .and_then(|owner| self.houses.get_mut(&owner)) else {
                    return Some(false);
                };
                house.set_ai_triggers_active(action.kind == 74);
            }
            9 => {
                // Execute6DEAD6 -> shared House selector6E45E0;6DEAFF
                // writes only House+250=4. No immediate FireSale/Hunt and
                // no strategy timer reset. Those remain with house_strategy.
                // The shared6E45E0 selector rejects a null Trigger.
                // Steam gamemd, --no-factories-events Action9 controls.
                let Some(house) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                )
                .and_then(|owner| self.houses.get_mut(&owner)) else {
                    return Some(false);
                };
                house.strategy_emergency_mut().set_state_four();
            }
            38 => {
                // Execute6DE189..6DE1C8 resolves6E45E0 once, then calls
                // House4F9F90(source,target,0), followed by the reverse call.
                // The diplomacy owner retains anger, fog and threat updates.
                let Some(source) = context.incoming_house else {
                    return Some(false);
                };
                let Some(target) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                make_enemy(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.house_alliances,
                    &mut self.sound_events,
                    &self.projectiles,
                    &*self.team_script_vm,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    source,
                    target,
                    rules,
                    frame_effects,
                    false,
                );
                make_enemy(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.house_alliances,
                    &mut self.sound_events,
                    &self.projectiles,
                    &*self.team_script_vm,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    target,
                    source,
                    rules,
                    frame_effects,
                    false,
                );
            }
            3 | 13 => {
                //3:6DEA97 ->6E45E0 writes only selected House+1EE;
                //13:6DEB18 ->same selector writes only +1EF at6DEB41.
                //The retained live selector owns8997 and Country/Player lookup.
                let Some(owner) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                if let Some(house) = self.houses.get_mut(&owner) {
                    if action.kind == 13 {
                        house.enable_scripted_autocreate();
                    } else {
                        house.enable_scripted_production();
                    }
                }
            }
            113 => {
                //6DF848 selects +90 through the retained live House selector,
                //then House50C8C0 captures the initial Techno count and visits
                //the live array forward. No alive/limbo/health gate precedes
                //virtual388(0); the Infantry owner decides CanCheer.
                let Some(owner) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                house_cheer(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    &self.super_weapons,
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    owner,
                    rules,
                    frame_effects,
                );
            }
            126 | 130 => {
                //126/6E30C0 and130/6E3120 use the same live-trigger
                // country selector as119..122;50D440/50D320 consume the
                // existing House history, with different restoration modes.
                let owner = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                );
                let Some(owner) = owner else {
                    return Some(false);
                };
                self.restore_initial_house_technos(
                    owner,
                    action.kind == 126,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            119..=122 => {
                //6E3180/31E0/3240/32A0 require a live Trigger context.
                //8997 resolves its retained House via726910; other values
                //use the existing510F60/510ED0/502D30 selector owner.
                let owner = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                );
                let Some(owner) = owner else {
                    return Some(false);
                };
                use crate::sim::world::HouseBlowupSubset;
                let subset = match action.kind {
                    119 => HouseBlowupSubset::All,
                    120 => HouseBlowupSubset::Buildings,
                    121 => HouseBlowupSubset::Land,
                    122 => HouseBlowupSubset::Naval,
                    _ => unreachable!(),
                };
                self.house_blowup(owner, subset, rules, overlay_registry, frame_effects);
            }
            37 => {
                // Active Execute37 6DE136..6DE17A: resolve the selected
                // House through the same live6E45E0 owner, then MakeAlly
                // incoming->selected and selected->incoming, in that order.
                // Both calls ignore CanAlly's refusal; Execute still AL1.
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                let Some(selected) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                // 0x006DE168/0x006DE171 push EBP, null here: no announcement.
                self.make_ally(
                    owner,
                    selected,
                    rules,
                    overlay_registry,
                    frame_effects,
                    false,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                self.make_ally(
                    selected,
                    owner,
                    rules,
                    overlay_registry,
                    frame_effects,
                    false,
                );
            }
            123 | 124 => {
                // Actual active table entries6DFA0B/6DFA38 dispatch
                // 6E0CA0/6E0D00 ->House50D290/50D2D0. A live Trigger is
                // required even for a literal Country;8997 uses retained House.
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                let Some(selected) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                // 50D290/50D2D0 walk the source House's buildings backwards:
                // ChangeOwner, then the +2E0/+2CC writes, for each one.
                let mut walk = crate::sim::capture_manager::HouseControlWalk::new(
                    &self.houses,
                    owner,
                    selected,
                    action.kind == 124,
                );
                while let Some((id, destination)) =
                    walk.next(&self.houses, &self.substrate.entities)
                {
                    self.change_owner_with_rules(
                        id,
                        destination,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                    walk.after_change_owner(&mut self.substrate.entities, id);
                }
            }
            36 => {
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                let Some(target) = selected_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    context,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                return Some(self.trigger_change_all_house_objects(
                    owner,
                    target,
                    rules,
                    overlay_registry,
                    frame_effects,
                ));
            }
            14 => {
                //6E0AA0 ->6E0B40 dynamic Techno array;8997 is only726910's
                //live+2C. Never substitute the authored incoming House.
                let (Some(live_index), Some(value)) = (context.live_index, value) else {
                    return Some(false);
                };
                let Some(target) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live_index,
                    value,
                    rules,
                ) else {
                    return Some(false);
                };
                let mut found = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                    let eligible = self.substrate.entities.status(id).is_some_and(|status| {
                        status.is_object_alive() && status.cell_marked() && !status.in_limbo()
                    });
                    let attached = tag_contains_live_trigger(
                        &self.trigger_runtime,
                        TagAttachment::Object(id),
                        live_index,
                    );
                    if eligible && attached {
                        //Native announce=false; same-owner early return still
                        //counts as a matched candidate. Shared owner updates
                        //House counts, power, lists, discovery and cleanup.
                        self.change_owner_with_rules(
                            id,
                            target,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                        found = true;
                    }
                    ordinal += 1;
                }
                return Some(found);
            }
            _ => return Some(false), // routed only execute_house_selector_action
        }
        None
    }

    /// Stock Execute arms that act on the incoming House directly:
    /// chronoshift, building flash/create, superweapon target kind, team ratios
    /// and alternate base.
    fn execute_house_action(
        &mut self,
        input: TriggerActionInput<'_>,
        _effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            128 => {
                //Execute6DFAD9 ->6E1A40 ->House50D6D0. Only +44 waypoint
                //and incoming House are read: the numeric +90 is ignored.
                let (Some(owner), Some(waypoint)) = (context.incoming_house, action.waypoint_index)
                else {
                    return Some(false);
                };
                let Some(cell) = self.session.waypoint_cell(waypoint as i32) else {
                    return Some(false);
                };
                let shifted =
                    self.chronoshift_house_to(owner, cell, rules, overlay_registry, frame_effects);
                return Some(shifted.map_or_else(
                    |error| {
                        log::debug!("Action128: {error}");
                        false
                    },
                    |_| true,
                ));
            }
            131 => {
                // FlashBuildings6E4560..6E45DE: incoming House's live
                // Building list, reverse order, exact inline type ID; raw
                // Techno+F0 write, without Building::Flash's disguise gate.
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                let ids: Vec<_> = self
                    .houses
                    .get(&owner)
                    .map(|house| {
                        house
                            .base_projection()
                            .buildings()
                            .iter()
                            .rev()
                            .copied()
                            .collect()
                    })
                    .unwrap_or_default();
                for id in ids {
                    let matches =
                        self.substrate
                            .entities
                            .get_if_object_alive(id)
                            .is_some_and(|entity| {
                                self.resolve(entity.type_ref()) == action.inline_type_name()
                            });
                    if matches && let Some(flashing) = self.substrate.entities.flashing_mut(id) {
                        flashing.start(value.unwrap_or(0));
                    }
                }
            }
            30 => {
                let (Some(owner), Some(value)) = (context.incoming_house, value) else {
                    return Some(false);
                };
                return Some(self.trigger_auto_base_building(
                    owner,
                    value,
                    rules,
                    overlay_registry,
                    frame_effects,
                ));
            }
            35 => {
                // Execute35 6DE1DC..6DE203 uses the incoming House, not
                // the live selector. A null House succeeds without writes;
                // only its existing superweapon-target owner changes.
                let Some(owner) = context.incoming_house else {
                    return Some(true);
                };
                let Some(value) = value else {
                    return Some(false);
                };
                let Some(house) = self.houses.get_mut(&owner) else {
                    return Some(false);
                };
                house.set_preferred_super_weapon_target_kind(value);
            }
            76..=79 => {
                // Active76..79 at6DF34F/379/3A3/3CD: a null incoming House
                // succeeds without reading +90. Each stores that signed dword
                // in its existing House owner: +565C/5660/5664/5668 respectively.
                // No immediate selection, timer reset, RNG draw or detach.
                let Some(owner) = context.incoming_house else {
                    return Some(true);
                };
                let Some(value) = value else {
                    return Some(false);
                };
                let Some(house) = self.houses.get_mut(&owner) else {
                    return Some(false);
                };
                match action.kind {
                    76 => house.team_creation_mut().set_trigger_ratio(value),
                    77 => house.set_aircraft_team_ratio(value),
                    78 => house.set_infantry_team_ratio(value),
                    79 => house.set_unit_team_ratio(value),
                    _ => unreachable!(),
                }
            }
            ACTION_SET_ALTERNATE_BASE => {
                let Some(house_id) = context.incoming_house else {
                    return Some(false);
                };
                let Some(waypoint_index) = action.waypoint_index else {
                    return Some(false);
                };
                let Some(cell) = self.session.waypoint_cell(waypoint_index as i32) else {
                    return Some(false);
                };
                if cell == (0, 0) {
                    return Some(false);
                }
                // gamemd-derived: `TriggerAction__Execute @ 0x006DD8B0`
                // case 137 calls `FUN_006E44E0`, which rejects the packed-zero
                // waypoint and writes only `HouseClass+0x5494` through
                // `FUN_0050DFE0`.
                if let Some(house) = self.houses.get_mut(&house_id) {
                    house.set_alternate_base((cell.0 as u16, cell.1 as u16));
                }
            }
            ACTION_CLEAR_ALTERNATE_BASE => {
                let Some(house_id) = context.incoming_house else {
                    return Some(false);
                };
                // gamemd-derived: `TriggerAction__Execute @ 0x006DD8B0`
                // case 138 calls `FUN_006E4540`, which writes packed zero only
                // to `HouseClass+0x5494` through `FUN_0050DFF0`.
                if let Some(house) = self.houses.get_mut(&house_id) {
                    house.clear_alternate_base();
                }
            }
            _ => return Some(false), // routed only execute_house_action
        }
        None
    }

    /// Stock Execute arms over Trigger/Tag/Team tables and scenario
    /// variables.
    fn execute_trigger_team_action(
        &mut self,
        input: TriggerActionInput<'_>,
        effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            reference,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            12 => {
                // Steam gamemd, Execute6DF051..6DF08F: reverse
                // live Trigger array, then726720's deferred marker. No
                // immediate detach, RNG or timer write belongs to this action.
                if let Some(DefinitionReference::Trigger(target)) = reference {
                    for ordinal in (0..self.trigger_runtime.trigger_order.len()).rev() {
                        let live = self.trigger_runtime.trigger_order[ordinal];
                        if self
                            .trigger_runtime
                            .trigger(live)
                            .is_some_and(|trigger| trigger.type_index == target)
                        {
                            Self::mark_live_trigger_for_delete(
                                &mut self.substrate,
                                &mut self.trigger_runtime,
                                live,
                            );
                        }
                    }
                }
            }
            70 => {
                // Execute6DF094 -> Tag vt20=6E58B0 ->6E4F60 destroys each
                // matching Tag immediately; linked Triggers remain deferred.
                // Revisit the shifted entry after every destructor. Native
                // captures the old count and can read stale slots past its
                // contracted array; safe storage stops at the live end.
                if let Some(DefinitionReference::Tag(target)) = reference {
                    let mut ordinal = 0;
                    while ordinal < self.trigger_runtime.tag_order.len() {
                        let live = self.trigger_runtime.tag_order[ordinal];
                        if self
                            .trigger_runtime
                            .tag(live)
                            .is_some_and(|tag| tag.type_index == target)
                        {
                            self.delete_live_tag(live, rules, 1, self.session.started());
                        } else {
                            ordinal += 1;
                        }
                    }
                }
            }
            5 => {
                let Some(DefinitionReference::Team(team)) = reference else {
                    return Some(false);
                };
                // Execute6DEB8D..6DEBAB, TeamType6F0A70. The original
                // removes matching teams, releasing rather than killing members.
                let type_id = self
                    .interner
                    .intern(&self.trigger_runtime.tables().team_types[team]);
                self.destroy_teams_of_type(type_id, rules);
            }
            104 => {
                //6DF562 ->6F1F30 ->6EF5F0: signed+90 writes each member's
                //flash counter, filtering only TeamType identity. A null
                //Team reference still returns AL1 in the original.
                if let Some(DefinitionReference::Team(team)) = reference {
                    let team_id = self
                        .interner
                        .intern(&self.trigger_runtime.tables().team_types[team]);
                    self.flash_teams_of_type(team_id, value.unwrap_or(0));
                }
            }
            4 | 7 | 80 | 107 => {
                let Some(DefinitionReference::Team(team)) = reference else {
                    return Some(false);
                };
                let team_id = self
                    .interner
                    .intern(&self.trigger_runtime.tables().team_types[team]);
                if action.kind == 4 {
                    return Some(self.trigger_create_team(team_id, rules).is_some());
                }
                // Action7@6DEBAE calls65D8E0 with the TeamType waypoint. Action80
                //6DEBD0 passes its+44 override to the same65D8E0 owner;
                //null Team or waypoint-1 is rejected before that call.
                let waypoint = if matches!(action.kind, 80 | 107) {
                    let Some(waypoint) = action.waypoint_index else {
                        return Some(false);
                    };
                    waypoint as i32
                } else {
                    -1
                };
                if matches!(action.kind, 80 | 107) && waypoint == -1 {
                    return Some(false);
                }
                //1076DF672..6DF698 shares the same resolved Team/+44 gate,
                //then calls chrono65EC30 instead of ordinary65D8E0. Only -1
                //is rejected, not every signed negative (original execution).
                let (result, recent_event) = self.team_reinforcements(
                    action.kind == 107,
                    team_id,
                    waypoint,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
                if let Some(cell) = recent_event {
                    effects.push(TriggerEffect::RecentEventCell { cell });
                }
                return Some(result);
            }
            ACTION_ENABLE_TRIGGER | ACTION_DISABLE_TRIGGER => {
                if let Some(DefinitionReference::Trigger(target)) = reference {
                    let difficulty = trigger_difficulty(&self.session, &self.trigger_runtime);
                    let mut ordinal = 0;
                    while ordinal < self.trigger_runtime.trigger_order.len() {
                        let live = self.trigger_runtime.trigger_order[ordinal];
                        if self
                            .trigger_runtime
                            .trigger(live)
                            .is_some_and(|t| t.type_index == target)
                        {
                            match action.kind {
                                ACTION_ENABLE_TRIGGER => {
                                    if self.trigger_runtime.tables().trigger_types[target]
                                        .admits_difficulty(difficulty)
                                    {
                                        self.trigger_runtime.triggers[live]
                                            .as_mut()
                                            .expect("the scan read this live Trigger just above")
                                            .enabled = true;
                                        Self::reset_trigger_timers(
                                            &self.session,
                                            &mut self.scenario_rng,
                                            &mut self.trigger_runtime,
                                            live,
                                        );
                                    }
                                }
                                ACTION_DISABLE_TRIGGER => {
                                    self.trigger_runtime.triggers[live]
                                        .as_mut()
                                        .expect("the scan read this live Trigger just above")
                                        .enabled = false;
                                }
                                _ => unreachable!(),
                            }
                        }
                        ordinal += 1;
                    }
                }
            }
            ACTION_SET_GLOBAL | ACTION_CLEAR_GLOBAL | ACTION_SET_LOCAL | ACTION_CLEAR_LOCAL => {
                let global = matches!(action.kind, ACTION_SET_GLOBAL | ACTION_CLEAR_GLOBAL);
                if let Some(index) = value {
                    Self::set_trigger_variable(
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.trigger_runtime,
                        global,
                        index,
                        matches!(action.kind, ACTION_SET_GLOBAL | ACTION_SET_LOCAL),
                    );
                }
            }
            // Phobos PR 2270 action 901, Create Dropship Loadout Transport:
            // `901,1,TeamType,DropshipIndex,OverwriteOwner,OwnerIndex,PersistentCargo,A`
            // (`TActionExt::CreateDropshipLoadoutTransport`).
            901 => {
                let Some(DefinitionReference::Team(team)) = reference else {
                    return Some(true);
                };
                let team_id = self
                    .interner
                    .intern(&self.trigger_runtime.tables().team_types[team]);
                let param = |index: usize| action.params.get(index).map_or(0, |v| crt_atoi(v));
                return Some(self.dropship_transport(
                    team_id,
                    param(2),
                    param(5) == 1,
                    (param(3) == 1).then(|| param(4)),
                    rules,
                    overlay_registry,
                    frame_effects,
                ));
            }
            _ => return Some(false), // routed only execute_trigger_team_action
        }
        None
    }

    /// Stock Execute arms that scan live Buildings by live Tag membership:
    /// sellback, online/offline and occupant sale.
    fn execute_building_tag_action(
        &mut self,
        input: TriggerActionInput<'_>,
        _effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            52 => {
                //Execute6DEFBC..6DF04E: forward live Building array; no House filter.
                let Some(live) = context.live_index else {
                    return Some(false);
                };
                let mut matched = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.building_registry_at(ordinal) {
                    let light = self
                        .substrate
                        .entities
                        .get_with_core(id)
                        .filter(|(_, core)| {
                            let status = core.status();
                            core.is_alive()
                                && status.is_object_alive()
                                && status.cell_marked()
                                && !status.in_limbo()
                        })
                        .filter(|(e, _)| {
                            self.object_type(e.type_ref(), rules)
                                .is_some_and(|o| o.has_spotlight)
                        })
                        .and_then(|(e, _)| e.building.building_light.light());
                    if let Some(light) = light
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        set_spotlight_behavior(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            &mut self.substrate.spotlights,
                            &self.interner,
                            &self.house_alliances,
                            self.map.resolved_terrain.as_ref(),
                            &self.map.shared_cell_dummy,
                            light,
                            value.unwrap_or(0),
                        );
                        matched = true;
                    }
                    ordinal += 1;
                }
                return Some(matched);
            }
            60 => {
                //6DDEF5 scans the live Building registry forward and calls
                //its unique447110 SellBack(1) owner for tagged candidates.
                //A matched candidate makes AL1 even when SellBack refuses.
                let Some(live) = context.live_index else {
                    return Some(false);
                };
                let mut matched = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.building_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get_with_status(id).is_some_and(
                        |(entity, status)| {
                            entity.category().is_structure()
                                && status.is_object_alive()
                                && status.cell_marked()
                                && !status.in_limbo()
                        },
                    );
                    if eligible
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        crate::sim::production::sell_back(
                            self,
                            rules,
                            id,
                            crate::sim::production::SellOrder::Computer,
                            overlay_registry,
                            frame_effects,
                        );
                        matched = true;
                    }
                    ordinal += 1;
                }
                return Some(matched);
            }
            61 | 62 => {
                // Execute6DDF65/6DDFD9: live BuildingClass array order,
                // ObjectAlive+90, Marked+74, !Limbo81 and TagContains6E5380.
                // Receipt is true once the callee is invoked, even a no-op.
                let Some(live) = context.live_index else {
                    return Some(false);
                };
                let online = action.kind == 62;
                let mut matched = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.building_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get_with_status(id).is_some_and(
                        |(entity, status)| {
                            status.is_object_alive()
                                && status.cell_marked()
                                && !status.in_limbo()
                                && entity.building_online() != online
                        },
                    );
                    if eligible
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        let turned = if online {
                            set_building_online(
                                &mut self.substrate,
                                &self.interner,
                                &self.session,
                                &mut self.fog,
                                &self.house_alliances,
                                &mut self.lifecycle_outputs,
                                &mut self.lighting_sources,
                                &mut self.houses,
                                &self.map,
                                &mut self.power_states,
                                id,
                                rules,
                            )
                        } else {
                            set_building_offline(
                                &mut self.substrate,
                                &self.interner,
                                &self.session,
                                &mut self.fog,
                                &self.house_alliances,
                                &mut self.lifecycle_outputs,
                                &mut self.lighting_sources,
                                &mut self.houses,
                                &self.map,
                                &mut self.power_states,
                                id,
                                rules,
                            )
                        };
                        if turned {
                            self.apply_call_follow_ups(rules, frame_effects);
                        }
                        matched = true;
                    }
                    ordinal += 1;
                }
                return Some(matched);
            }
            111 => {
                //Execute6DF717 scans Building constructors in forward order;
                //first live+marked+nonlimbo match gets SellBuilding457DE0(0,0).
                let Some(live) = context.live_index else {
                    return Some(false);
                };
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                    let eligible =
                        self.substrate
                            .entities
                            .get_with_status(id)
                            .is_some_and(|(e, status)| {
                                e.category().is_structure()
                                    && status.is_object_alive()
                                    && status.cell_marked()
                                    && !status.in_limbo()
                            });
                    if eligible
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        crate::sim::passenger::garrison_eject::sell_building_occupants(
                            self,
                            rules,
                            id,
                            crate::sim::passenger::garrison_eject::GarrisonEjectMode::Release,
                            frame_effects,
                        );
                        return Some(true);
                    }
                    ordinal += 1;
                }
                return Some(false);
            }
            _ => return Some(false), // routed only execute_building_tag_action
        }
    }

    /// Stock Execute arms that scan live Infantry/Techno registries by live Tag
    /// membership, group state or C4 attachments.
    fn execute_unit_tag_action(
        &mut self,
        input: TriggerActionInput<'_>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        let ares = rules.ares_form();
        match action.kind {
            91 => {
                // Steam gamemd:6DDAF9..6DDB5A walks
                // Infantry A83DEC/A83DF8, NOT Foot. Only Alive90,
                // Marked74,!Limbo81 and TagContains6E5380 of this live
                // Trigger gate virtual514/5220F0. Health/House/value do not.
                let Some(live) = context.live_index else {
                    return Some(false);
                };
                let mut found = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.infantry_registry_at(ordinal) {
                    let eligible = self.substrate.entities.status(id).is_some_and(|status| {
                        status.is_object_alive()
                            && status.cell_marked()
                            && !status.in_limbo()
                            && tag_contains_live_trigger(
                                &self.trigger_runtime,
                                TagAttachment::Object(id),
                                live,
                            )
                    });
                    if eligible {
                        self.substrate
                            .entities
                            .get_mut(id)
                            .expect("the eligibility check read this entity just above")
                            .infantry
                            .as_mut()
                            .expect("Infantry constructor owns its runtime")
                            .make_psycho();
                        found = true;
                    }
                    ordinal += 1;
                }
                return Some(found);
            }
            81..=84 => {
                use crate::sim::mission::{MissionId, MissionType};

                // Steam gamemd: Execute6DDB67 ->6E01C0 (81),
                //6DDBF6 (82),6DDC71 (83). Original execution, including
                //Tag6E5380/GetMission5B3040/Queue5B35E0/41BA90:
                //tools/spatial_oracle/trigger_action_values.py --wakeup.
                //81 walks Techno by live Trigger identity and deliberately
                //does NOT test Health or Limbo. 82/83 walk Foot and compare
                //the incoming House, not the scalar or retained House.
                //84's active Execute6DDCEC..6DDD74 (WakeupGroup6E03B0)
                //walks every Techno category and matches raw signed Group,
                //without a House or Tag gate, before Queue(Guard,false).
                let mut ordinal = 0;
                while let Some(id) = if matches!(action.kind, 81 | 84) {
                    self.substrate.entities.techno_registry_at(ordinal)
                } else {
                    self.substrate.entities.foot_registry_at(ordinal)
                } {
                    let eligible =
                        self.substrate
                            .entities
                            .get_with_hot(id)
                            .is_some_and(|(entity, hot)| {
                                let status = hot.status();
                                let mission = hot.mission().effective().known();
                                status.is_object_alive()
                                    && status.cell_marked()
                                    && if action.kind == 81 {
                                        !entity.category().is_structure()
                                            && matches!(
                                                mission,
                                                Some(MissionType::Sleep | MissionType::Harmless)
                                            )
                                            && context.live_index.is_some_and(|live| {
                                                tag_contains_live_trigger(
                                                    &self.trigger_runtime,
                                                    TagAttachment::Object(id),
                                                    live,
                                                )
                                            })
                                    } else {
                                        hot.is_alive()
                                            && !status.in_limbo()
                                            && if action.kind == 84 {
                                                entity.object_group() == value.unwrap_or(0)
                                                    && matches!(
                                                        mission,
                                                        Some(
                                                            MissionType::Sleep
                                                                | MissionType::Harmless
                                                        )
                                                    )
                                            } else if action.kind == 82 {
                                                mission == Some(MissionType::Sleep)
                                                    && Some(entity.owner())
                                                        != context.incoming_house
                                            } else {
                                                mission == Some(MissionType::Harmless)
                                                    && Some(entity.owner())
                                                        == context.incoming_house
                                            }
                                    }
                            });
                    if eligible
                        && let Some((entity, mission)) =
                            self.substrate.entities.get_mut_with_mission(id)
                    {
                        //Every admitted call is Queue(Guard,0): no readiness,
                        //Commence, timer write, RNG draw or detach. The normal
                        //AI promotion remains with Mission's existing owner.
                        crate::sim::mission::authority::queue_entity_mission_deferred(
                            entity,
                            mission,
                            MissionId::from_known(MissionType::Guard),
                        );
                    }
                    ordinal += 1;
                }
                //Original AL=1 even for an empty registry or no matches.
            }
            32 => {
                //6DEC3B ->6E2050 uses live Tag membership, not owner/name.
                //Repeated forward scans re-read the dynamic registry after
                //every direct C4 receiver, including nested trigger effects.
                let Some(live) = context.live_index else {
                    return Some(false);
                };
                let Some(c4_name) = rules
                    .warhead(&rules.bridge_warheads.c4_name)
                    .map(|warhead| warhead.id.as_str())
                else {
                    return Some(false);
                };
                let c4 = self.interner.intern(c4_name);
                let mut matched = false;
                // VERA untrusted-map security deviation from DestroyAttached
                // 6E2050 (original instructions): a refused C4 receiver must
                // not spin at6E20DF or the outer6E20EA rescan forever. In
                // particular, Building442230 preserves Immune repair huts.
                // Retain that immunity; skip only this call's nonprogressing
                // receivers. Ordinary damage/cleanup order remains unchanged.
                let mut refused: BTreeSet<u64> = BTreeSet::new();
                loop {
                    let mut visited_match = false;
                    let mut ordinal = 0;
                    while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                        if refused.contains(&id) {
                            ordinal += 1;
                            continue;
                        }
                        let health = self.substrate.entities.core_of(id).and_then(|core| {
                            let status = core.status();
                            (core.is_alive()
                                && status.is_object_alive()
                                && status.cell_marked()
                                && !status.in_limbo())
                            .then_some(core.health().current())
                        });
                        let Some(health) = health.filter(|_| {
                            tag_contains_live_trigger(
                                &self.trigger_runtime,
                                TagAttachment::Object(id),
                                live,
                            )
                        }) else {
                            ordinal += 1;
                            continue;
                        };
                        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                            id,
                            health,
                            0,
                            crate::sim::combat::RAD_NO_ATTACKER,
                            None,
                            c4,
                            crate::sim::combat::ReceiverCallFlags {
                                ignore_defenses: true,
                                arg6: false,
                            },
                        );
                        self.commit_direct_damage_receiver(
                            rules,
                            overlay_registry,
                            event,
                            frame_effects,
                        );
                        // Ares 3.0 TActionClass_DestroyAttached_Loop (1005D150,
                        // hook 0x6E20D8): a receiver that survives (below
                        // NowDead) is passed over; it neither counts nor
                        // restarts the scan, so no refusal set is needed.
                        if ares {
                            if self.substrate.entities.core_of(id).is_some_and(|core| {
                                core.is_alive() && core.status().is_object_alive()
                            }) {
                                ordinal += 1;
                                continue;
                            }
                        } else if self
                            .substrate
                            .entities
                            .health(id)
                            .is_some_and(|current| current.current() >= health)
                        {
                            refused.insert(id);
                        }
                        matched = true;
                        visited_match = true;
                        //6E20DF decrements the slot before the loop increment:
                        //a removed object exposes its successor at this slot.
                    }
                    if !visited_match {
                        break;
                    }
                }
                //Static initializer6DCF10 makes B0E680==(0,0). For a real
                //incoming Cell, the same587180 owner as Action63 retries at
                //most four times. No authored waypoint substitutes for Cell.
                if context.input.cell != (0, 0) && self.map.resolved_terrain.is_some() {
                    let mut driver = crate::sim::world::bridge_orchestrator::BridgeDamageDrivers {
                        sim: self,
                        rules,
                        collapsed: false,
                        frame_effects: frame_effects.reborrow(),
                    };
                    for _ in 0..4 {
                        if driver.apply_damage_to_cell(context.input.cell) {
                            break;
                        }
                    }
                    //6E213D..6E21AF invalidates a256px rectangle; the app's
                    //normal draw rebuilds the whole tactical scene each frame.
                }
                return Some(matched);
            }
            _ => return Some(false), // routed only execute_unit_tag_action
        }
        None
    }

    /// Stock Execute arms over shroud, map reveal/conceal, smudges, crate
    /// placement, terrain, visible map area and map lighting.
    fn execute_map_action(
        &mut self,
        input: TriggerActionInput<'_>,
        _effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            31 => grow_shroud(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.display,
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &mut self.reveal_viewers,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            ),
            51 => {
                //6DEF9B calls the incoming House's577C90 map transition,
                //then returns AL1 independently of the void service result.
                self.house_maps().reshroud(context.incoming_house, rules);
            }
            118 => {
                //6E2C20 ->Map588AC0 clears smudge identities, preserving
                //their data bytes;4F42F0(1) then invalidates tactical drawing.
                //Native6E2C20 returns AL1 after its void map/draw calls.
                //The owner's safe unavailable-map/type result is a Rust
                //boundary, not a reason to retry an admitted action.
                self.trigger_clear_all_smudges(rules);
            }
            125 => {
                let (Some(owner), Some(waypoint)) = (context.incoming_house, action.waypoint_index)
                else {
                    return Some(false);
                };
                return Some(self.trigger_create_building_at_waypoint(
                    owner,
                    waypoint as i32,
                    action.inline_type_name(),
                    rules,
                    overlay_registry,
                    frame_effects,
                ));
            }
            16 => {
                return Some(self.trigger_reveal_entire_map(
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                ));
            }
            17 => {
                let Some(waypoint) = value else {
                    return Some(false);
                };
                return Some(trigger_reveal_at_waypoint(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.houses,
                    &self.map.path_grid,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    waypoint,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                ));
            }
            108 => {
                //Steam gamemd: active Execute6DF69B..6DF6CD ->68BCC0
                //->56BEC0. Unset valid waypoints supply(0,0) to FNPC; the
                //Place AL is returned. Compare the full scalar with20 before
                //the fixed choice's low-byte store, including276 -> byte20.
                //Original execution: trigger_action_values.py --crate.
                let (Some(registry), Some(value), Some(waypoint)) =
                    (overlay_registry, value, action.waypoint_index)
                else {
                    return Some(false);
                };
                let Some(cell) = self.session.waypoint_cell(waypoint as i32) else {
                    return Some(false);
                };
                return Some(
                    crate::sim::crates::place_crate(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &self.debug_tools,
                        &mut self.object_placement_scope,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.load_objects,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.lighting_sources,
                        &mut self.projectiles,
                        &self.houses,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        registry,
                        cell,
                        (value != 20).then_some(value as u8),
                    )
                    .unwrap_or_else(|error| {
                        log::error!("Trigger crate placement failed: {error}");
                        false
                    }),
                );
            }
            101 => {
                let Some(waypoint) = value else {
                    return Some(false);
                };
                // Execute1016DE8B7 ->6E1A70: Map567F70 conceals each
                // represented map's circle, then Map578100 updates that map
                // before the next one.
                let mut conceal_context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                let mut area = match trigger_conceal_area(
                    &self.session,
                    &self.fog,
                    &self.houses,
                    &self.map,
                    waypoint,
                    &conceal_context,
                ) {
                    std::ops::ControlFlow::Continue(area) => area,
                    std::ops::ControlFlow::Break(handled) => return Some(handled),
                };
                while let Some(viewer) =
                    area.conceal_next_map(&mut self.fog, self.map.resolved_terrain.as_ref())
                {
                    self.update_shroud_edges(viewer, conceal_context.reborrow());
                }
                return Some(true);
            }
            18 => {
                let Some(waypoint) = value else {
                    return Some(false);
                };
                return Some(self.trigger_reveal_zone_at_waypoint(
                    waypoint,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                ));
            }
            59 => {
                let (Some(registry), Some(waypoint)) = (overlay_registry, value) else {
                    return Some(false);
                };
                return Some(Self::trigger_reduce_tiberium_at_waypoint(
                    &self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.substrate,
                    &mut self.map.resolved_terrain,
                    &mut self.map.overlay_grid,
                    &mut self.dirty_cells,
                    waypoint,
                    rules,
                    registry,
                ));
            }
            64..=66 => {
                let Some(waypoint) = value else {
                    return Some(false);
                };
                // Execute64/65/66 at6DDDF6/6DDE4B/6DDEA0 uses +90,
                // not the +44 tail waypoint, with damage50/100/300.
                // The same C4 reference/coordinate/Flash owners serve ordinary
                // impacts; stock C4=Super is not Bright, so materializes no
                // light. Do not force a screen/nuke flash from the action name.
                // Native: trigger_map_lighting.json flash_controls (+meta).
                let Some([x, y, z]) = trigger_waypoint_location(
                    &self.session,
                    self.map.resolved_terrain.as_ref(),
                    waypoint,
                ) else {
                    return Some(false);
                };
                let warhead_ref = self.interner.intern(&rules.bridge_warheads.c4_name);
                let chance_warhead = rules.warhead(&rules.bridge_warheads.c4_name);
                if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
                    rules.phobos(),
                    chance_warhead,
                    &mut self.main_rng,
                ) {
                    self.combat_light_requests.emit(
                        crate::sim::combat::CombatLightRequest::Impact {
                            target_id: None,
                            damage: match action.kind {
                                64 => 50,
                                65 => 100,
                                _ => 300,
                            },
                            warhead_ref,
                            coord: crate::sim::projectile::ProjectileCoord::new(x, y, z),
                            force_create: false,
                            flags: 0,
                        },
                    );
                }
            }
            ACTION_CHANGE_VISIBLE_MAP_AREA => {
                // `TActionClass::Read @ 0x006DD5B0` parses ActionID,
                // ParamType, Param3, then stores the four writer dwords at
                // +0x34..+0x40. ActionEntry.params is chunk[1..], so these are
                // exactly indices 2..5; params[0]/[1] must never leak in.
                if let Some(raw_local_size) = parse_visible_map_area(&action.params) {
                    let _ = self.change_visible_map_area(
                        raw_local_size,
                        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
            }
            _ => return Some(false), // routed only execute_map_action
        }
        None
    }

    /// Stock Execute arms that spawn waypoint effects, particles, animations,
    /// strikes or damage at the waypoint.
    fn execute_waypoint_spawn_action(
        &mut self,
        input: TriggerActionInput<'_>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            88 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return Some(false);
                };
                return Some(trigger_create_particle_system_at_waypoint(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.alpha_shapes,
                    index,
                    waypoint as i32,
                    rules,
                ));
            }
            89 => {
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                return Some(Self::trigger_mark_particle_systems_done_at_waypoint(
                    &self.session,
                    &mut self.substrate,
                    waypoint as i32,
                ));
            }
            8 => {
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                return Some(trigger_drop_zone_flare(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    waypoint as i32,
                    Some(&self.houses),
                ));
            }
            41 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return Some(false);
                };
                return Some(trigger_play_anim_at_waypoint(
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
                    &mut self.houses,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    index,
                    waypoint as i32,
                    context.incoming_house,
                ));
            }
            43 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return Some(false);
                };
                return Some(trigger_play_voxel_anim_at_waypoint(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &self.map.resolved_terrain,
                    &mut self.alpha_shapes,
                    rules,
                    index,
                    waypoint as i32,
                ));
            }
            58 => {
                let (Some(intensity), Some(waypoint)) = (value, action.waypoint_index) else {
                    return Some(false);
                };
                return Some(trigger_meteor_shower(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    intensity,
                    waypoint as i32,
                ));
            }
            42 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return Some(false);
                };
                if trigger_explosion_at_waypoint(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.main_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.combat_light_requests,
                    &mut self.projectiles,
                    &mut self.houses,
                    &self.effect_anims,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.lightning_storm,
                    &mut self.alpha_shapes,
                    rules,
                    index,
                    waypoint as i32,
                )
                .is_none()
                {
                    return Some(false);
                }
            }
            ACTION_DAMAGE_AT_WAYPOINT => {
                let Some(waypoint) = value else {
                    return Some(false);
                };
                let Some(()) = crate::sim::world::bridge_orchestrator::damage_at_waypoint(
                    self,
                    rules,
                    waypoint,
                    overlay_registry,
                    frame_effects,
                ) else {
                    return Some(false);
                };
            }
            _ => return Some(false), // routed only execute_waypoint_spawn_action
        }
        None
    }

    /// Stock Execute arms that emit sound, EVA, movie, sidebar, camera or
    /// talk-bubble effects.
    fn execute_presentation_action(
        &mut self,
        input: TriggerActionInput<'_>,
        effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            reference,
            value,
            sound,
            rules,
            ..
        } = input;
        match action.kind {
            103 => self.session.set_scenario_timer_caption(action.csf_label()),
            20 => {
                // Steam gamemd: Execute6DE8E4..6DE903 passes +90
                // to Theme720B20 and returns AL1, even when audio is gated.
                // Offline type8 reads retain From_Name's index. Network
                // playback keeps the authored name independent of the local
                // playlist. Numeric sentinels pass unchanged. No RNG/timer/detach.
                let request = if (self.session.execution_topology().is_lockstep()
                    || value.is_none())
                    && action.params.first().map_or(0, |v| crt_atoi(v)) == 8
                {
                    ThemeRequest::Name(action.params.get(1).cloned().unwrap_or_default())
                } else {
                    ThemeRequest::Index(value.unwrap_or(-1))
                };
                effects.push(TriggerEffect::MusicTheme { request });
            }
            10 => {
                //6DE72F..6DE76C brackets Movie5BF260(index,-1,1,1,1)
                //with the existing input/display/audio service boundaries.
                //Movie admission belongs to that shared app owner; Execute
                //still returns AL1 even for an absent movie name.
                if frame_effects.holds_for_trigger_movie()
                    && self.session.can_suspend_for_campaign_movie()
                    && self.trigger_runtime.spring_depth != 0
                {
                    self.trigger_runtime.movie.waiting = true;
                }
                effects.push(TriggerEffect::FullscreenMovie {
                    index: value.unwrap_or(0),
                });
            }
            116 => {
                //6E1980 clears the first Building/Terrain's custom handle;
                //otherwise750F40 detaches matching coordinate requests,flags1.
                return Some(self.trigger_stop_sound_at_waypoint(
                    action.waypoint_index,
                    rules,
                    frame_effects,
                ));
            }
            11 => {
                // Execute6DE0A8 skips an empty inline label. CSF resolution
                // and MessageList5D3BA0 remain ordered presentation consumers.
                let label = action.csf_label();
                if !label.is_empty() {
                    effects.push(TriggerEffect::LocalizedMessage {
                        csf_label: label.to_string(),
                    });
                }
            }
            ACTION_PLAY_SOUND => {
                // Execute6DD8B0 case19 (6DE780..6DE791): Voc PlayAtPos750920
                // of +90, centre pan2000, volume1.0, no handle. -1 returns at
                //75093B.
                if let Some(sound_id) = sound {
                    emit_trigger_sound(
                        &mut self.sound_events,
                        sound_id,
                        super::super::world::TriggerSoundTarget::Centered,
                    );
                    frame_effects.flush_sound(|| self.client_world(), rules);
                }
            }
            55 => {
                // Execute6DF1AD: +44 waypoint, +90 native radar-event type.
                // Client65FA70 owns admission/dedup; no House filter here.
                let Some(cell) = action
                    .waypoint_index
                    .and_then(|waypoint| self.session.waypoint_cell(waypoint as i32))
                else {
                    return Some(false);
                };
                if let Ok(kind) = crate::sim::radar::RadarEventType::try_from(value.unwrap_or(0)) {
                    self.sound_events.emit(SimSoundEvent::RadarEvent {
                        radar: crate::sim::radar::RadarEventRequest::new(
                            kind,
                            cell.0 as u16,
                            cell.1 as u16,
                        ),
                    });
                    frame_effects.flush_sound(|| self.client_world(), rules);
                }
            }
            100 | 117 => {
                // Execute6DF546/6DF90E -> radar movie5BF390. Preparation,
                // the game-mode gate and missing-media handling are app-owned;
                // the action returns success independently of queue admission.
                effects.push(TriggerEffect::RadarMovie {
                    index: value.unwrap_or(0),
                    pause_simulation: action.kind == 117,
                });
            }
            114 => {
                let index = value.unwrap_or(0);
                if !(0..4).contains(&index) {
                    return Some(false);
                }
                effects.push(TriggerEffect::SelectSidebarTab { index });
                //6E4100 ->6ABAC0/6A7590: presentation checks retained strip
                //membership. Native's empty-strip AL0 is only a client
                //receipt: all three Tag callers6E5439/6E5450/6E546D ignore
                //Spring's AL, as does ForceTrigger. Keep that client result
                //out of deterministic simulation; the UI owns actual admission.
            }
            115 => {
                // TAction::FlashCameo6E4150, original instructions: reverse
                // exact-name search of the global constructor chronology.
                // Sidebar6AC5F0 consumes that selected type's class/index;
                // retain those facts instead of resolving its name again.
                let Some(object) = rules.native_techno_type_exact(action.inline_type_name()) else {
                    return Some(false);
                };
                let Some(type_index) = rules.type_array_index(object.category, &object.id) else {
                    return Some(true);
                };
                effects.push(TriggerEffect::FlashSidebarCameo {
                    category: crate::sim::production::category_for_object(object),
                    type_index,
                    duration: value.unwrap_or(0),
                    frame: self.session.binary_frame() as i32,
                });
            }
            127 => {
                // Execute6DFABF -> ChronoScreen53B460. A nonpositive duration
                // is a no-op there; the action still returns success.
                start_chrono_screen(
                    &mut self.session,
                    &mut self.lighting_sources,
                    &self.lightning_storm,
                    &self.psychic_dominator,
                    value.unwrap_or(0),
                    effects,
                );
            }
            21 => {
                let Some(index) = value else {
                    return Some(false);
                };
                if self.session.execution_topology().is_lockstep()
                    && action.params.first().map_or(0, |v| crt_atoi(v)) != 7
                    && action.params.first().map_or(0, |v| crt_atoi(v)) != 8
                {
                    if let Some(reference) = sound {
                        self.sound_events.emit(SimSoundEvent::TriggerAudio {
                            reference: reference.clone(),
                            target: super::super::world::TriggerSoundTarget::Eva,
                        });
                    }
                } else {
                    self.sound_events.emit(SimSoundEvent::TriggerEva { index });
                }
                frame_effects.flush_sound(|| self.client_world(), rules);
            }
            98 => {
                return Some(trigger_play_sound_at_random_waypoint(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    sound,
                    rules,
                    frame_effects,
                ));
            }
            145 => {
                // Execute6DFDD6 calls Home7315A0 for PlayerPtr, independent
                // of the incoming House/value. Resolve coordinates before
                // the frame hash, including House50DF30's Dummy effects.
                let coord = {
                    let network = self.session.execution_topology().is_lockstep();
                    let cells = self.map.resolved_terrain.as_ref().map(|terrain| {
                        crate::map::resolved_terrain::NativeCellQuery::for_local_input(
                            terrain, network,
                        )
                    });
                    home_camera_coordinate(
                        &self.substrate.entities,
                        &self.interner,
                        &self.production,
                        &self.session,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        rules,
                        cells.as_ref(),
                    )
                };
                effects.push(TriggerEffect::HomeCamera { coord });
            }
            ACTION_CENTER_CAMERA | ACTION_JUMP_CAMERA => {
                // Execute6DD8B0 resolves GetWaypoint68BCC0 and native Cell
                // ground/bridge state before FocusOn/CenterMap. Presentation
                // receives the immutable coordinate; the shared simulation
                // query also retains any process CellClass Dummy writes.
                let Some(coord) = action.waypoint_index.and_then(|index| {
                    trigger_waypoint_coord(
                        &self.session,
                        self.map.resolved_terrain.as_ref(),
                        index as i32,
                    )
                }) else {
                    return Some(false);
                };
                let velocity = if action.kind == ACTION_CENTER_CAMERA {
                    let Some(velocity) = value else {
                        return Some(false);
                    };
                    Some(velocity)
                } else {
                    None
                };
                effects.push(TriggerEffect::CameraAtCoord { coord, velocity });
            }
            ACTION_PLAY_SOUND_AT_WAYPOINT => {
                return Some(self.trigger_play_sound_at_waypoint(
                    sound,
                    action.waypoint_index,
                    rules,
                    frame_effects,
                ));
            }
            105 => {
                // Steam gamemd Execute6DF588..6DF5D0, not sibling6E4040.
                // No matching live Team leaves the previous bubble unchanged;
                // an absent Type or an empty first Team instead clears it.
                let actor = if let Some(DefinitionReference::Team(index)) = reference {
                    let name = &self.trigger_runtime.tables().team_types[index];
                    let Some(team_type) = self.interner.get(name) else {
                        return Some(false);
                    };
                    let Some(team) = self.team_script_vm.first_team_of_type(team_type) else {
                        return Some(false);
                    };
                    team.members().next()
                } else {
                    None
                };
                // Commit earlier cues to the one frame-output queue before
                // the bubble's own cue and reveal.
                self.publish_trigger_effects(std::mem::take(effects));
                talk_bubble_set_object_and_frame(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.trigger_effects,
                    &mut self.houses,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    actor,
                    value.unwrap_or(0),
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            _ => return Some(false), // routed only execute_presentation_action
        }
        None
    }

    /// Stock Execute arms over scenario timers, lighting, input lock, rules
    /// flags and scenario outcome.
    fn execute_scenario_action(
        owners: ScenarioActionOwners<'_>,
        input: TriggerActionInput<'_>,
        effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let ScenarioActionOwners {
            entities,
            interner,
            session,
            fog,
            house_alliances,
            trigger_effects,
            sound_events,
            houses,
            terrain,
            super_weapons,
            ore_growth_config,
            type_tech_levels,
            lighting_sources,
            lightning_storm,
            psychic_dominator,
        } = owners;
        let TriggerActionInput {
            entry: action,
            value,
            rules,
            ..
        } = input;
        match action.kind {
            23..=27 => {
                use crate::sim::scenario_session::ScenarioTimerAction;
                let seconds = value.unwrap_or(0);
                session.change_scenario_timer(match action.kind {
                    23 => ScenarioTimerAction::Start,
                    24 => ScenarioTimerAction::Stop,
                    25 => ScenarioTimerAction::Extend(seconds),
                    26 => ScenarioTimerAction::Shorten(seconds),
                    27 => ScenarioTimerAction::Set(seconds),
                    _ => unreachable!(),
                });
            }
            0 => {
                //Unsigned kind-1 falls through6DFDDD with the Execute
                //entry's AL1. ALL01 has nine authored no-op tail records.
            }
            85 => {
                // Execute6DDB94/6E0250 stores the literal low byte in34A7.
                session.set_vein_growth(value.unwrap_or(0));
            }
            110 => {
                effects.extend(Vec::from(session.pause_scenario(value.unwrap_or(0))));
                // ScenarioPause684060 pauses elapsed time and Vox inline,
                // before a following result action or House's Vox poll.
                if let Some(mut consumed) = frame_effects.prefix_effects_consumer() {
                    effects.retain(|effect| !consumed(effect));
                }
            }
            87 => {
                // Steam gamemd, Execute6DDBD5..6DDBF3.
                // This is the retained ice flag; never run the ore grower.
                let Some(value) = value else {
                    return Some(false);
                };
                session.set_ice_growth(value);
            }
            97 => {
                // Execute6DD8EE..6DD910: SETE of current Scenario+34A5;
                // no Rules, actor, House, waypoint or numeric-value gate.
                session.toggle_train_crate();
            }
            86 => {
                let Some(value) = value else {
                    return Some(false);
                };
                ore_growth_config.set_enabled_from_trigger(value);
            }
            46 | 47 => {
                let locked = action.kind == 46;
                if locked {
                    // TActionClass::Execute case 46 (0x006DED8B..0x006DEDD7;
                    // 0x006E2660 is an unreferenced copy) clears the Display modes
                    // before Lock_User_Input 0x00684240. The pause 0x00684060,
                    // Flag_To_Win/Lose 0x004FCB39/0x004FCD22 and the chrono
                    // screen 0x0053B54F lock without them.
                    effects.push(TriggerEffect::CancelPlacementModes);
                }
                let was_locked = if locked {
                    session.lock_input()
                } else {
                    session.unlock_input()
                };
                effects.push(TriggerEffect::InputLockChanged { locked, was_locked });
            }
            142..=144 => {
                let Some(value) = value else {
                    return Some(false);
                };
                // Original Execute6DFD4F/7C/A9 ->6E2E60/6E2EB0/6E2F00:
                // no House/actor gate;53AD00 uses normal-cache flag0, then
                // the raw normal component is stored. The published snapshot
                // includes that store: Cell refresh reads ambient/Ground/Level,
                // not RGB, and the explicit palette operation preserves order.
                let rgb = session
                    .lighting_mut()
                    .retint_normal_component((action.kind - 142) as usize, value);
                publish_global_lighting(
                    session,
                    lighting_sources,
                    lightning_storm,
                    psychic_dominator,
                    crate::sim::light_sources::PaletteUpdate::Normal(rgb),
                );
            }
            73 => {
                let Some(value) = value else {
                    return Some(false);
                };
                let storm = crate::sim::superweapon::lightning_storm::raging(lightning_storm);
                session.lighting_mut().set_ambient_light(value, storm);
            }
            71 | 72 => {
                let Some(bits) = value else {
                    return Some(false);
                };
                session
                    .lighting_mut()
                    .set_ambient_change_input(action.kind == 72, bits);
            }
            106 => {
                // Active inline Execute6DF5D1, not the similarly annotated
                // separate helper6E37F0. Type9's string is+54; raw value is+90.
                let Some(value) = value else {
                    return Some(false);
                };
                crate::sim::world::set_object_type_tech_level(
                    type_tech_levels,
                    houses,
                    action.inline_type_name(),
                    value,
                    rules,
                );
            }
            1 | 2 | ACTION_ANNOUNCE_WIN | ACTION_ANNOUNCE_LOSE | ACTION_END_SCENARIO => {
                //6DEA37/6DEA67 and6DDD77/6DDD93/6DDDAF use PlayerPtr, not the
                //incoming Trigger House. The shared House result/timer
                //owner drives normal frame termination and ScenarioExit.
                use crate::sim::house_state::HouseOutcomeKind;
                use crate::sim::world::PlayerOutcomeRequest;
                let request = match action.kind {
                    1 | 2 => PlayerOutcomeRequest::Country {
                        country_index: value.unwrap_or(0),
                        win_on_match: action.kind == 1,
                    },
                    ACTION_ANNOUNCE_WIN | ACTION_ANNOUNCE_LOSE => PlayerOutcomeRequest::Flag {
                        kind: if action.kind == ACTION_ANNOUNCE_WIN {
                            HouseOutcomeKind::Victory
                        } else {
                            HouseOutcomeKind::Defeat
                        },
                        skip_timer: true,
                    },
                    ACTION_END_SCENARIO => PlayerOutcomeRequest::EndScenario,
                    _ => unreachable!("matched native outcome action"),
                };
                return Some(request_player_outcome(
                    entities,
                    interner,
                    session,
                    fog,
                    house_alliances,
                    trigger_effects,
                    sound_events,
                    houses,
                    terrain,
                    super_weapons,
                    request,
                    rules,
                    frame_effects,
                ));
            }
            // RESIDUAL (dormant, no retail map uses action 49 or 50): action 49, Zoom In (`0x006DEEB8`),
            // sets Tactical's zoom factor from Rules, locks input (0x00A8ED9C), hides the cursor,
            // cancels the drag (0x006938C0) and sleeps 1000 ms; action 50, Zoom Out (`0x006DEF35`),
            // puts the factor back to 1.0 and restores the lock and cursor. VERA has no handler.
            _ => return Some(false), // routed only execute_scenario_action
        }
        None
    }

    /// Stock Execute arms over House superweapon state, lightning storm and
    /// superweapon strikes.
    fn execute_superweapon_action(
        &mut self,
        input: TriggerActionInput<'_>,
        _effects: &mut Vec<TriggerEffect>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> TriggerActionOutcome {
        let TriggerActionInput {
            entry: action,
            context,
            value,
            rules,
            overlay_registry,
            ..
        } = input;
        match action.kind {
            506 => {
                let param = |index: usize| action.params.get(index).map(|text| crt_atoi(text));
                let (Some(index), Some(selector), Some(waypoint)) = (param(2), param(3), param(4))
                else {
                    return Some(true);
                };
                // An unset waypoint is (0, 0), outside the usable area. Phobos
                // never returns from its search for a usable cell when both
                // coordinates are positive and outside it, and picks a random
                // cell for a negative one; neither fires here.
                let bounds = self.playfield_bounds();
                let Some((x, y)) = self.session.waypoint_cell(waypoint).filter(|&(x, y)| {
                    bounds.is_some_and(|bounds| bounds.contains_geometry_packed(x.into(), y.into()))
                }) else {
                    return Some(true);
                };
                let house = phobos_super_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &mut self.scenario_rng,
                    selector,
                    rules,
                );
                if let (Some(house), Ok(index)) = (house, usize::try_from(index)) {
                    crate::sim::superweapon::launch_from_trigger(
                        self,
                        rules,
                        house,
                        index,
                        (x as u16, y as u16),
                        overlay_registry,
                        frame_effects,
                    );
                }
            }
            139 => {
                // Execute6DFCE3 -> TAction6E3B40 uses the incoming House,
                // not Action.value as a selector. House50BCD0 owns the raw
                // frame-duration timer and5779 dirty flag; reuse that port.
                // Native Steam gamemd; timer/availability goldens:
                // tools/superweapon_oracle.json::radar_outage.
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                self.power_states
                    .house_mut(owner)
                    .start_radar_outage(self.session.binary_frame(), value.unwrap_or(0));
            }
            94 => {
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                return Some(self.trigger_ion_blast(waypoint as i32));
            }
            95 => {
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                return Some(trigger_nuke_strike(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    waypoint as i32,
                ));
            }
            96 => {
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                return Some(trigger_chemical_strike(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &mut self.native_unique_ids,
                    self.map.resolved_terrain.as_ref(),
                    &self.map.shared_cell_dummy,
                    rules,
                    waypoint as i32,
                ));
            }
            109 => {
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                return Some(self.trigger_iron_curtain_at_waypoint(rules, waypoint as i32));
            }
            33 | 34 | ACTION_SET_SUPER_CHARGE_PERCENTAGE | 132..=134 => {
                // Execute33/34 (6DE925/6DE98E),1296E42D0,1326E4320,
                //1336E4360 and1346E43A0 select
                // the incoming House's Super-array ordinal (+90). Only129
                // has grant/percentage gates.132 writes +48 as the override;
                //133 clears it without restarting the current countdown;
                //134 calls the same Reset owner as spy infiltration.
                // Original Steam identity and executed admissions/numerics:
                // tools/spatial_oracle/trigger_super_charge_percent.meta.json
                // trigger_superweapon_state.meta.json and
                // trigger_superweapon_reset.meta.json.
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                let Some(index) = value.and_then(|value| usize::try_from(value).ok()) else {
                    return Some(false);
                };
                // Native's index==count out-of-array access is excluded; the
                // retained Rust registry admits only actual stock entries.
                let Some(name) = rules.super_weapon_order.get(index) else {
                    return Some(false);
                };
                let Some(type_id) = self.interner.get(name) else {
                    return Some(false);
                };
                let Some(instance) = self.super_weapons.instance_mut(&owner, &type_id) else {
                    return Some(false);
                };
                match action.kind {
                    33 | 34 => {
                        return Some(crate::sim::superweapon::trigger_grant_super(
                            &self.interner,
                            &self.session,
                            &mut self.substrate,
                            &self.houses,
                            &mut self.super_weapons,
                            rules,
                            owner,
                            type_id,
                            action.kind == 33,
                        ));
                    }
                    132 => instance.set_recharge_time(action.auxiliary_value()),
                    133 => instance.reset_recharge_time(),
                    134 => crate::sim::superweapon::reset_super(
                        &self.interner,
                        &self.session,
                        &mut self.substrate,
                        &mut self.sound_events,
                        &mut self.super_weapons,
                        rules,
                        owner,
                        name,
                    ),
                    _ => {
                        let Some(sw) = rules.super_weapon(name) else {
                            return Some(false);
                        };
                        return Some(instance.set_charge_percentage(
                            action.auxiliary_value(),
                            sw,
                            self.session.binary_frame(),
                        ));
                    }
                }
            }
            135 | 136 | 140 | 141 => {
                // Execute1356E43E0/1366E4440 and1406E4460/1416E44C0 use
                // Spring's incoming House, ignoring scalar+90. Setters135/140
                // read waypoint+44 and reject the empty cell; clears ignore it.
                // 140 calls House50DA20: cell+54F4 and current frame+54FC.
                // 141 calls50DA50: clear cell and restore frame-100.
                // 135/136 controls: trigger_superweapon_state.meta.json.
                // 140/141: original Steam gamemd instructions.
                let Some(owner) = context.incoming_house else {
                    return Some(false);
                };
                let target = if matches!(action.kind, 135 | 140) {
                    let Some(cell) = action
                        .waypoint_index
                        .and_then(|index| self.session.waypoint_cell(index as i32))
                        .filter(|&cell| cell != (0, 0))
                    else {
                        return Some(false);
                    };
                    Some((cell.0 as u16, cell.1 as u16))
                } else {
                    None
                };
                let Some(house) = self.houses.get_mut(&owner) else {
                    return Some(false);
                };
                if let Some(cell) = target {
                    if action.kind == 135 {
                        house.set_preferred_super_weapon_target(cell);
                    } else {
                        house.alert_super_weapon_defense(cell, self.session.binary_frame() as i32);
                    }
                } else if action.kind == 136 {
                    house.clear_preferred_super_weapon_target();
                } else {
                    house.clear_super_weapon_defense();
                }
            }
            90 => {
                // Steam gamemd, Execute6DF51B..6DF537: GetWaypoint68BCC0's
                // packed cell (an unset slot is (0,0)) goes straight to
                // LightningStorm::CreateCloudBolt53A140; the action succeeds.
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                let Some(cell) = self.session.waypoint_cell(waypoint as i32) else {
                    return Some(false);
                };
                crate::sim::superweapon::lightning_storm::create_cloud_bolt(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.lightning_storm,
                    &mut self.alpha_shapes,
                    rules,
                    cell,
                );
            }
            44 => {
                // Active YR Execute6DED1C..6DED52 calls LightningStorm,
                // despite the legacy IonStorm name. IsActive53A100 tests
                // only the active byte; a countdown still admits this call.
                // Start539EB0 gets +90 duration, Rules+1794 deferment, the
                // zero EmptyCell (initializer6DCF10), and NULL House.
                if crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    return Some(false);
                }
                let Some(duration) = value else {
                    return Some(false);
                };
                crate::sim::superweapon::lightning_storm::start(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.interner,
                    &mut self.session,
                    &mut self.scenario_rng,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.power_states,
                    &mut self.lightning_storm,
                    &self.psychic_dominator,
                    rules,
                    duration,
                    rules.general.lightning_deferment,
                    (0, 0),
                    None,
                );
            }
            45 => {
                // Execute6DED61..6DED7C refuses an inactive/counting-down
                // storm; Stop53A090 merely requests its eventual end. No
                // immediate cloud deletion, timer write, RNG draw or detach.
                if !crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    return Some(false);
                }
                crate::sim::superweapon::lightning_storm::request_end(&mut self.lightning_storm);
            }
            102 => {
                // 6DD9EC..6DDAB8: the waypoint's signed centre/Ground/bridge
                // coordinate is truncated back to a cell (413A30). A raging
                // storm (IsActive53A100) fails at 6DDA98 without restarting;
                // otherwise Start539EB0 takes the same LightningStormDuration
                // (+179C) / LightningDeferment (+1794) as the Super launch,
                // the incoming House, and no charge gate.
                let Some(waypoint) = action.waypoint_index else {
                    return Some(false);
                };
                if crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    return Some(false);
                }
                let Some([x, y, _]) = trigger_waypoint_coord(
                    &self.session,
                    self.map.resolved_terrain.as_ref(),
                    waypoint as i32,
                ) else {
                    return Some(false);
                };
                crate::sim::superweapon::lightning_storm::start(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.interner,
                    &mut self.session,
                    &mut self.scenario_rng,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.power_states,
                    &mut self.lightning_storm,
                    &self.psychic_dominator,
                    rules,
                    rules.general.lightning_storm_duration,
                    rules.general.lightning_deferment,
                    ((x / 256) as i16, (y / 256) as i16),
                    context.incoming_house,
                );
            }
            _ => return Some(false), // routed only execute_superweapon_action
        }
        None
    }
}

#[cfg(test)]
use super::TagEventInput;
use crate::sim::building_power::set_building_offline;
use crate::sim::building_power::set_building_online;

#[cfg(test)]
impl Simulation {
    /// Action `kind` with `value` (`[Actions] A=1,kind,0,value,0,0,0,0,A`),
    /// run by itself through [`Self::apply_live_trigger_action`] with no live
    /// trigger, House or overlay registry: for tests outside
    /// `trigger_runtime` that check an action's production path against its
    /// native run.
    pub(crate) fn run_trigger_action_for_test(
        &mut self,
        kind: i32,
        value: &str,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
            "[Actions]\nA=1,{kind},0,{value},0,0,0,0,A\n"
        ));
        let entry = crate::map::actions::parse_actions(&ini)
            .remove("A")
            .expect("the action line parses")
            .entries()[0]
            .clone();
        let action = super::RuntimeDefinitions::default().resolve_action(entry, None, None, None);
        self.apply_live_trigger_action(
            &action,
            TriggerActionContext {
                live_index: None,
                incoming_house: None,
                input: TagEventInput::default(),
            },
            &mut Vec::new(),
            rules,
            None,
            frame_effects,
        )
    }
}
